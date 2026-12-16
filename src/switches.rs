//! Les switchs Cisco Nexus surveillés en SSH : leur fiche (switches.json), leurs identifiants
//! (secrets.json, 0600, jamais renvoyés au navigateur), et leur relève toutes les 10 s, chacun à
//! son rythme, sans bloquer les autres ni l'interface.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

use crate::{
    demo::World,
    nxos::{self, Binding, Group, MacEntry, Neighbor, Ptp, Version},
    ssh::{self, Login, Ssh},
    store,
};

/// La relève : toutes les 10 s.
pub const PERIOD: Duration = Duration::from_secs(10);

/// Le réseau multicast que porte un switch (A ou B de la convention), ou aucun. Il dit sur quel
/// réseau sont les groupes qu'il voit hors convention ; il range aussi le switch dans la topologie.
#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub enum Side {
    #[default]
    #[serde(rename = "a")]
    A,
    #[serde(rename = "b")]
    B,
    /// Aucun (`g` : le switch de gestion de 0.2.0).
    #[serde(rename = "g")]
    Other,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Spine,
    #[default]
    Leaf,
    Access,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SwitchDef {
    pub id: String,
    pub name: String,
    /// L'adresse SSH (IP ou nom).
    pub host: String,
    pub port: u16,
    pub user: String,
    pub net: Side,
    pub role: Role,
}

impl Default for SwitchDef {
    fn default() -> Self {
        SwitchDef {
            id: String::new(),
            name: String::new(),
            host: String::new(),
            port: 22,
            user: String::new(),
            net: Side::A,
            role: Role::Leaf,
        }
    }
}

/// Les identifiants d'un switch.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Secret {
    pub password: String,
    pub key: String,
    /// L'empreinte de la clé du switch, retenue à la première connexion.
    pub hostkey: String,
}

impl Secret {
    pub fn is_empty(&self) -> bool {
        self.password.is_empty() && self.key.is_empty()
    }
}

/// Un port en façade.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub name: String,
    /// up, down (lien coupé), off (coupé par l'administrateur), warn, err.
    pub state: String,
    pub up: bool,
    pub admin_up: bool,
    pub speed: u64,
    pub in_bps: u64,
    pub out_bps: u64,
    pub errors: u64,
    /// Les erreurs des 5 dernières minutes.
    pub recent: u64,
    pub desc: String,
    pub vlan: String,
    pub mtu: u32,
    pub ptp: String,
    pub groups: u32,
    pub duplex: String,
    /// Le module (`25Gbase-SR`, `QSFP-100G-SR4`…).
    pub media: String,
}

impl Port {
    /// La charge : le plus chargé des deux sens, en % du lien.
    pub fn load(&self) -> f64 {
        if self.speed == 0 {
            0.0
        } else {
            self.in_bps.max(self.out_bps) as f64 / self.speed as f64 * 100.0
        }
    }
}

/// Un VLAN du switch : ses ports sans étiquette (accès, ou VLAN natif d'un trunk) et avec
/// (trunk).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Vlan {
    pub id: u32,
    pub name: String,
    pub state: String,
    pub untagged: Vec<String>,
    pub tagged: Vec<String>,
}

/// Les VLAN d'après `show vlan brief`, leurs ports d'après `show interface status` (le VLAN d'un
/// port en accès) et `show interface trunk` (natif, VLAN permis) ; un port listé par `show vlan
/// brief` sans être un trunk connu est sans étiquette.
pub fn vlans_of(defs: Vec<nxos::VlanDef>, status: &[nxos::Status], trunks: &[nxos::Trunk]) -> Vec<Vlan> {
    let is_trunk = |p: &str| {
        trunks.iter().any(|t| t.name == p) || status.iter().any(|s| s.name == p && s.vlan == "trunk")
    };
    let mut out: Vec<Vlan> = defs
        .into_iter()
        .map(|d| {
            let mut untagged: Vec<String> = Vec::new();
            let mut tagged: Vec<String> = Vec::new();
            let put = |list: &mut Vec<String>, p: &str| {
                if !list.iter().any(|x| x == p) {
                    list.push(p.to_string());
                }
            };
            for s in status.iter().filter(|s| s.vlan == d.id.to_string()) {
                put(&mut untagged, &s.name);
            }
            for t in trunks {
                if t.native == d.id {
                    put(&mut untagged, &t.name);
                } else if nxos::in_list(&t.allowed, d.id) {
                    put(&mut tagged, &t.name);
                }
            }
            for p in &d.ports {
                if !is_trunk(p) {
                    put(&mut untagged, p);
                } else if !untagged.contains(p) && trunks.iter().all(|t| t.name != *p) {
                    put(&mut tagged, p);
                }
            }
            untagged.sort_by_key(|p| port_index(p));
            tagged.sort_by_key(|p| port_index(p));
            Vlan {
                id: d.id,
                name: d.name,
                state: d.state,
                untagged,
                tagged,
            }
        })
        .collect();
    out.sort_by_key(|v| v.id);
    out
}

/// Un événement du journal d'un switch (le texte est fait par l'interface).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: u64,
    pub port: String,
    /// up, down, errors, ptp, gm, lost, back, shut, noshut.
    pub kind: String,
    pub value: String,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SwState {
    /// La dernière relève (ms ; 0 : jamais).
    pub at: u64,
    pub reachable: bool,
    pub error: String,
    pub version: Version,
    pub ports: Vec<Port>,
    pub groups: Vec<Group>,
    pub ptp: Ptp,
    pub lldp: Vec<Neighbor>,
    pub macs: Vec<MacEntry>,
    /// Les baux vus par le DHCP snooping (vide sans snooping).
    pub dhcp: Vec<Binding>,
    /// Les VLAN (vide si le switch ne répond pas à `show vlan brief`).
    pub vlans: Vec<Vlan>,
    pub cpu: Option<f64>,
    pub mem: Option<f64>,
    pub temp: Option<f64>,
    pub log: VecDeque<Event>,
    /// Les commandes dont la réponse n'a pas pu être lue (la commande, la raison) : refusées, pas
    /// en JSON, ou des lignes au format inconnu. Notées dans le journal du service.
    pub unread: BTreeMap<String, String>,
    /// L'historique PTP, une heure : (instant, écart au maître, délai moyen, écart min et max vus
    /// depuis la relève d'avant, corrections comprises).
    #[serde(skip)]
    pub ptp_hist: VecDeque<PtpPoint>,
    /// Depuis quand chaque port PTP est dans son état (ms).
    #[serde(skip)]
    pub ptp_since: HashMap<String, u64>,
    /// Les corrections déjà vues (`sup-time`).
    #[serde(skip)]
    ptp_seen: HashSet<String>,
    /// Les débits de chaque port (instant, entrée, sortie), la dernière heure.
    #[serde(skip)]
    pub hist: HashMap<String, VecDeque<(u64, u64, u64)>>,
    #[serde(skip)]
    errs: HashMap<String, VecDeque<(u64, u64)>>,
    #[serde(skip)]
    told: HashMap<String, u64>,
}

impl SwState {
    /// ok, warn (des ports en alerte), bad (injoignable), off (pas encore relevé).
    pub fn tone(&self) -> &'static str {
        if self.at == 0 {
            "off"
        } else if !self.reachable {
            "bad"
        } else if self
            .ports
            .iter()
            .any(|p| p.state == "err" || p.state == "warn")
        {
            "warn"
        } else {
            "ok"
        }
    }

    fn push(&mut self, e: Event) {
        self.log.push_front(e);
        self.log.truncate(200);
    }
}

/// Un point de l'historique PTP : instant, écart, délai, écart min et max (ns).
pub type PtpPoint = (u64, f64, Option<f64>, f64, f64);

/// Les seuils de l'écart au maître (ns) : au-delà de 500 ns, à surveiller (guide PTP Cisco IP
/// Fabric for Media : corrections sous 500 ns en régime établi) ; au-delà de 1 µs, un problème
/// (SMPTE ST 2059-2 : équipements alignés à 1 µs).
pub const PTP_WARN_NS: f64 = 500.0;
pub const PTP_BAD_NS: f64 = 1000.0;

/// ok, warn, bad selon l'écart au maître.
pub fn ptp_level(o: f64) -> &'static str {
    if o.abs() > PTP_BAD_NS {
        "bad"
    } else if o.abs() > PTP_WARN_NS {
        "warn"
    } else {
        "ok"
    }
}

/// Une sortie de commande lue en JSON (NX-OS écrit parfois une ligne avant).
pub fn json_of(text: &str) -> Option<Value> {
    let i = text.find('{')?;
    serde_json::from_str(text[i..].trim()).ok()
}

/// Le suivi PTP d'une relève : l'historique (l'écart et le délai de `show ptp clock`, l'écart
/// min et max des corrections nouvelles), depuis quand chaque port est dans son état, et les
/// événements (un seuil franchi, l'état de l'horloge qui change).
fn ptp_follow(st: &mut SwState, prev: &SwState, corr: &[nxos::Correction], now: u64, events: &mut Vec<Event>) {
    st.ptp_hist = prev.ptp_hist.clone();
    st.ptp_since = st
        .ptp
        .ports
        .iter()
        .map(|(p, s)| {
            let same = prev.ptp.ports.iter().any(|(x, y)| x == p && y == s);
            (p.clone(), if same { prev.ptp_since.get(p).copied().unwrap_or(now) } else { now })
        })
        .collect();
    let fresh: Vec<&nxos::Correction> = corr
        .iter()
        .filter(|c| c.time.is_empty() || !prev.ptp_seen.contains(&c.time))
        .collect();
    st.ptp_seen = corr.iter().map(|c| c.time.clone()).collect();
    let slave = st.ptp.ports.iter().any(|(_, s)| s == "Slave");
    let offset = st.ptp.offset_ns.or_else(|| fresh.first().map(|c| c.offset));
    if let (true, Some(o)) = (slave, offset) {
        let all = fresh.iter().map(|c| c.offset).chain([o]);
        let lo = all.clone().fold(f64::INFINITY, f64::min);
        let hi = all.fold(f64::NEG_INFINITY, f64::max);
        let delay = st.ptp.delay_ns.or_else(|| fresh.first().and_then(|c| c.delay));
        let worst = if lo.abs() > hi.abs() { lo } else { hi };
        let was = prev.ptp_hist.back().map(|p| ptp_level(if p.3.abs() > p.4.abs() { p.3 } else { p.4 }));
        let lvl = ptp_level(worst);
        if was.is_some_and(|w| w != lvl) {
            events.push(Event {
                at: now,
                port: String::new(),
                kind: "ptpoffset".into(),
                value: format!("{lvl} {worst:.0}"),
            });
        }
        st.ptp_hist.push_back((now, o, delay, lo, hi));
    }
    while st.ptp_hist.front().is_some_and(|p| now.saturating_sub(p.0) > 3_600_000) {
        st.ptp_hist.pop_front();
    }
    if !prev.ptp.state.is_empty() && !st.ptp.state.is_empty() && prev.ptp.state != st.ptp.state {
        events.push(Event {
            at: now,
            port: String::new(),
            kind: "ptpclock".into(),
            value: st.ptp.state.clone(),
        });
    }
}

fn port_index(name: &str) -> (u32, u32, u32) {
    let digits: Vec<u32> = name
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|x| x.parse().ok())
        .collect();
    (
        digits.first().copied().unwrap_or(0),
        digits.get(1).copied().unwrap_or(0),
        digits.get(2).copied().unwrap_or(0),
    )
}

/// Une relève : les sorties des commandes (`nxos::COMMANDS`, `Value::Null` pour une commande
/// refusée) assemblées avec l'état précédent (le journal, l'historique, les erreurs récentes).
pub fn assemble(out: &HashMap<&str, Value>, prev: &SwState, now: u64) -> SwState {
    let null = Value::Null;
    let get = |c: &str| out.get(c).unwrap_or(&null);
    let mut st = SwState {
        at: now,
        reachable: true,
        version: nxos::version(get("show version")),
        log: prev.log.clone(),
        hist: prev.hist.clone(),
        errs: prev.errs.clone(),
        told: prev.told.clone(),
        ..SwState::default()
    };
    if prev.at > 0 && !prev.reachable {
        st.push(Event {
            at: now,
            port: String::new(),
            kind: "back".into(),
            value: String::new(),
        });
    }
    let status_list = nxos::status(get("show interface status"));
    st.vlans = vlans_of(
        nxos::vlans(get("show vlan brief")),
        &status_list,
        &nxos::trunks(get("show interface trunk")),
    );
    let status: HashMap<String, nxos::Status> = status_list
        .into_iter()
        .map(|s| (s.name.clone(), s))
        .collect();
    let counters: HashMap<String, u64> = nxos::errors(get("show interface counters errors"))
        .into_iter()
        .collect();
    let mut groups = nxos::groups(get("show ip igmp snooping groups"));
    nxos::merge_routes(&mut groups, nxos::groups(get("show ip mroute")));
    let (mut ptp_list, ptp_bad) = nxos::ptp_brief(get("show ptp brief"));
    let brief_text = get("show ptp brief").as_str().unwrap_or("");
    if ptp_list.is_empty() && !nxos::ptp_refused(brief_text) {
        ptp_list = nxos::ptp_brief_text(brief_text);
    }
    let ptp_ports: HashMap<String, String> = ptp_list.iter().cloned().collect();
    let mut ports: Vec<Port> = nxos::interfaces(get("show interface"))
        .into_iter()
        .filter(|i| i.name.starts_with("Eth"))
        .map(|i| {
            let s = status.get(&i.name);
            let errors = counters
                .get(&i.name)
                .copied()
                .unwrap_or(0)
                .max(i.errors)
                .max(i.crc);
            Port {
                state: String::new(),
                up: i.up,
                admin_up: i.admin_up && s.is_none_or(|s| s.state != "disabled"),
                speed: i.speed,
                in_bps: i.in_bps,
                out_bps: i.out_bps,
                errors,
                recent: 0,
                desc: i.desc,
                vlan: s.map(|s| s.vlan.clone()).unwrap_or_default(),
                duplex: s.map(|s| s.duplex.clone()).unwrap_or_default(),
                media: s.map(|s| s.kind.clone()).filter(|k| k != "--").unwrap_or_default(),
                mtu: i.mtu,
                ptp: ptp_ports.get(&i.name).cloned().unwrap_or_default(),
                groups: groups.iter().filter(|g| g.ports.contains(&i.name)).count() as u32,
                name: i.name,
            }
        })
        .collect();
    ports.sort_by_key(|p| port_index(&p.name));
    let before: HashMap<&str, &Port> = prev.ports.iter().map(|p| (p.name.as_str(), p)).collect();
    let mut events = Vec::new();
    for p in &mut ports {
        // Les erreurs des 5 dernières minutes (un compteur remis à zéro repart de là).
        let e = st.errs.entry(p.name.clone()).or_default();
        if e.back().is_some_and(|(_, v)| *v > p.errors) {
            e.clear();
        }
        e.push_back((now, p.errors));
        while e.len() > 1
            && e.front()
                .is_some_and(|(t, _)| now.saturating_sub(*t) > 300_000)
        {
            e.pop_front();
        }
        p.recent = p.errors - e.front().map_or(p.errors, |(_, v)| *v);
        let h = st.hist.entry(p.name.clone()).or_default();
        h.push_back((now, p.in_bps, p.out_bps));
        while h.len() > 360 {
            h.pop_front();
        }
        p.state = if !p.admin_up {
            "off"
        } else if !p.up {
            "down"
        } else if p.recent > 100 {
            "err"
        } else if p.recent > 0 || p.load() > 90.0 {
            "warn"
        } else {
            "up"
        }
        .into();
        if let Some(b) = before.get(p.name.as_str()) {
            if b.up != p.up && p.admin_up && b.admin_up {
                events.push(Event {
                    at: now,
                    port: p.name.clone(),
                    kind: if p.up { "up" } else { "down" }.into(),
                    value: String::new(),
                });
            }
            let grew = p.errors.saturating_sub(b.errors);
            if grew > 0 && now.saturating_sub(*st.told.get(&p.name).unwrap_or(&0)) > 300_000 {
                let per_min = grew as f64 * 60_000.0 / now.saturating_sub(prev.at).max(1) as f64;
                events.push(Event {
                    at: now,
                    port: p.name.clone(),
                    kind: "errors".into(),
                    value: format!("{}", per_min.round() as u64),
                });
                st.told.insert(p.name.clone(), now);
            }
            if !b.ptp.is_empty() && !p.ptp.is_empty() && b.ptp != p.ptp {
                events.push(Event {
                    at: now,
                    port: p.name.clone(),
                    kind: "ptp".into(),
                    value: p.ptp.clone(),
                });
            }
        }
    }
    st.ports = ports;
    st.groups = groups;
    st.ptp = nxos::ptp(
        get("show ptp clock"),
        get("show ptp parent"),
        get("show ptp time-property"),
        ptp_list,
    );
    ptp_follow(&mut st, prev, &nxos::corrections(get("show ptp corrections")), now, &mut events);
    // Ce qui n'a pas pu être lu : une réponse qui n'est pas du JSON (le texte gardé), des lignes
    // de `show ptp brief` sans port ou sans état.
    for c in nxos::COMMANDS {
        if let Some(t) = get(c).as_str() {
            let line = t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no output");
            st.unread.insert(c.to_string(), line.chars().take(160).collect());
        }
    }
    if ptp_bad > 0 {
        st.unread.insert("show ptp brief".into(), format!("{ptp_bad} rows without port or state"));
    }
    let brief = get("show ptp brief");
    if !st.ptp.ports.is_empty() && brief.is_string() {
        // Lu en texte : ce n'est plus illisible.
        st.unread.remove("show ptp brief");
    }
    st.ptp.status = if brief.is_object() || st.ptp.status == "on" || !st.ptp.ports.is_empty() {
        "on"
    } else if ["show ptp brief", "show ptp clock"]
        .iter()
        .any(|c| get(c).as_str().is_some_and(nxos::ptp_refused))
    {
        "off"
    } else if brief.is_string() {
        "unread"
    } else {
        ""
    }
    .into();
    if !prev.ptp.grandmaster.is_empty()
        && !st.ptp.grandmaster.is_empty()
        && prev.ptp.grandmaster != st.ptp.grandmaster
    {
        events.push(Event {
            at: now,
            port: String::new(),
            kind: "gm".into(),
            value: st.ptp.grandmaster.clone(),
        });
    }
    st.lldp = nxos::lldp(get("show lldp neighbors detail"));
    st.macs = nxos::macs(get("show mac address-table"));
    st.dhcp = nxos::dhcp_bindings(get("show ip dhcp snooping binding"));
    (st.cpu, st.mem) = nxos::resources(get("show system resources"));
    st.temp = nxos::temperature(get("show environment temperature"));
    for e in events {
        st.push(e);
    }
    st
}

/// Le lien vers un switch : SSH, ou le switch simulé (démo).
pub enum Link {
    Ssh(Ssh),
    Demo(Arc<World>, String),
}

impl Link {
    async fn run(&self, cmd: &str) -> Result<String, String> {
        match self {
            Link::Ssh(s) => s.run(cmd).await,
            Link::Demo(w, id) => w.run(id, cmd),
        }
    }

    fn closed(&self) -> bool {
        match self {
            Link::Ssh(s) => s.closed(),
            Link::Demo(..) => false,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    switches: Vec<SwitchDef>,
}

pub struct Switches {
    dir: PathBuf,
    pub defs: RwLock<Vec<SwitchDef>>,
    secrets: Mutex<BTreeMap<String, Secret>>,
    pub states: RwLock<HashMap<String, SwState>>,
    links: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<Link>>>>>,
    busy: Mutex<HashSet<String>>,
    pub demo: Option<Arc<World>>,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Switches {
    pub fn load(dir: &Path, demo: Option<Arc<World>>) -> Switches {
        let saved: Saved = std::fs::read(dir.join("switches.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let secrets: BTreeMap<String, Secret> = std::fs::read(dir.join("secrets.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Switches {
            dir: dir.to_path_buf(),
            defs: RwLock::new(saved.switches),
            secrets: Mutex::new(secrets),
            states: RwLock::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
            busy: Mutex::new(HashSet::new()),
            demo,
        }
    }

    fn save(&self) -> std::io::Result<()> {
        let s = Saved {
            switches: self.defs.read().unwrap().clone(),
        };
        store::write_json(&self.dir.join("switches.json"), &s, false)?;
        store::write_json(
            &self.dir.join("secrets.json"),
            &*self.secrets.lock().unwrap(),
            true,
        )
    }

    pub fn has_secret(&self, id: &str) -> bool {
        self.demo.is_some()
            || self
                .secrets
                .lock()
                .unwrap()
                .get(id)
                .is_some_and(|s| !s.is_empty())
    }

    /// Enregistre une fiche ; `secret` vide : les identifiants d'avant sont gardés.
    pub fn put(&self, def: SwitchDef, secret: Option<Secret>) -> std::io::Result<()> {
        {
            let mut defs = self.defs.write().unwrap();
            let moved = match defs.iter_mut().find(|d| d.id == def.id) {
                Some(d) => {
                    let moved = d.host != def.host || d.port != def.port || d.user != def.user;
                    *d = def.clone();
                    moved
                }
                None => {
                    defs.push(def.clone());
                    true
                }
            };
            let mut secrets = self.secrets.lock().unwrap();
            let e = secrets.entry(def.id.clone()).or_default();
            if moved {
                // Un autre switch : sa clé sera retenue de nouveau.
                e.hostkey.clear();
            }
            if let Some(s) = secret.filter(|s| !s.is_empty()) {
                e.password = s.password;
                e.key = s.key;
            }
        }
        self.links.lock().unwrap().remove(&def.id);
        self.save()
    }

    pub fn remove(&self, id: &str) -> std::io::Result<bool> {
        let had = {
            let mut defs = self.defs.write().unwrap();
            let n = defs.len();
            defs.retain(|d| d.id != id);
            n != defs.len()
        };
        self.secrets.lock().unwrap().remove(id);
        self.states.write().unwrap().remove(id);
        self.links.lock().unwrap().remove(id);
        self.save()?;
        Ok(had)
    }

    fn login(&self, def: &SwitchDef) -> Login {
        let s = self
            .secrets
            .lock()
            .unwrap()
            .get(&def.id)
            .cloned()
            .unwrap_or_default();
        Login {
            host: def.host.clone(),
            port: def.port,
            user: def.user.clone(),
            password: s.password,
            key: s.key,
            hostkey: s.hostkey,
        }
    }

    /// Le lien d'un switch, ouvert au besoin.
    async fn link(&self, def: &SwitchDef) -> Result<Arc<tokio::sync::Mutex<Option<Link>>>, String> {
        let slot = self
            .links
            .lock()
            .unwrap()
            .entry(def.id.clone())
            .or_default()
            .clone();
        {
            let mut l = slot.lock().await;
            if l.as_ref().is_some_and(|l| l.closed()) {
                *l = None;
            }
            if l.is_none() {
                if let Some(w) = &self.demo {
                    *l = Some(Link::Demo(w.clone(), def.id.clone()));
                } else {
                    let login = self.login(def);
                    if login.user.is_empty() {
                        return Err("no credentials".into());
                    }
                    let s = ssh::connect(&login).await?;
                    if login.hostkey.is_empty() {
                        if let Some(x) = self.secrets.lock().unwrap().get_mut(&def.id) {
                            x.hostkey = s.hostkey.clone();
                        }
                        let _ = self.save();
                    }
                    *l = Some(Link::Ssh(s));
                }
            }
        }
        Ok(slot)
    }

    /// Relève un switch.
    pub async fn poll(&self, def: SwitchDef) {
        let now = now_ms();
        let result = async {
            let slot = self.link(&def).await?;
            let l = slot.lock().await;
            let link = l.as_ref().ok_or("no link")?;
            let mut out: HashMap<&str, Value> = HashMap::new();
            for cmd in nxos::COMMANDS {
                // Une réponse qui n'est pas du JSON (« % Invalid command », un message) est gardée
                // en texte : `assemble` la note et dit pourquoi (PTP absent…).
                match link.run(&format!("{cmd} | json")).await {
                    Ok(text) => {
                        out.insert(cmd, json_of(&text).unwrap_or(Value::String(text)));
                    }
                    Err(e) if cmd == "show version" => return Err(e),
                    Err(e) => {
                        if link.closed() {
                            return Err(e);
                        }
                        out.insert(cmd, Value::String(e));
                    }
                }
            }
            if out.get("show version").is_none_or(|v| v.is_null()) {
                return Err("no answer to show version".to_string());
            }
            Ok::<_, String>(out)
        }
        .await;
        let mut states = self.states.write().unwrap();
        let prev = states.remove(&def.id).unwrap_or_default();
        let st = match result {
            Ok(out) => {
                let st = assemble(&out, &prev, now);
                for (c, why) in &st.unread {
                    if prev.unread.get(c) != Some(why) {
                        tracing::warn!("WARN switch {} ({}): {c}: {why}", def.name, def.host);
                    }
                }
                st
            }
            Err(e) => {
                if !e.is_empty() {
                    tracing::warn!("WARN switch {} ({}): {e}", def.name, def.host);
                }
                self.links.lock().unwrap().remove(&def.id);
                let mut st = prev;
                if st.reachable || st.at == 0 {
                    st.push(Event {
                        at: now,
                        port: String::new(),
                        kind: "lost".into(),
                        value: e.clone(),
                    });
                }
                st.at = now;
                st.reachable = false;
                st.error = e;
                st
            }
        };
        states.insert(def.id.clone(), st);
    }

    /// La relève de tous les switchs, toutes les 10 s ; un switch encore en cours est laissé.
    pub async fn run(self: Arc<Self>) {
        let mut tick = tokio::time::interval(PERIOD);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let defs = self.defs.read().unwrap().clone();
            for def in defs {
                if !self.busy.lock().unwrap().insert(def.id.clone()) {
                    continue;
                }
                let me = self.clone();
                tokio::spawn(async move {
                    let id = def.id.clone();
                    me.poll(def).await;
                    me.busy.lock().unwrap().remove(&id);
                });
            }
        }
    }

    /// Coupe ou rallume un port.
    pub async fn set_port(&self, id: &str, port: &str, on: bool) -> Result<(), String> {
        let def = self
            .defs
            .read()
            .unwrap()
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or("no such switch")?;
        if !port.starts_with("Eth") || !port[3..].chars().all(|c| c.is_ascii_digit() || c == '/') {
            return Err("no such port".into());
        }
        let slot = self.link(&def).await?;
        let l = slot.lock().await;
        let link = l.as_ref().ok_or("no link")?;
        let cmd = format!(
            "configure terminal ; interface ethernet{} ; {}",
            &port[3..],
            if on { "no shutdown" } else { "shutdown" }
        );
        let out = link.run(&cmd).await?;
        if out.contains("% ") {
            return Err(out.trim().to_string());
        }
        drop(l);
        let mut states = self.states.write().unwrap();
        if let Some(st) = states.get_mut(id) {
            st.push(Event {
                at: now_ms(),
                port: port.to_string(),
                kind: if on { "noshut" } else { "shut" }.into(),
                value: String::new(),
            });
        }
        Ok(())
    }

    /// La configuration en cours (`show running-config`), sans ses secrets.
    pub async fn config(&self, id: &str) -> Result<String, String> {
        let def = self
            .defs
            .read()
            .unwrap()
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or("no such switch")?;
        let slot = self.link(&def).await?;
        let l = slot.lock().await;
        let link = l.as_ref().ok_or("no link")?;
        let out = link.run("show running-config").await?;
        if out.trim_start().starts_with('%') {
            return Err(out.trim().to_string());
        }
        Ok(nxos::mask_secrets(&out))
    }

    /// La configuration d'un port (`show running-config interface ethernetX/Y`), lue.
    pub async fn port_config(&self, id: &str, port: &str) -> Result<nxos::PortCfg, String> {
        let def = self
            .defs
            .read()
            .unwrap()
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or("no such switch")?;
        if !port.starts_with("Eth") || !port[3..].chars().all(|c| c.is_ascii_digit() || c == '/') {
            return Err("no such port".into());
        }
        let slot = self.link(&def).await?;
        let l = slot.lock().await;
        let link = l.as_ref().ok_or("no link")?;
        let out = link
            .run(&format!("show running-config interface ethernet{}", &port[3..]))
            .await?;
        if out.trim_start().starts_with('%') {
            return Err(out.trim().to_string());
        }
        Ok(nxos::port_cfg(&out))
    }

    /// Essaie une fiche (sans l'enregistrer) : le modèle et la version, ou l'erreur.
    pub async fn test(&self, def: &SwitchDef, secret: Option<Secret>) -> Result<Version, String> {
        if let Some(w) = &self.demo {
            let id = self
                .defs
                .read()
                .unwrap()
                .iter()
                .find(|d| d.host == def.host)
                .map(|d| d.id.clone())
                .unwrap_or_default();
            let v = json_of(&w.run(&id, "show version | json")?).ok_or("not NX-OS")?;
            return Ok(nxos::version(&v));
        }
        let mut login = self.login(def);
        login.host = def.host.clone();
        login.port = def.port;
        login.user = def.user.clone();
        if let Some(s) = secret.filter(|s| !s.is_empty()) {
            login.password = s.password;
            login.key = s.key;
        }
        let known = self
            .defs
            .read()
            .unwrap()
            .iter()
            .any(|d| d.id == def.id && d.host == def.host && d.port == def.port);
        if !known {
            login.hostkey.clear();
        }
        let s = ssh::connect(&login).await?;
        let out = s.run("show version | json").await;
        s.close().await;
        let v = json_of(&out?).ok_or("not NX-OS (no JSON output)")?;
        let ver = nxos::version(&v);
        if ver.os.is_empty() && ver.model.is_empty() {
            return Err("not NX-OS".into());
        }
        Ok(ver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx() -> HashMap<&'static str, Value> {
        let read = |f: &str| -> Value {
            serde_json::from_str(
                &std::fs::read_to_string(format!("tests/fixtures/{f}.json")).unwrap(),
            )
            .unwrap()
        };
        let mut m = HashMap::new();
        for c in nxos::COMMANDS {
            let f = c.replace([' ', '-'], "_");
            m.insert(c, read(&f));
        }
        m
    }

    #[test]
    fn a_poll() {
        let out = fx();
        let st = assemble(&out, &SwState::default(), 1_000_000);
        assert_eq!(st.version.model, "Nexus 93180YC-FX3");
        assert_eq!(
            st.ports.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["Eth1/1", "Eth1/9", "Eth1/20", "Eth1/49"]
        );
        let p = |n: &str| st.ports.iter().find(|p| p.name == n).unwrap().clone();
        assert_eq!(
            (
                p("Eth1/1").state.as_str(),
                p("Eth1/1").vlan.as_str(),
                p("Eth1/1").ptp.as_str(),
                p("Eth1/1").groups
            ),
            ("up", "110", "Master", 3)
        );
        assert_eq!(p("Eth1/20").state, "off");
        // Les VLAN : Eth1/49 en trunk (natif 1), les autres en accès.
        let vl: Vec<(u32, Vec<&str>, Vec<&str>)> = st
            .vlans
            .iter()
            .map(|v| {
                (
                    v.id,
                    v.untagged.iter().map(String::as_str).collect(),
                    v.tagged.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            vl,
            [
                (1, vec!["Eth1/20", "Eth1/49"], vec![]),
                (110, vec!["Eth1/1", "Eth1/9"], vec!["Eth1/49"]),
                (130, vec![], vec!["Eth1/49"]),
                (999, vec!["Eth1/30", "Eth1/31", "Eth1/32"], vec![]),
            ]
        );
        assert_eq!(p("Eth1/49").ptp, "Slave");
        assert_eq!(st.groups.len(), 4);
        assert_eq!(st.tone(), "ok");
        assert_eq!(st.temp, Some(41.0));
        // Dix secondes plus tard : des erreurs CRC en plus sur Eth1/9, Eth1/1 tombé.
        let mut out2 = out.clone();
        let iface = out2.get_mut("show interface").unwrap();
        iface["TABLE_interface"]["ROW_interface"][1]["eth_crc"] = "1600".into();
        iface["TABLE_interface"]["ROW_interface"][0]["state"] = "down".into();
        let st2 = assemble(&out2, &st, 1_010_000);
        let p2 = |n: &str| st2.ports.iter().find(|p| p.name == n).unwrap().clone();
        assert_eq!(
            (p2("Eth1/9").state.as_str(), p2("Eth1/9").recent),
            ("err", 316)
        );
        assert_eq!(p2("Eth1/1").state, "down");
        assert_eq!(st2.tone(), "warn");
        let kinds: Vec<(&str, &str, &str)> = st2
            .log
            .iter()
            .map(|e| (e.kind.as_str(), e.port.as_str(), e.value.as_str()))
            .collect();
        assert!(kinds.contains(&("down", "Eth1/1", "")));
        assert!(kinds.contains(&("errors", "Eth1/9", "1896")));
        assert_eq!(st2.hist["Eth1/9"].len(), 2);
    }

    /// L'historique PTP, depuis quand chaque port est dans son état, un seuil franchi, les contrôles.
    #[test]
    fn ptp_is_followed() {
        let mut out = fx();
        let a = assemble(&out, &SwState::default(), 1_000_000);
        // L'écart de `show ptp clock`, le min et le max des corrections nouvelles.
        assert_eq!(a.ptp_hist.len(), 1);
        let p = a.ptp_hist[0];
        assert_eq!((p.1, p.2, p.3, p.4), (-8.0, Some(412.0), -640.0, 23.0));
        assert_eq!(a.ptp_since["Eth1/49"], 1_000_000);
        // Les mêmes corrections (déjà vues), un écart de 1,2 µs : un problème, dit une fois.
        let mut clock = out["show ptp clock"].clone();
        clock["offset-from-master"] = serde_json::json!("1200");
        out.insert("show ptp clock", clock);
        let b = assemble(&out, &a, 1_010_000);
        assert_eq!(b.ptp_hist.len(), 2);
        assert_eq!((b.ptp_hist[1].3, b.ptp_hist[1].4), (1200.0, 1200.0));
        assert!(b.log.iter().any(|e| e.kind == "ptpoffset" && e.value == "bad 1200"));
        assert_eq!(b.ptp_since["Eth1/49"], 1_000_000);
        let lvl = |id: &str| crate::ptp::checks(&b, &[], 1_010_000).into_iter().find(|c| c.id == id).map(|c| c.level);
        assert_eq!((lvl("ptp-offset"), lvl("ptp-gm"), lvl("ptp-source"), lvl("ptp-domain")), (Some("bad"), Some("ok"), Some("ok"), Some("ok")));
        // Une heure plus tard, les premiers points sont partis.
        let c = assemble(&out, &b, 1_000_000 + 3_600_000 + 5_000);
        assert_eq!(c.ptp_hist.len(), 2);
        assert_eq!(c.ptp_hist[0].0, 1_010_000);
    }

    #[test]
    fn json_with_banner() {
        assert_eq!(json_of("\n{\"a\": 1}\n").unwrap()["a"], 1);
        assert!(json_of("% Invalid command at '^' marker.").is_none());
        assert!(port_index("Eth1/10") > port_index("Eth1/9"));
    }
}
