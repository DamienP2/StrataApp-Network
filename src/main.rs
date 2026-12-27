//! Strata Network : les équipements des plages du serveur (les réseaux de ses cartes), les
//! switchs Cisco Nexus (SSH), la topologie et le plan multicast ST 2110. Un plugin derrière le
//! Core (docs/APPLIS.md du Core) : il écoute sur `STRATA_APP_BIND`, le Core le relaie et dit qui
//! est connecté.
mod api;
mod core;
mod demo;
mod faceplate;
mod inventory;
mod multicast;
mod names;
mod nxos;
mod oui;
mod plan;
mod ports;
mod ptp;
mod scan;
mod ssh;
mod st2110;
mod store;
mod switches;
mod topology;
mod user;

use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU32},
        Arc, Mutex, RwLock,
    },
    time::Duration,
};

use inventory::{Inventory, Lease, Leases, Range};
use scan::NetInfo;
use switches::{now_ms, Switches};
use user::User;

pub type ApiResult<T> = Result<T, (StatusCode, String)>;

/// Du travail bloquant (scan, appels au Core) hors des fils d'axum.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

/// Un équipement est en ligne s'il a été vu ces 12 dernières minutes (deux scans).
pub const ONLINE: u64 = 12 * 60 * 1000;

/// La convention du Core : relue toutes les 3 s ; la convention par défaut après 3 lectures
/// manquées.
const CONV_EVERY: Duration = Duration::from_secs(3);
const CONV_MISSES: u32 = 3;

/// Le scan automatique : toutes les 5 minutes.
const SCAN_EVERY: Duration = Duration::from_secs(300);

pub struct App {
    pub data_dir: PathBuf,
    pub core: core::Core,
    pub inv: RwLock<Inventory>,
    pub sw: Arc<Switches>,
    pub demo: Option<Arc<demo::World>>,
    pub nets: RwLock<Vec<NetInfo>>,
    pub scanning: AtomicBool,
    /// Les écritures de l'inventaire, une à la fois.
    pub write: Mutex<()>,
    /// Les noms trouvés sur le réseau, gardés un moment.
    pub names: names::Cache,
    /// La convention multicast du Core et ses flux envoyés (aucune : le Core ne répond pas).
    pub conv: RwLock<Option<core::CoreConv>>,
    /// Les lectures de la convention manquées de suite.
    pub conv_misses: AtomicU32,
    /// La convention d'avant le dernier changement (les adresses que les switchs voient encore).
    pub prev_conv: RwLock<Option<multicast::Conv>>,
    /// La convention tenue par Network (`convention.json`), que le Core suit ; aucune : pas encore
    /// importée du Core (premier lancement).
    pub own_conv: RwLock<Option<multicast::Conv>>,
}

impl App {
    pub fn access(&self, u: &User) -> bool {
        u.rights.is_none() || u.can("network.access")
    }

    /// Le matériel partagé du Core (ou celui de la démo).
    pub fn shared(&self) -> Option<Value> {
        if let Some(w) = &self.demo {
            return Some(w.shared());
        }
        self.core.shared().ok().map(|v| (*v).clone())
    }

    /// Les baux DHCP vus par le snooping des switchs joignables, par adresse.
    pub fn leases(&self) -> Leases {
        let defs = self.sw.defs.read().unwrap();
        let states = self.sw.states.read().unwrap();
        let mut out = Leases::new();
        for d in defs.iter() {
            let Some(st) = states.get(&d.id).filter(|s| s.reachable) else {
                continue;
            };
            for b in &st.dhcp {
                out.entry(b.ip.to_string()).or_insert_with(|| Lease {
                    mac: b.mac.clone(),
                    by: d.name.clone(),
                });
            }
        }
        out
    }

    /// Relit les plages du serveur (les adresses de ses cartes) ; les nouvelles sont gardées.
    pub fn refresh_nets(&self) {
        let nets = match &self.demo {
            Some(w) => w.nets(),
            None => scan::describe(),
        };
        let here: Vec<Range> = nets.iter().map(NetInfo::range).collect();
        *self.nets.write().unwrap() = nets;
        let changed = {
            let _w = self.write.lock().unwrap();
            self.inv.write().unwrap().learn_ranges(&here)
        };
        if changed {
            self.save_inv();
        }
    }

    /// La convention d'adressage multicast : la seule lecture, pour tout Network. Celle que Network
    /// tient (ses réglages) ; pas encore importée : celle du Core, sinon celle par défaut.
    pub fn convention(&self) -> multicast::Conv {
        if let Some(c) = self.held_convention() {
            return c;
        }
        self.core_conv().map(|c| c.convention).unwrap_or_default()
    }

    /// La convention tenue par Network (aucune avant son import du Core).
    pub fn held_convention(&self) -> Option<multicast::Conv> {
        self.own_conv.read().unwrap().clone()
    }

    /// Change la convention : contrôlée, gardée (`convention.json`), puis le Core prévenu. Les
    /// adresses de l'ancienne encore vues sur les switchs deviennent des écarts.
    pub fn set_convention(&self, c: multicast::Conv) -> Result<bool, String> {
        if let Some(e) = c.issues().first() {
            return Err(e.to_string());
        }
        let was = self.convention();
        if self.held_convention().as_ref() == Some(&c) {
            return Ok(false);
        }
        self.keep_convention(&c)?;
        if was != c {
            *self.prev_conv.write().unwrap() = Some(was);
        }
        tracing::info!("convention {} set", c.pattern());
        self.tell_core();
        Ok(true)
    }

    /// Garde la convention tenue (en mémoire et dans `convention.json`).
    fn keep_convention(&self, c: &multicast::Conv) -> Result<(), String> {
        store::write_json(&self.data_dir.join("convention.json"), c, false)
            .map_err(|e| format!("cannot save convention.json: {e}"))?;
        *self.own_conv.write().unwrap() = Some(c.clone());
        Ok(())
    }

    /// Prévient le Core que la convention a changé (il la relit aussitôt ; sinon dans les 30 s).
    fn tell_core(&self) {
        if self.demo.is_some() {
            return;
        }
        if let Err(e) = self.core.convention_changed() {
            tracing::warn!("{e}: the Core reads the convention within 30 s");
        }
    }

    /// Ce que le Core dit de la convention (ses flux envoyés compris), s'il répond.
    pub fn core_conv(&self) -> Option<core::CoreConv> {
        self.conv.read().unwrap().clone()
    }

    /// Relit la convention du Core (le sondage) ; gardée telle quelle si elle n'a pas changé.
    /// Trois lectures manquées de suite : la convention par défaut.
    pub fn refresh_convention(&self) {
        use std::sync::atomic::Ordering;
        let held = self.held_convention();
        let got = match &self.demo {
            Some(w) => Ok(w.convention(held.as_ref())),
            None => self.core.convention(),
        };
        match got {
            Ok(c) => {
                self.conv_misses.store(0, Ordering::SeqCst);
                if held.is_none() {
                    // Premier lancement : la convention du Core, reprise telle quelle (rien ne change).
                    match self.keep_convention(&c.convention) {
                        Ok(()) => tracing::info!(
                            "convention {} imported from the Core",
                            c.convention.pattern()
                        ),
                        Err(e) => tracing::error!("ERROR {e}"),
                    }
                }
                let mut cur = self.conv.write().unwrap();
                if cur.as_ref() != Some(&c) {
                    if cur.as_ref().map(|x| &x.revision) != Some(&c.revision) {
                        tracing::info!(
                            "Core convention {} (revision {})",
                            c.convention.pattern(),
                            c.revision
                        );
                    }
                    *cur = Some(c);
                }
            }
            Err(e) => {
                if self.conv_misses.fetch_add(1, Ordering::SeqCst) + 1 == CONV_MISSES {
                    tracing::warn!("{e}: no Core emitter");
                    self.conv.write().unwrap().take();
                }
            }
        }
    }

    /// La convention d'avant le dernier changement : ses adresses encore vues deviennent des
    /// écarts, avec leur nouvelle adresse.
    pub fn previous_convention(&self) -> Option<multicast::Conv> {
        self.prev_conv.read().unwrap().clone()
    }

    /// L'équipement du serveur (celui qui a ses adresses), s'il est dans l'inventaire.
    pub fn server_key(&self, inv: &Inventory) -> Option<String> {
        let own: Vec<String> = self
            .nets
            .read()
            .unwrap()
            .iter()
            .map(|n| n.ip.to_string())
            .collect();
        inv.devices
            .iter()
            .find(|d| d.addrs.iter().any(|a| own.contains(&a.ip)))
            .map(|d| d.id.clone())
    }

    /// L'émetteur du Core, s'il répond : l'équipement du serveur (sinon « core »), l'ID du Core,
    /// les flux envoyés du Core.
    pub fn core_emitter(&self, inv: &Inventory) -> Option<multicast::Emitter> {
        let cc = self.conv.read().unwrap();
        let cc = cc.as_ref()?;
        let key = self.server_key(inv).unwrap_or_else(|| "core".into());
        let name = inv.get(&key).map_or("Strata".into(), |d| d.title());
        Some(plan::core_emitter(&key, &name, cc))
    }

    /// Cet émetteur est celui du Core.
    pub fn is_core_key(&self, key: &str) -> bool {
        self.conv.read().unwrap().is_some()
            && self
                .server_key(&self.inv.read().unwrap())
                .map_or(key == "core", |k| k == key)
    }

    /// Le serveur a des cartes média (réglées dans le Core) : il est lui-même ST 2110.
    fn media(&self) -> bool {
        self.shared().is_some_and(|v| core::has_media(&v))
    }

    /// L'inventaire changé, gardé.
    pub fn save_inv(&self) {
        let inv = self.inv.read().unwrap().clone();
        if let Err(e) = inv.save(&self.data_dir) {
            tracing::error!("ERROR cannot save devices.json: {e}");
        }
    }

    /// Un scan des réseaux (bloquant) ; le serveur lui-même nommé.
    pub fn scan_now(&self) {
        use std::sync::atomic::Ordering;
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        self.refresh_nets();
        let nets = self.nets.read().unwrap().clone();
        let seen = match &self.demo {
            Some(w) => w.scan(),
            None => scan::sweep(&nets),
        };
        let now = now_ms();
        let media = self.media();
        {
            let _w = self.write.lock().unwrap();
            let mut inv = self.inv.write().unwrap();
            inv.observe(&seen, now);
            let server = std::env::var("STRATA_SERVER_NAME")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(hostname);
            own_device(&mut inv, &nets, &server, media);
            inv.mark_2110();
        }
        self.save_inv();
        // Les noms des adresses vues (pas celles du serveur), depuis l'adresse du serveur dans
        // leur plage.
        let own: Vec<_> = nets.iter().map(|n| n.ip).collect();
        let targets: Vec<(std::net::Ipv4Addr, std::net::Ipv4Addr)> = seen
            .iter()
            .filter(|s| !own.contains(&s.ip))
            .filter_map(|s| {
                nets.iter()
                    .filter(|n| n.range().contains(s.ip))
                    .max_by_key(|n| n.prefix)
                    .map(|n| (n.ip, s.ip))
            })
            .collect();
        let found = match &self.demo {
            Some(w) => w.names(&targets),
            None => names::discover(&targets, &self.names, now),
        };
        {
            let _w = self.write.lock().unwrap();
            self.inv.write().unwrap().apply_names(&found);
        }
        self.save_inv();
        // Les ports ouverts des équipements en ligne, sur leur IP de gestion.
        let mgmt = self.shared().as_ref().and_then(core::management_ip);
        let targets = self
            .inv
            .read()
            .unwrap()
            .port_targets(mgmt, now_ms(), ONLINE)
            .into_iter()
            .filter(|(_, ip)| !own.contains(ip))
            .collect::<Vec<_>>();
        let open = match &self.demo {
            Some(w) => w.ports(&targets),
            None => ports::probe_all(&targets),
        };
        {
            let _w = self.write.lock().unwrap();
            self.inv.write().unwrap().set_ports(open);
        }
        self.save_inv();
        self.scanning.store(false, Ordering::SeqCst);
        tracing::info!(
            "scan: {} addresses seen, {} names",
            seen.len(),
            found.iter().filter(|f| f.2.is_some()).count()
        );
    }

    /// Les ports où les équipements ont été trouvés, gardés pour quand ils disparaissent ; les
    /// noms LLDP vus par les switchs.
    pub fn learn_ports(&self) {
        let defs = self.sw.defs.read().unwrap().clone();
        let leases = self.leases();
        let (attach, lldp) = {
            let states = self.sw.states.read().unwrap();
            let inv = self.inv.read().unwrap();
            let flags = inv.flags(now_ms(), ONLINE, &leases);
            // Les voisins dans l'ordre des switchs (le même nom à chaque passage).
            let lldp: Vec<_> = defs
                .iter()
                .filter_map(|d| states.get(&d.id))
                .flat_map(|s| s.lldp.iter().cloned())
                .collect();
            (topology::build(&defs, &states, &inv, &flags).2, lldp)
        };
        let named = {
            let _w = self.write.lock().unwrap();
            self.inv.write().unwrap().lldp_names(&lldp)
        };
        if attach.is_empty() {
            if named {
                self.save_inv();
            }
            return;
        }
        {
            let _w = self.write.lock().unwrap();
            let mut inv = self.inv.write().unwrap();
            for (id, mac, at) in attach {
                if let Some(d) = inv.devices.iter_mut().find(|d| d.id == id) {
                    for a in d.addrs.iter_mut().filter(|a| a.mac == mac) {
                        a.at = at.clone();
                    }
                }
            }
        }
        self.save_inv();
    }
}

/// Ce serveur dans l'inventaire : ses adresses réunies en un équipement (ses cartes n'ont pas
/// toujours des MAC voisines), nommé, ses adresses gardées comme IP fixes.
fn own_device(inv: &mut Inventory, nets: &[NetInfo], server: &str, media: bool) {
    let mine = |a: &inventory::Addr| {
        nets.iter().any(|n| {
            !n.mac.is_empty() && a.mac == n.mac.to_ascii_lowercase() && a.ip == n.ip.to_string()
        })
    };
    let holders: Vec<usize> = (0..inv.devices.len())
        .filter(|&x| inv.devices[x].addrs.iter().any(mine))
        .collect();
    let Some(&keep) = holders
        .iter()
        .find(|&&x| inv.devices[x].known)
        .or(holders.first())
    else {
        return;
    };
    // Les autres (nouveaux, sans plan) lui donnent leurs adresses.
    let gone: Vec<usize> = holders
        .iter()
        .copied()
        .filter(|&x| x != keep && !inv.devices[x].known && !inv.devices[x].has_plan())
        .collect();
    let moved: Vec<inventory::Addr> = gone
        .iter()
        .flat_map(|&x| inv.devices[x].addrs.clone())
        .collect();
    inv.devices[keep].addrs.extend(moved);
    let ids: Vec<String> = gone.iter().map(|&x| inv.devices[x].id.clone()).collect();
    inv.devices.retain(|d| !ids.contains(&d.id));
    let Some(d) = inv.devices.iter_mut().find(|d| d.addrs.iter().any(mine)) else {
        return;
    };
    if !d.known {
        d.known = true;
        d.name = format!("Strata {server}");
        d.kind = "srv".into();
        d.st2110 = media;
    }
    for a in d.addrs.iter_mut() {
        if mine(a) && a.want.is_empty() {
            a.want = a.ip.clone();
        }
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "serveur".into())
}

#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Web;

/// L'interface : les fichiers construits (`web/dist`), `index.html` pour toute autre adresse.
async fn web(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (file, path) = match Web::get(path) {
        Some(f) if !path.is_empty() => (f, path.to_string()),
        _ => match Web::get("index.html") {
            Some(f) => (f, "index.html".to_string()),
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    "the interface is not built (web/dist)",
                )
                    .into_response()
            }
        },
    };
    let mime = mime_guess::from_path(&path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, mime.as_ref().to_string()),
            (header::CACHE_CONTROL, cache.to_string()),
        ],
        file.data,
    )
        .into_response()
}

/// Qui est connecté, ce qu'il peut faire, le serveur.
async fn me(State(s): State<Arc<App>>, headers: HeaderMap, me: User) -> Json<Value> {
    let rights = json!({
        "access": s.access(&me),
        "manage": me.can("network.manage"),
        "delete": me.can("network.delete"),
        "scan": me.can("network.scan"),
        "ranges": me.can("network.ranges"),
        "export": me.can("network.export"),
        "multicast": me.can("network.multicast"),
        "convention": me.can("network.convention"),
        "view": me.can("network.switches.view"),
        "ports": me.can("network.ports"),
        "switches": me.can("network.switches"),
    });
    let s2 = s.clone();
    let tz = blocking(move || {
        s2.shared()
            .and_then(|v| v["clock"]["timezone"].as_str().map(str::to_string))
    })
    .await
    .ok()
    .flatten();
    Json(json!({
        "user": me,
        "rights": rights,
        "version": env!("CARGO_PKG_VERSION"),
        "server": std::env::var("STRATA_SERVER_NAME").unwrap_or_default(),
        "timezone": tz,
        "now": now_ms(),
        "demo": s.demo.is_some(),
        "cockpit": headers.get("x-strata-cockpit").and_then(|v| v.to_str().ok()),
    }))
}

/// Le Core demande si quelqu'un voit Network : ceux qui ont le droit d'accès.
async fn access(State(s): State<Arc<App>>, me: User) -> Json<Value> {
    Json(json!({ "access": s.access(&me) }))
}

/// La convention tenue par Network, lue par le Core sur la machine (docs du Core : « Tenir la
/// convention »). Pas encore importée du Core : 503, le Core garde la sienne.
async fn convention(State(s): State<Arc<App>>) -> Response {
    match s.held_convention() {
        Some(c) => Json(json!({ "convention": c })).into_response(),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "convention not imported yet",
        )
            .into_response(),
    }
}

/// Les réglages de Network montrés par le Core : la convention, une page de Network en cadre.
async fn settings(headers: axum::http::HeaderMap) -> Json<Value> {
    let fr = headers
        .get("x-strata-lang")
        .and_then(|v| v.to_str().ok())
        .is_none_or(|l| l.starts_with("fr"));
    let name = if fr {
        "Convention multicast"
    } else {
        "Multicast convention"
    };
    Json(json!({ "sections": [
        { "id": "convention", "name": name, "icon": "radio", "page": "/?p=cv&embed=1", "cards": [] }
    ] }))
}

/// `convention.json`, s'il est là et lisible.
fn load_convention(dir: &std::path::Path) -> Option<multicast::Conv> {
    let text = std::fs::read_to_string(dir.join("convention.json")).ok()?;
    match serde_json::from_str(&text) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::error!("ERROR convention.json: {e}");
            None
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_ansi(false)
        .init();
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("strata-network {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let bind = std::env::var("STRATA_APP_BIND").unwrap_or_else(|_| "127.0.0.1:8110".into());
    let data_dir =
        PathBuf::from(std::env::var("STRATA_APP_DATA").unwrap_or_else(|_| "data".into()));
    let core_url =
        std::env::var("STRATA_CORE_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".into());
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        tracing::error!("ERROR cannot create {}: {e}", data_dir.display());
    }
    let demo = std::env::var("STRATA_NETWORK_DEMO")
        .is_ok_and(|v| v == "1")
        .then(|| Arc::new(demo::World::new()));
    let mut inv = Inventory::load(&data_dir);
    // La convention tenue par Network (la démo repart de celle par défaut, importée du Core simulé).
    let own_conv = if demo.is_some() {
        None
    } else {
        load_convention(&data_dir)
    };
    let sw = Switches::load(&data_dir, demo.clone());
    if let Some(w) = &demo {
        // La démo repart de sa régie simulée à chaque lancement.
        inv = w.inventory();
        *sw.defs.write().unwrap() = w.defs();
    }
    let app = Arc::new(App {
        data_dir: data_dir.clone(),
        core: core::Core::new(&core_url),
        inv: RwLock::new(inv),
        sw: Arc::new(sw),
        demo,
        nets: RwLock::new(Vec::new()),
        scanning: AtomicBool::new(false),
        write: Mutex::new(()),
        names: names::Cache::default(),
        conv: RwLock::new(None),
        conv_misses: AtomicU32::new(0),
        prev_conv: RwLock::new(None),
        own_conv: RwLock::new(own_conv),
    });
    tracing::info!(
        "Strata Network {} on {bind}, Core {core_url}{}",
        env!("CARGO_PKG_VERSION"),
        if app.demo.is_some() { " (demo)" } else { "" }
    );
    tokio::spawn(app.sw.clone().run());
    {
        // La convention du Core, relue souvent (gardée telle quelle tant qu'elle ne change pas).
        let a = app.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(CONV_EVERY);
            loop {
                tick.tick().await;
                let a2 = a.clone();
                let _ = blocking(move || a2.refresh_convention()).await;
            }
        });
    }
    {
        // Le scan au départ puis toutes les 5 minutes ; les ports des équipements après chaque relève.
        let a = app.clone();
        tokio::spawn(async move {
            let mut scan_tick = tokio::time::interval(SCAN_EVERY);
            let mut ports_tick = tokio::time::interval(switches::PERIOD);
            loop {
                tokio::select! {
                    _ = scan_tick.tick() => {
                        let a2 = a.clone();
                        let _ = blocking(move || a2.scan_now()).await;
                    }
                    _ = ports_tick.tick() => {
                        let a2 = a.clone();
                        let _ = blocking(move || a2.learn_ports()).await;
                    }
                }
            }
        });
    }
    let router = Router::new()
        .route("/strata/access", get(access))
        .route("/strata/convention", get(convention))
        .route("/strata/settings", get(settings))
        .route("/api/me", get(me))
        .merge(api::routes())
        .fallback(web)
        .with_state(app.clone());
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("ERROR cannot listen on {bind}: {e}");
            std::process::exit(1);
        }
    };
    let shutdown = async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    };
    let _ = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await;
    tracing::info!("Strata Network stopped");
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn app(dir: &std::path::Path) -> App {
        let w = Arc::new(demo::World::new());
        App {
            data_dir: dir.to_path_buf(),
            core: core::Core::new("http://127.0.0.1:9"),
            inv: RwLock::new(w.inventory()),
            sw: Arc::new(Switches::load(dir, Some(w.clone()))),
            demo: Some(w),
            nets: RwLock::new(Vec::new()),
            scanning: AtomicBool::new(false),
            write: Mutex::new(()),
            names: names::Cache::default(),
            conv: RwLock::new(None),
            conv_misses: AtomicU32::new(0),
            prev_conv: RwLock::new(None),
            own_conv: RwLock::new(None),
        }
    }

    #[test]
    fn the_convention_is_imported_then_held() {
        let dir = std::env::temp_dir().join(format!("strata-network-conv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = app(&dir);
        assert!(a.held_convention().is_none());
        // Premier lancement : celle du Core, reprise telle quelle.
        a.refresh_convention();
        assert_eq!(a.held_convention(), Some(multicast::Conv::default()));
        assert_eq!(load_convention(&dir), Some(multicast::Conv::default()));
        // Changée dans Network : gardée, suivie par le Core (simulé), l'ancienne retenue pour les écarts.
        let mut c = multicast::Conv {
            prefix: 238,
            core: 5,
            ..Default::default()
        };
        assert_eq!(a.set_convention(c.clone()), Ok(true));
        assert_eq!(a.set_convention(c.clone()), Ok(false));
        assert_eq!(load_convention(&dir), Some(c.clone()));
        assert_eq!(a.previous_convention(), Some(multicast::Conv::default()));
        a.refresh_convention();
        let cc = a.core_conv().unwrap();
        assert_eq!((cc.convention.prefix, cc.convention.core), (238, 5));
        assert!(cc.senders[0].essences[0].a.unwrap().0.octets()[..3] == [238, 21, 5]);
        assert_eq!(a.convention(), c);
        // Une convention fausse est refusée.
        c.r.b = c.r.a;
        assert_eq!(a.set_convention(c), Err("A and B have the same R".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
