//! Strata Network : les équipements des réseaux du serveur (Gestion, Média A, Média B), les
//! switchs Cisco Nexus (SSH), la topologie et le plan multicast ST 2110. Un plugin derrière le
//! Core (docs/APPLIS.md du Core) : il écoute sur `STRATA_APP_BIND`, le Core le relaie et dit qui
//! est connecté.
mod api;
mod core;
mod demo;
mod inventory;
mod multicast;
mod names;
mod nxos;
mod oui;
mod plan;
mod scan;
mod ssh;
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
    sync::{atomic::AtomicBool, Arc, Mutex, RwLock},
    time::Duration,
};

use inventory::{Inventory, Lease, Leases, Net};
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

    /// Relit les réseaux du serveur (les rôles des cartes dans le Core).
    pub fn refresh_nets(&self) {
        let nets = match &self.demo {
            Some(w) => w.nets(),
            None => match self.core.shared() {
                Ok(v) => scan::describe(&core::roles(&v)),
                Err(e) => {
                    tracing::warn!("WARN {e}");
                    return;
                }
            },
        };
        *self.nets.write().unwrap() = nets;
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
        {
            let _w = self.write.lock().unwrap();
            let mut inv = self.inv.write().unwrap();
            inv.observe(&seen, now);
            // Ce serveur : nommé, ses adresses gardées comme IP fixes.
            let server = std::env::var("STRATA_SERVER_NAME")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(hostname);
            for n in &nets {
                if n.mac.is_empty() {
                    continue;
                }
                if let Some(d) = inv.devices.iter_mut().find(|d| {
                    d.ifs
                        .get(&n.net)
                        .is_some_and(|i| i.mac == n.mac.to_ascii_lowercase())
                }) {
                    if !d.known {
                        d.known = true;
                        d.name = format!("Strata {server}");
                        d.kind = "srv".into();
                        d.st2110 = nets.iter().any(|x| x.net != Net::G);
                    }
                    if let Some(i) = d.ifs.get_mut(&n.net) {
                        if i.want.is_empty() {
                            i.want = i.ip.clone();
                        }
                    }
                }
            }
        }
        self.save_inv();
        // Les noms des adresses vues (pas celles du serveur).
        let own: Vec<_> = nets.iter().filter_map(|n| n.ip).collect();
        let targets: Vec<(Net, std::net::Ipv4Addr)> = seen
            .iter()
            .filter(|s| !own.contains(&s.ip))
            .map(|s| (s.net, s.ip))
            .collect();
        let found = match &self.demo {
            Some(w) => w.names(&targets),
            None => names::discover(&targets, &nets, &self.names, now),
        };
        {
            let _w = self.write.lock().unwrap();
            self.inv.write().unwrap().apply_names(&found);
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
            for (id, net, at) in attach {
                if let Some(i) = inv
                    .devices
                    .iter_mut()
                    .find(|d| d.id == id)
                    .and_then(|d| d.ifs.get_mut(&net))
                {
                    i.at = at;
                }
            }
        }
        self.save_inv();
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
    });
    tracing::info!(
        "Strata Network {} on {bind}, Core {core_url}{}",
        env!("CARGO_PKG_VERSION"),
        if app.demo.is_some() { " (demo)" } else { "" }
    );
    tokio::spawn(app.sw.clone().run());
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
