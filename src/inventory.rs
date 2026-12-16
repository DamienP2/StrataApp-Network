//! Les équipements : ceux que le scan a vus (gardés quand ils disparaissent) et ceux déclarés à la
//! main ; leurs adresses (une liste : plusieurs ports, plusieurs IP, même dans une seule plage),
//! chacune avec l'IP vue et l'IP fixe voulue (le plan). Les plages sont les réseaux des cartes du
//! serveur ; une adresse est dans la plage qui la contient. Les écarts (IP vue ≠ IP voulue) et les
//! conflits (une IP, deux équipements) se calculent ici, adresse par adresse.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::Ipv4Addr,
    path::Path,
};

use crate::{
    names::{self, Src},
    nxos::Neighbor,
    oui,
};

/// Une plage IPv4 : le réseau d'une carte du serveur (adresse du réseau, préfixe, carte), ou une
/// plage créée à la main (un réseau, ou de `net` à `last`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Range {
    pub net: Ipv4Addr,
    pub prefix: u8,
    /// La carte du serveur (eno1, ens1f0…).
    pub iface: String,
    /// La dernière adresse d'une plage « de … à … » (`net` la première).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<Ipv4Addr>,
    /// Son nom (saisi).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Créée à la main (sinon : vue sur une carte du serveur).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    /// Une plage ST 2110 : ses équipements sont ST 2110.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub st2110: bool,
}

impl Default for Range {
    fn default() -> Self {
        Range {
            net: Ipv4Addr::UNSPECIFIED,
            prefix: 32,
            iface: String::new(),
            last: None,
            name: String::new(),
            manual: false,
            st2110: false,
        }
    }
}

fn mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix.min(32) as u32)
    }
}

impl Range {
    /// La plage d'une adresse et de son préfixe.
    pub fn of(ip: Ipv4Addr, prefix: u8, iface: &str) -> Range {
        Range {
            net: Ipv4Addr::from(u32::from(ip) & mask(prefix)),
            prefix: prefix.min(32),
            iface: iface.to_string(),
            ..Range::default()
        }
    }

    /// Une plage saisie : `10.0.0.0/24`, `10.0.0.100-10.0.0.199` ou `10.0.0.100-199`.
    pub fn parse(s: &str) -> Option<Range> {
        let s = s.trim();
        if let Some((a, b)) = s.split_once('-') {
            let first: Ipv4Addr = a.trim().parse().ok()?;
            let b = b.trim();
            let last: Ipv4Addr = match b.parse() {
                Ok(ip) => ip,
                Err(_) => {
                    let n: u8 = b.parse().ok()?;
                    let o = first.octets();
                    Ipv4Addr::new(o[0], o[1], o[2], n)
                }
            };
            if u32::from(last) < u32::from(first) {
                return None;
            }
            return Some(Range {
                net: first,
                last: Some(last),
                ..Range::default()
            });
        }
        let (ip, p) = s.split_once('/')?;
        let ip: Ipv4Addr = ip.trim().parse().ok()?;
        let p: u8 = p.trim().parse().ok().filter(|p| *p <= 32)?;
        Some(Range::of(ip, p, ""))
    }

    /// `192.168.10.0/24` (ou `10.0.0.100-10.0.0.199`) : la clé de la plage.
    pub fn cidr(&self) -> String {
        match self.last {
            Some(l) => format!("{}-{}", self.net, l),
            None => format!("{}/{}", self.net, self.prefix),
        }
    }

    pub fn contains(&self, ip: Ipv4Addr) -> bool {
        match self.last {
            Some(l) => (u32::from(self.net)..=u32::from(l)).contains(&u32::from(ip)),
            None => u32::from(ip) & mask(self.prefix) == u32::from(self.net),
        }
    }

    /// Le nombre d'adresses de la plage (la plus petite qui contient une IP est la sienne).
    pub fn size(&self) -> u64 {
        match self.last {
            Some(l) => u64::from(u32::from(l) - u32::from(self.net)) + 1,
            None => 1u64 << (32 - u32::from(self.prefix.min(32))),
        }
    }

    /// La première et la dernière adresse utilisables : sans l'adresse du réseau ni la diffusion
    /// (une /31 ou une /32 : toutes ; une plage « de … à … » : toutes).
    pub fn hosts(&self) -> (u32, u32) {
        if let Some(l) = self.last {
            return (u32::from(self.net), u32::from(l));
        }
        let net = u32::from(self.net) & mask(self.prefix);
        let last = net | !mask(self.prefix);
        if self.prefix >= 31 {
            (net, last)
        } else {
            (net + 1, last - 1)
        }
    }
}

/// Un intervalle d'IP libres : la première et la dernière, comprises.
pub type Gap = (u32, u32);

/// Les IP libres d'une plage, en intervalles dans l'ordre : ni prises (`taken`, dans n'importe
/// quel ordre, hors plage permis), ni l'adresse du réseau, ni la diffusion. Le calcul suit le
/// nombre d'IP prises, pas la taille de la plage.
pub fn free_gaps(r: &Range, taken: &[u32]) -> Vec<Gap> {
    let (lo, hi) = r.hosts();
    let mut t: Vec<u32> = taken
        .iter()
        .copied()
        .filter(|n| (lo..=hi).contains(n))
        .collect();
    t.sort_unstable();
    t.dedup();
    let mut out = Vec::new();
    let mut next = u64::from(lo);
    for n in t {
        if u64::from(n) > next {
            out.push((next as u32, n - 1));
        }
        next = u64::from(n) + 1;
    }
    if next <= u64::from(hi) {
        out.push((next as u32, hi));
    }
    out
}

/// Le nombre d'IP des intervalles.
pub fn gaps_len(g: &[Gap]) -> u64 {
    g.iter().map(|(a, b)| u64::from(b - a) + 1).sum()
}

/// Une adresse d'un équipement : un port (sa MAC), l'IP vue et l'IP fixe voulue.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Addr {
    pub mac: String,
    /// La dernière adresse vue ("" : jamais vue).
    pub ip: String,
    /// L'IP fixe voulue ("" : aucune).
    pub want: String,
    /// Vue pour la dernière fois (ms depuis 1970 ; 0 : jamais).
    pub seen: u64,
    /// Le dernier port de switch où sa MAC a été apprise : `<switch>:<port>`.
    pub at: String,
    /// Le badge choisi à la main (sinon calculé) ; DHCP : l'adresse vient du DHCP, sans IP fixe.
    #[serde(skip_serializing_if = "Mode::is_auto")]
    pub mode: Mode,
    /// L'IP fixe est donnée par une réservation du serveur DHCP du site (exportée d'ici), sinon
    /// réglée dans l'équipement.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reserve: bool,
}

/// Le badge d'une adresse : calculé, ou choisi à la main.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Fixed,
    Dhcp,
}

impl Mode {
    pub fn is_auto(&self) -> bool {
        *self == Mode::Auto
    }
}

impl Addr {
    pub fn is_empty(&self) -> bool {
        self.mac.is_empty() && self.ip.is_empty() && self.want.is_empty()
    }

    /// L'IP montrée : vue, sinon voulue.
    pub fn shown(&self) -> &str {
        if self.ip.is_empty() {
            &self.want
        } else {
            &self.ip
        }
    }
}

/// Une adresse en nombre (pour l'ordre), ou rien.
pub fn ip_num(s: &str) -> Option<u32> {
    s.parse::<Ipv4Addr>().ok().map(u32::from)
}

/// Comment l'IP fixe est donnée à l'équipement.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Assign {
    /// Par une réservation sur le serveur DHCP du site (exportée d'ici).
    #[default]
    Dhcp,
    /// Réglée à la main dans l'équipement.
    Manual,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Son type : un code de `api::KINDS` (cam, srv, sw, gw, card…, q : inconnu).
    pub kind: String,
    pub st2110: bool,
    /// L'ID ST 2110 (1 à 254 ; 0 : aucun).
    pub id2110: u32,
    /// Avant 0.5.3 : comment ses IP fixes étaient données (pour tout l'équipement) ; reprise dans
    /// `Addr::reserve` au chargement, jamais réécrite.
    #[serde(skip_serializing)]
    pub assign: Option<Assign>,
    /// Déclaré à la main.
    pub manual: bool,
    /// Enregistré par quelqu'un (sinon : « Nouveau »).
    pub known: bool,
    /// Ses adresses, chacune dans la plage qui la contient.
    pub addrs: Vec<Addr>,
    /// 0.2.0 : une interface par réseau (`g` gestion, `a` média A, `b` média B), reprise dans
    /// `addrs` au chargement ; jamais réécrite.
    #[serde(skip_serializing)]
    pub ifs: BTreeMap<String, Addr>,
    /// Avant 0.5.0 : ses flux en suites par partie, et le nom des lignes (par F) ; repris dans
    /// `mcast` au chargement, jamais réécrits.
    #[serde(skip_serializing)]
    pub flows: Vec<crate::multicast::Run>,
    #[serde(skip_serializing)]
    pub flow_names: BTreeMap<u32, String>,
    /// Ses flux ST 2110 (vidéo, Audio 1, Audio 2, ANC) : le plan multicast.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mcast: Vec<crate::multicast::Flow>,
    /// Ses données hors flux (2110-41, -43).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<crate::multicast::Extra>,
    /// Ses ports TCP ouverts, vus au dernier scan.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<crate::ports::OpenPort>,
    /// Vu pour la première fois (ms).
    pub first: u64,
    /// Les noms trouvés sur le réseau, par source (le nom saisi à la main passe avant).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub found: BTreeMap<Src, String>,
}

impl Device {
    /// Il a des flux dans le plan multicast.
    pub fn has_plan(&self) -> bool {
        !self.mcast.is_empty() || !self.extras.is_empty()
    }

    /// « Attribution » d'avant 0.5.3 (Réservation DHCP, réglée à la main), pour tout
    /// l'équipement : reprise adresse par adresse (une IP fixe en réservation DHCP). Vrai si
    /// quelque chose a changé.
    pub fn migrate_assign(&mut self) -> bool {
        let Some(a) = self.assign.take() else {
            return false;
        };
        if a == Assign::Dhcp {
            for x in self.addrs.iter_mut().filter(|x| !x.want.is_empty()) {
                x.reserve = true;
            }
        }
        true
    }

    /// L'ANC toujours là (0.5.2) : chaque flux qui a une vidéo a son ANC, sauf si une donnée
    /// hors flux (2110-41, -43) tient son F. Vrai si un flux a changé.
    pub fn anc_always(&mut self) -> bool {
        let mut changed = false;
        for f in &mut self.mcast {
            if !f.anc && f.video.is_some() && !self.extras.iter().any(|x| x.n == f.n) {
                f.anc = true;
                changed = true;
            }
        }
        changed
    }

    /// Le plan d'avant 0.5.0 (suites par partie) repris en flux, les adresses inchangées. Vrai
    /// s'il y en avait un.
    pub fn migrate_plan(&mut self) -> bool {
        if self.flows.is_empty() {
            return false;
        }
        if !self.has_plan() {
            let (f, x) = crate::multicast::from_runs(&self.flows, &self.flow_names);
            self.mcast = f;
            self.extras = x;
        }
        self.flows.clear();
        self.flow_names.clear();
        true
    }

    /// Le nom montré : celui saisi à la main, sinon le meilleur trouvé.
    pub fn label(&self) -> &str {
        names::pick(&self.name, &self.found).0
    }

    /// Le nom montré, sinon la MAC.
    pub fn title(&self) -> String {
        match self.label() {
            "" => self.mac().to_string(),
            n => n.to_string(),
        }
    }

    /// Sa première adresse : la plus petite IP montrée (la première du tableau).
    pub fn first(&self) -> Option<&Addr> {
        self.addrs
            .iter()
            .filter_map(|a| ip_num(a.shown()).map(|n| (n, a)))
            .min_by_key(|(n, _)| *n)
            .map(|(_, a)| a)
    }

    /// Sa première IP (vue, sinon voulue).
    pub fn first_ip(&self) -> &str {
        self.first().map(|a| a.shown()).unwrap_or("")
    }

    /// La dernière fois qu'il a été vu, à une adresse ou une autre.
    pub fn seen(&self) -> u64 {
        self.addrs.iter().map(|a| a.seen).max().unwrap_or(0)
    }

    /// La MAC montrée : celle de sa première adresse, sinon la première connue.
    pub fn mac(&self) -> &str {
        self.first()
            .map(|a| a.mac.as_str())
            .filter(|m| !m.is_empty())
            .or_else(|| {
                self.addrs
                    .iter()
                    .map(|a| a.mac.as_str())
                    .find(|m| !m.is_empty())
            })
            .unwrap_or("")
    }

    /// Reprend les interfaces de 0.2.0 (gestion, média A, média B, dans cet ordre) dans ses
    /// adresses. Vrai s'il y en avait.
    pub fn migrate(&mut self) -> bool {
        if self.ifs.is_empty() {
            return false;
        }
        let mut old = std::mem::take(&mut self.ifs);
        for k in ["g", "a", "b"] {
            if let Some(a) = old.remove(k) {
                if !a.is_empty() {
                    self.addrs.push(a);
                }
            }
        }
        self.addrs
            .extend(old.into_values().filter(|a| !a.is_empty()));
        true
    }
}

/// Ce que le scan a vu : une adresse et sa MAC.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub ip: Ipv4Addr,
    pub mac: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Inventory {
    pub devices: Vec<Device>,
    /// La fin du dernier scan (ms).
    pub scanned: u64,
    /// Les plages connues : celles des cartes du serveur, gardées quand une carte disparaît.
    pub ranges: Vec<Range>,
}

const FILE: &str = "devices.json";
/// La copie du fichier de 0.2.0, gardée à la migration.
const OLD_FILE: &str = "devices-0.2.json";
/// La copie du fichier d'avant le plan par flux (0.4), gardée à la reprise.
const OLD_PLAN_FILE: &str = "devices-0.4.json";

/// Deux MAC d'un même équipement : même constructeur, à quelques unités l'une de l'autre.
#[cfg(test)]
fn siblings(a: &str, b: &str) -> bool {
    distance(a, b).is_some_and(|d| d <= 8)
}

/// L'écart entre deux MAC du même constructeur.
fn distance(a: &str, b: &str) -> Option<u64> {
    if a.len() != 17 || b.len() != 17 || a[..8] != b[..8] {
        return None;
    }
    let num = |m: &str| u64::from_str_radix(&m.replace(':', ""), 16).ok();
    Some(num(a)?.abs_diff(num(b)?))
}

pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    format!("{:x}{:x}", t, N.fetch_add(1, Ordering::Relaxed) & 0xfff)
}

/// La plage (la plus précise) qui contient une adresse.
pub fn range_in<'a>(ranges: &'a [Range], ip: &str) -> Option<&'a Range> {
    let ip: Ipv4Addr = ip.parse().ok()?;
    ranges
        .iter()
        .filter(|r| r.contains(ip))
        .min_by_key(|r| r.size())
}

/// La plage d'une adresse : celle de l'IP vue, sinon de l'IP voulue ; "" : aucune.
pub fn key_in(ranges: &[Range], a: &Addr) -> String {
    range_in(ranges, &a.ip)
        .or_else(|| range_in(ranges, &a.want))
        .map(Range::cidr)
        .unwrap_or_default()
}

impl Inventory {
    /// Lit `devices.json` ; un fichier de 0.2.0 (interfaces Gestion / Média A / Média B) est
    /// repris tel quel en adresses, copié d'abord dans `devices-0.2.json`, puis réécrit.
    pub fn load(dir: &Path) -> Inventory {
        let Ok(bytes) = std::fs::read(dir.join(FILE)) else {
            return Inventory::default();
        };
        let mut inv: Inventory = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("ERROR cannot read devices.json: {e}");
                return Inventory::default();
            }
        };
        let mut migrated = 0;
        for d in &mut inv.devices {
            if d.migrate() {
                migrated += 1;
            }
        }
        let plans = inv.devices.iter_mut().map(Device::migrate_plan).filter(|m| *m).count();
        let anc = inv.devices.iter_mut().map(Device::anc_always).filter(|m| *m).count();
        let reserved = inv.devices.iter_mut().map(Device::migrate_assign).filter(|m| *m).count();
        if reserved > 0 {
            tracing::info!("devices.json: DHCP reservations moved to {reserved} device address(es)");
        }
        if (anc > 0 || reserved > 0) && plans == 0 {
            match inv.save(dir) {
                Ok(()) => tracing::info!("devices.json: ANC on in {anc} plan(s)"),
                Err(e) => tracing::error!("ERROR cannot save devices.json: {e}"),
            }
        }
        if plans > 0 {
            let old = dir.join(OLD_PLAN_FILE);
            if !old.exists() {
                if let Err(e) = std::fs::write(&old, &bytes) {
                    tracing::warn!("WARN cannot keep {OLD_PLAN_FILE}: {e}");
                }
            }
            match inv.save(dir) {
                Ok(()) => tracing::info!("devices.json: {plans} multicast plan(s) moved to flows"),
                Err(e) => tracing::error!("ERROR cannot save devices.json: {e}"),
            }
        }
        if migrated > 0 {
            let old = dir.join(OLD_FILE);
            if !old.exists() {
                if let Err(e) = std::fs::write(&old, &bytes) {
                    tracing::warn!("WARN cannot keep {OLD_FILE}: {e}");
                }
            }
            match inv.save(dir) {
                Ok(()) => tracing::info!("devices.json: {migrated} device(s) moved to IP ranges"),
                Err(e) => tracing::error!("ERROR cannot save devices.json: {e}"),
            }
        }
        inv.sort_ranges();
        inv
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::store::write_json(&dir.join(FILE), self, false)
    }

    pub fn get(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    fn sort_ranges(&mut self) {
        self.ranges
            .sort_by_key(|r| (u32::from(r.net), std::cmp::Reverse(r.size())));
        self.ranges.dedup_by(|a, b| a.cidr() == b.cidr());
    }

    /// Les plages des cartes du serveur, ajoutées aux plages connues (la carte mise à jour) ;
    /// celles qui ont disparu restent. Vrai si quelque chose a changé.
    pub fn learn_ranges(&mut self, here: &[Range]) -> bool {
        let before = self.ranges.clone();
        for r in here {
            match self
                .ranges
                .iter_mut()
                .find(|x| x.last.is_none() && x.net == r.net && x.prefix == r.prefix)
            {
                Some(x) => x.iface = r.iface.clone(),
                None => self.ranges.push(r.clone()),
            }
        }
        self.sort_ranges();
        self.ranges != before
    }

    /// Les équipements qui ont une adresse dans une plage ST 2110 deviennent ST 2110 (jamais
    /// l'inverse : un équipement marqué à la main le reste). Vrai si quelque chose a changé.
    pub fn mark_2110(&mut self) -> bool {
        let media: Vec<Range> = self.ranges.iter().filter(|r| r.st2110).cloned().collect();
        if media.is_empty() {
            return false;
        }
        let mut changed = false;
        for d in &mut self.devices {
            if !d.st2110
                && d.addrs.iter().any(|a| {
                    [a.ip.as_str(), a.want.as_str()]
                        .iter()
                        .any(|ip| ip.parse().is_ok_and(|ip| media.iter().any(|r| r.contains(ip))))
                })
            {
                d.st2110 = true;
                changed = true;
            }
        }
        changed
    }

    /// La plage d'une adresse ("" : aucune).
    pub fn key(&self, a: &Addr) -> String {
        key_in(&self.ranges, a)
    }

    /// Les IP prises : vues au scan ou déclarées (fixes ou réservations DHCP), d'un équipement ou
    /// d'un autre. Un équipement hors ligne garde sa dernière IP vue : une machine éteinte ne
    /// libère pas la sienne.
    pub fn taken(&self) -> Vec<u32> {
        self.devices
            .iter()
            .flat_map(|d| d.addrs.iter())
            .flat_map(|a| [ip_num(&a.ip), ip_num(&a.want)])
            .flatten()
            .collect()
    }

    /// Les IP libres de chaque plage connue (par CIDR) ; `own` : les IP du serveur, prises.
    pub fn free(&self, own: &[Ipv4Addr]) -> BTreeMap<String, Vec<Gap>> {
        let mut taken = self.taken();
        taken.extend(own.iter().map(|ip| u32::from(*ip)));
        // Une IP d'une plage plus petite contenue (une plage « de … à … » dans un réseau) est
        // libre dans celle-là seulement.
        self.ranges
            .iter()
            .map(|r| {
                let (lo, hi) = r.hosts();
                let mut t = taken.clone();
                for x in self.ranges.iter().filter(|x| x.size() < r.size()) {
                    let (a, b) = x.hosts();
                    t.extend(a.max(lo)..=b.min(hi));
                }
                (r.cidr(), free_gaps(r, &t))
            })
            .collect()
    }

    /// Ce que le scan a vu, à l'instant `now`. Chaque adresse va à son équipement : la même MAC
    /// et la même IP ; sinon l'IP voulue d'une adresse sans MAC (ou de cette MAC) ; sinon une
    /// adresse de cette MAC dans la même plage qui n'est plus vue (l'IP a changé) ; sinon une
    /// nouvelle adresse de l'équipement qui a cette MAC, ou une MAC voisine (une autre carte de la
    /// même machine) ; sinon un nouvel équipement.
    pub fn observe(&mut self, seen: &[Seen], now: u64) {
        let pairs: HashSet<(String, String)> = seen
            .iter()
            .map(|s| (s.mac.clone(), s.ip.to_string()))
            .collect();
        let touch = |a: &mut Addr, s: &Seen| {
            a.mac = s.mac.clone();
            a.ip = s.ip.to_string();
            a.seen = now;
        };
        let mut rest = Vec::new();
        for s in seen {
            let ip = s.ip.to_string();
            match self.find(|_, a| a.mac == s.mac && a.ip == ip) {
                Some((x, k)) => touch(&mut self.devices[x].addrs[k], s),
                None => rest.push(s),
            }
        }
        let ranges = self.ranges.clone();
        for s in rest {
            let ip = s.ip.to_string();
            let key = range_in(&ranges, &ip).map(Range::cidr).unwrap_or_default();
            let stale =
                |a: &Addr| a.ip.is_empty() || !pairs.contains(&(a.mac.clone(), a.ip.clone()));
            let declared =
                self.find(|_, a| a.want == ip && (a.mac.is_empty() || a.mac == s.mac) && stale(a));
            let moved =
                || self.find(|_, a| a.mac == s.mac && key_in(&ranges, a) == key && stale(a));
            if let Some((x, k)) = declared.or_else(moved) {
                touch(&mut self.devices[x].addrs[k], s);
                continue;
            }
            // Une autre adresse du même port, ou une carte voisine de la même machine.
            let same_mac = self
                .devices
                .iter()
                .position(|d| d.addrs.iter().any(|a| a.mac == s.mac));
            let sibling = || {
                self.devices
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| !d.addrs.iter().any(|a| key_in(&ranges, a) == key))
                    .filter_map(|(x, d)| {
                        d.addrs
                            .iter()
                            .filter_map(|a| distance(&a.mac, &s.mac))
                            .filter(|n| *n <= 8)
                            .min()
                            .map(|n| (n, x))
                    })
                    .min()
                    .map(|(_, x)| x)
            };
            let x = match same_mac.or_else(sibling) {
                Some(x) => x,
                None => {
                    self.devices.push(Device {
                        id: new_id(),
                        kind: "q".into(),
                        first: now,
                        ..Device::default()
                    });
                    self.devices.len() - 1
                }
            };
            let mut a = Addr::default();
            touch(&mut a, s);
            self.devices[x].addrs.push(a);
        }
        self.scanned = now;
    }

    /// La première adresse (équipement, indice) qui convient.
    fn find(&self, f: impl Fn(&Device, &Addr) -> bool) -> Option<(usize, usize)> {
        self.devices
            .iter()
            .enumerate()
            .find_map(|(x, d)| d.addrs.iter().position(|a| f(d, a)).map(|k| (x, k)))
    }

    /// Les écarts et les conflits de chaque équipement, adresse par adresse ; `leases` : les baux
    /// DHCP vus par le snooping des switchs.
    pub fn flags(&self, now: u64, window: u64, leases: &Leases) -> BTreeMap<String, Flags> {
        let online = |a: &Addr| a.seen > 0 && now.saturating_sub(a.seen) <= window;
        // Les plages où sont la plupart des équipements ST 2110 en ligne : un équipement ST 2110
        // en ligne sans rien dans l'une d'elles y est « Absent ».
        let live: Vec<usize> = (0..self.devices.len())
            .filter(|&x| self.devices[x].st2110 && self.devices[x].addrs.iter().any(online))
            .collect();
        // Une adresse compte aussi dans les plages qui contiennent la sienne (une plage « de … à … »
        // dans un réseau).
        let cover: Vec<BTreeSet<String>> = self
            .devices
            .iter()
            .map(|d| {
                d.addrs
                    .iter()
                    .filter_map(|a| a.shown().parse::<Ipv4Addr>().ok())
                    .flat_map(|ip| self.ranges.iter().filter(move |r| r.contains(ip)).map(Range::cidr))
                    .collect()
            })
            .collect();
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for &x in &live {
            for k in &cover[x] {
                *count.entry(k).or_default() += 1;
            }
        }
        let needed: Vec<&str> = count
            .iter()
            .filter(|(_, c)| **c >= 2 && **c * 2 >= live.len())
            .map(|(k, _)| *k)
            .collect();
        let mut out: BTreeMap<String, Flags> = BTreeMap::new();
        for (x, d) in self.devices.iter().enumerate() {
            let mut f = Flags {
                online: d.addrs.iter().any(online),
                ..Flags::default()
            };
            for a in &d.addrs {
                let lease = leases
                    .get(&a.ip)
                    .filter(|l| !a.ip.is_empty() && (l.mac == a.mac || a.mac.is_empty()));
                let st = cell(a, lease.is_some());
                let by = match lease {
                    Some(l) if st == Cell::Dhcp && a.mode.is_auto() => l.by.clone(),
                    _ => String::new(),
                };
                if matches!(st, Cell::Unset | Cell::Dhcp | Cell::Diff) {
                    f.nofix = true;
                }
                if st == Cell::Dhcp {
                    f.dhcp = true;
                }
                f.cells.push(st);
                f.by.push(by);
            }
            if d.st2110 && f.online {
                for k in &needed {
                    if !cover[x].contains(*k) {
                        f.absent.push(k.to_string());
                        f.nofix = true;
                    }
                }
            }
            out.insert(d.id.clone(), f);
        }
        // Les conflits : une IP voulue par deux équipements ; une IP vue chez l'un, voulue par un
        // autre ; une IP vue chez deux équipements à la fois.
        let mut by_want: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        let mut by_ip: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (x, d) in self.devices.iter().enumerate() {
            for (k, a) in d.addrs.iter().enumerate() {
                if !a.want.is_empty() {
                    by_want.entry(&a.want).or_default().push((x, k));
                }
                if !a.ip.is_empty() {
                    by_ip.entry(&a.ip).or_default().push((x, k));
                }
            }
        }
        let none = Vec::new();
        for (x, d) in self.devices.iter().enumerate() {
            for (k, i) in d.addrs.iter().enumerate() {
                let others = by_want
                    .get(i.want.as_str())
                    .filter(|_| !i.want.is_empty())
                    .unwrap_or(&none)
                    .iter()
                    .chain(by_want.get(i.ip.as_str()).unwrap_or(&none))
                    .chain(by_ip.get(i.ip.as_str()).unwrap_or(&none));
                for &(y, l) in others {
                    if x == y {
                        continue;
                    }
                    let e = &self.devices[y];
                    let j = &e.addrs[l];
                    let want_want = !i.want.is_empty() && i.want == j.want;
                    let seen_want = !i.ip.is_empty()
                        && online(i)
                        && i.ip == j.want
                        && i.ip != i.want
                        && j.mac != i.mac;
                    let seen_seen = !i.ip.is_empty()
                        && i.ip != i.want
                        && online(i)
                        && online(j)
                        && i.ip == j.ip
                        && i.mac != j.mac;
                    if want_want || seen_want || seen_seen {
                        let f = out.get_mut(&d.id).unwrap();
                        f.conflict = true;
                        f.cells[k] = Cell::Conflict;
                        let with = e.title();
                        if !f.with.contains(&with) {
                            f.with.push(with);
                        }
                    }
                }
            }
        }
        out
    }

    /// Les réservations DHCP : (nom, MAC, IP) des adresses des équipements en « Réservation
    /// DHCP » qui ont une MAC et une IP fixe ; plusieurs pour un équipement : `-1`, `-2`…
    pub fn reservations(&self) -> Vec<(String, String, String)> {
        let mut v = Vec::new();
        for d in &self.devices {
            let mut list: Vec<&Addr> = d
                .addrs
                .iter()
                .filter(|a| a.reserve && !a.mac.is_empty() && a.want.parse::<Ipv4Addr>().is_ok())
                .collect();
            list.sort_by_key(|a| ip_num(&a.want));
            let base = match slug(d.label()) {
                s if s.is_empty() => format!("eq-{}", d.mac().replace(':', "")),
                s => s,
            };
            for (k, a) in list.iter().enumerate() {
                let name = if list.len() == 1 {
                    base.clone()
                } else {
                    format!("{base}-{}", k + 1)
                };
                v.push((name, a.mac.clone(), a.want.clone()));
            }
        }
        v
    }

    /// Les noms trouvés au scan (DNS, mDNS, NetBIOS), rangés sur les équipements qui ont ces
    /// adresses : un nom trouvé est gardé (la première adresse qui en a un) ; des réponses toutes
    /// sans nom retirent l'ancien ; sans réponse, rien ne change.
    pub fn apply_names(&mut self, found: &names::Found) {
        let by: HashMap<(String, Src), &Option<String>> = found
            .iter()
            .map(|(ip, src, n)| ((ip.to_string(), *src), n))
            .collect();
        for d in &mut self.devices {
            let mut addrs: Vec<&Addr> = d.addrs.iter().collect();
            addrs.sort_by_key(|a| ip_num(a.shown()));
            for src in Src::LOOKUPS {
                let answers: Vec<&Option<String>> = addrs
                    .iter()
                    .filter_map(|a| by.get(&(a.ip.clone(), src)).copied())
                    .collect();
                match answers.iter().find_map(|a| a.as_ref()) {
                    Some(n) => {
                        d.found.insert(src, n.clone());
                    }
                    None if !answers.is_empty() => {
                        d.found.remove(&src);
                    }
                    None => {}
                }
            }
        }
    }

    /// Les sysName LLDP vus par les switchs, rangés sur les équipements : par la MAC du châssis
    /// ou du port, sinon par l'adresse de gestion annoncée. Vrai si un nom a changé.
    pub fn lldp_names(&mut self, neighbors: &[Neighbor]) -> bool {
        let mut changed = false;
        for d in &mut self.devices {
            let hit = neighbors.iter().find(|n| {
                let macs = [crate::nxos::mac(&n.chassis), crate::nxos::mac(&n.port)];
                let by_mac = d
                    .addrs
                    .iter()
                    .any(|i| !i.mac.is_empty() && macs.iter().flatten().any(|m| *m == i.mac));
                let by_ip = n.mgmt.is_some_and(|ip| {
                    let ip = ip.to_string();
                    d.addrs.iter().any(|i| i.ip == ip)
                });
                !names::short(&n.name).is_empty() && (by_mac || by_ip)
            });
            if let Some(n) = hit {
                let name = names::short(&n.name);
                if d.found.get(&Src::Lldp) != Some(&name) {
                    d.found.insert(Src::Lldp, name);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Retire des équipements (leur ID 2110, leurs IP fixes et leurs flux avec eux). Refusé si
    /// l'un a des flux dans le plan et `flows` est faux : (ids inconnus, flux qui retiennent).
    pub fn remove(&mut self, ids: &[String], flows: bool) -> Result<usize, String> {
        for id in ids {
            let d = self.get(id).ok_or("no such device")?;
            if !flows && d.has_plan() {
                return Err("this device has flows".into());
            }
        }
        let n = self.devices.len();
        self.devices.retain(|d| !ids.contains(&d.id));
        Ok(n - self.devices.len())
    }

    /// Où chercher les ports ouverts : chaque équipement vu depuis `window` ms, à son IP dans la
    /// plage de gestion (celle de `mgmt`), sinon à sa première IP vue.
    pub fn port_targets(
        &self,
        mgmt: Option<Ipv4Addr>,
        now: u64,
        window: u64,
    ) -> Vec<(String, Ipv4Addr)> {
        let range = mgmt.and_then(|ip| range_in(&self.ranges, &ip.to_string()));
        self.devices
            .iter()
            .filter_map(|d| {
                let mut ips: Vec<(Ipv4Addr, bool)> = d
                    .addrs
                    .iter()
                    .filter(|a| a.seen > 0 && a.seen + window >= now)
                    .filter_map(|a| a.ip.parse().ok())
                    .map(|ip| (ip, range.is_some_and(|r| r.contains(ip))))
                    .collect();
                ips.sort_by_key(|&(ip, m)| (!m, u32::from(ip)));
                ips.first().map(|&(ip, _)| (d.id.clone(), ip))
            })
            .collect()
    }

    /// Les ports ouverts trouvés ; les équipements non essayés gardent les leurs.
    pub fn set_ports(&mut self, found: Vec<(String, Vec<crate::ports::OpenPort>)>) {
        for (id, p) in found {
            if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
                d.ports = p;
            }
        }
    }

    /// Le constructeur d'un équipement (d'après ses MAC).
    pub fn vendor(d: &Device) -> String {
        std::iter::once(d.mac())
            .chain(d.addrs.iter().map(|a| a.mac.as_str()))
            .find_map(oui::vendor)
            .unwrap_or_default()
            .to_string()
    }
}

/// L'état d'une adresse dans le tableau.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Cell {
    /// Ni IP vue ni IP voulue (une MAC seule).
    None,
    /// L'IP vue est l'IP voulue (ou pas encore vue), ou « Fixe » choisi à la main.
    Fixed,
    /// Vue sans IP fixe dans le plan (on ne sait pas comment elle l'a eue).
    Unset,
    /// Donnée par DHCP : vue par le snooping d'un switch, ou choisi à la main.
    Dhcp,
    /// Vue à une autre adresse que celle voulue.
    Diff,
    /// Une IP prise par deux équipements.
    Conflict,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Flags {
    pub online: bool,
    pub nofix: bool,
    /// Une adresse au moins en DHCP.
    pub dhcp: bool,
    pub conflict: bool,
    /// Les équipements avec qui il est en conflit.
    pub with: Vec<String>,
    /// L'état de chaque adresse (dans l'ordre de `Device::addrs`).
    pub cells: Vec<Cell>,
    /// Le switch dont le snooping DHCP a vu le bail, pour chaque adresse ("" : aucun).
    pub by: Vec<String>,
    /// Les plages des équipements ST 2110 où il n'a rien.
    pub absent: Vec<String>,
}

/// Un bail DHCP vu par le snooping d'un switch : la MAC qui l'a, le switch qui l'a vu.
#[derive(Clone, Debug, PartialEq)]
pub struct Lease {
    pub mac: String,
    pub by: String,
}

/// Les baux par adresse.
pub type Leases = HashMap<String, Lease>;

/// L'état d'une adresse. L'écart (IP vue ≠ IP fixe déclarée) passe avant le badge ; le badge
/// choisi à la main passe avant celui calculé ; calculé : Fixe si l'IP vue est l'IP fixe, DHCP si
/// le snooping l'a vue, sinon Non fixée. Les conflits sont posés ensuite.
pub fn cell(i: &Addr, leased: bool) -> Cell {
    if i.ip.is_empty() && i.want.is_empty() {
        return Cell::None;
    }
    if !i.ip.is_empty() && !i.want.is_empty() && i.ip != i.want {
        return Cell::Diff;
    }
    match i.mode {
        Mode::Fixed => Cell::Fixed,
        Mode::Dhcp => Cell::Dhcp,
        Mode::Auto if !i.want.is_empty() => Cell::Fixed,
        Mode::Auto if leased => Cell::Dhcp,
        Mode::Auto => Cell::Unset,
    }
}

/// Un nom pour un fichier de configuration : minuscules, chiffres, tirets.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c.to_ascii_lowercase(),
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Les réservations pour dnsmasq (`dhcp-host=…`).
pub fn dnsmasq(r: &[(String, String, String)]) -> String {
    let mut s = String::from("# Strata Network : réservations DHCP (dnsmasq)\n");
    for (name, mac, ip) in r {
        s.push_str(&format!("dhcp-host={mac},{ip},{name}\n"));
    }
    s
}

/// Les réservations pour ISC dhcpd (`host … { … }`).
pub fn isc(r: &[(String, String, String)]) -> String {
    let mut s = String::from("# Strata Network : réservations DHCP (ISC dhcpd)\n");
    for (name, mac, ip) in r {
        s.push_str(&format!(
            "host {name} {{\n  hardware ethernet {mac};\n  fixed-address {ip};\n}}\n"
        ));
    }
    s
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn seen(ip: &str, mac: &str) -> Seen {
        Seen {
            ip: ip.parse().unwrap(),
            mac: mac.into(),
        }
    }

    /// Les quatre plages d'essai : 10.0.0.0/24, 10.0.1.0/24, 192.168.10.0/24, 192.168.20.0/24.
    pub fn ranges() -> Vec<Range> {
        [
            ("10.0.0.10", "eno1"),
            ("10.0.1.10", "eno2"),
            ("192.168.10.10", "ens1f0"),
            ("192.168.20.10", "ens1f1"),
        ]
        .iter()
        .map(|(ip, i)| Range::of(ip.parse().unwrap(), 24, i))
        .collect()
    }

    pub fn addr(mac: &str, ip: &str, want: &str) -> Addr {
        Addr {
            mac: mac.into(),
            ip: ip.into(),
            want: want.into(),
            seen: if ip.is_empty() { 0 } else { 1000 },
            ..Addr::default()
        }
    }

    fn dev(name: &str, addrs: &[(&str, &str, &str)]) -> Device {
        Device {
            id: name.into(),
            name: name.into(),
            kind: "cam".into(),
            st2110: true,
            known: true,
            addrs: addrs.iter().map(|(m, i, w)| addr(m, i, w)).collect(),
            ..Device::default()
        }
    }

    fn inv_with(devices: Vec<Device>) -> Inventory {
        Inventory {
            devices,
            scanned: 0,
            ranges: ranges(),
        }
    }

    #[test]
    fn ranges_by_hand() {
        let r = Range::parse("10.0.0.100-150").unwrap();
        assert_eq!((r.cidr(), r.size()), ("10.0.0.100-10.0.0.150".to_string(), 51));
        assert!(r.contains("10.0.0.150".parse().unwrap()) && !r.contains("10.0.0.151".parse().unwrap()));
        assert_eq!(Range::parse("10.0.1.7/24").unwrap().cidr(), "10.0.1.0/24");
        assert!(Range::parse("10.0.0.9-10.0.0.1").is_none() && Range::parse("10.0.0/24").is_none());
        let mut inv = Inventory::default();
        inv.learn_ranges(&[Range::of("10.0.0.1".parse().unwrap(), 24, "eno1")]);
        inv.ranges.push(Range { st2110: true, manual: true, ..r });
        inv.learn_ranges(&[]);
        // La plus petite plage qui contient l'adresse est la sienne.
        assert_eq!(range_in(&inv.ranges, "10.0.0.120").unwrap().cidr(), "10.0.0.100-10.0.0.150");
        assert_eq!(range_in(&inv.ranges, "10.0.0.20").unwrap().cidr(), "10.0.0.0/24");
        // Ses IP libres ne le sont pas aussi dans le réseau qui la contient.
        let free = inv.free(&[]);
        assert_eq!(gaps_len(&free["10.0.0.100-10.0.0.150"]), 51);
        assert_eq!(gaps_len(&free["10.0.0.0/24"]), 254 - 51);
        // Une plage ST 2110 : ses équipements le deviennent.
        inv.devices.push(Device {
            id: "x".into(),
            addrs: vec![Addr { ip: "10.0.0.120".into(), ..Addr::default() }],
            ..Device::default()
        });
        inv.devices.push(Device {
            id: "y".into(),
            addrs: vec![Addr { want: "10.0.0.20".into(), ..Addr::default() }],
            ..Device::default()
        });
        assert!(inv.mark_2110());
        assert!(inv.devices[0].st2110 && !inv.devices[1].st2110);
        assert!(!inv.mark_2110());
    }

    #[test]
    fn reservations_by_address() {
        let old = r#"{"devices":[{"id":"a","assign":"dhcp","addrs":[{"mac":"00:11:22:33:44:55","ip":"10.0.0.5","want":"10.0.0.5"},{"mac":"00:11:22:33:44:56","ip":"10.0.0.6"}]},
            {"id":"b","assign":"manual","addrs":[{"mac":"00:11:22:33:44:57","want":"10.0.0.7"}]}]}"#;
        let mut inv: Inventory = serde_json::from_str(old).unwrap();
        assert!(inv.devices.iter_mut().all(Device::migrate_assign));
        assert_eq!(inv.devices[0].addrs.iter().map(|a| a.reserve).collect::<Vec<_>>(), [true, false]);
        assert!(!inv.devices[1].addrs[0].reserve);
        assert_eq!(inv.reservations().len(), 1);
        // Plus d'« Attribution » écrite : la reprise ne se refait pas.
        let again: Inventory = serde_json::from_str(&serde_json::to_string(&inv).unwrap()).unwrap();
        assert!(again.devices.iter().all(|d| d.assign.is_none()));
        assert!(again.devices[0].addrs[0].reserve);
    }

    #[test]
    fn ranges_and_keys() {
        let r = Range::of("192.168.10.77".parse().unwrap(), 23, "ens1f0");
        assert_eq!(r.cidr(), "192.168.10.0/23");
        assert!(r.contains("192.168.11.5".parse().unwrap()));
        assert!(!r.contains("192.168.12.5".parse().unwrap()));
        let mut inv = inv_with(Vec::new());
        assert_eq!(inv.key(&addr("", "10.0.1.9", "")), "10.0.1.0/24");
        // L'IP vue d'abord, sinon l'IP voulue ; hors de toute plage : "".
        assert_eq!(inv.key(&addr("", "", "192.168.20.4")), "192.168.20.0/24");
        assert_eq!(inv.key(&addr("", "172.16.0.1", "10.0.0.5")), "10.0.0.0/24");
        assert_eq!(inv.key(&addr("", "172.16.0.1", "")), "");
        // Une carte retrouvée change de nom ; une plage disparue reste.
        assert!(!inv.learn_ranges(&ranges()[..2]));
        assert!(inv.learn_ranges(&[Range::of("10.0.0.10".parse().unwrap(), 24, "bond0")]));
        assert_eq!(
            (inv.ranges.len(), inv.ranges[0].iface.as_str()),
            (4, "bond0")
        );
        assert!(inv.learn_ranges(&[Range::of("172.16.0.1".parse().unwrap(), 16, "eno3")]));
        assert_eq!(inv.ranges[2].cidr(), "172.16.0.0/16");
    }

    #[test]
    fn migrating_0_2_0() {
        // Un équipement enregistré par 0.2.0 : une interface par réseau.
        let old = r#"{"devices":[{"id":"cam1","name":"CAM 1","kind":"cam","st2110":true,"id2110":23,
            "assign":"dhcp","manual":false,"known":true,
            "ifs":{"a":{"mac":"08:00:46:a1:01:12","ip":"192.168.10.31","want":"192.168.10.31","seen":5,"at":"leaf-a1:Eth1/2","mode":"fixed"},
                   "b":{"mac":"","ip":"","want":"192.168.20.31","seen":0,"at":""},
                   "g":{"mac":"08:00:46:a1:01:11","ip":"10.0.0.31","want":"10.0.0.30","seen":5,"at":"gestion:Eth1/7"}},
            "flows":[{"part":20,"count":1}],"first":1,"found":{"dns":"cam1"}}],"scanned":7}"#;
        let dir = std::env::temp_dir().join(format!("strata-network-test-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), old).unwrap();
        let mut inv = Inventory::load(&dir);
        let d = &inv.devices[0];
        assert!(d.ifs.is_empty());
        assert_eq!(d.addrs.len(), 3);
        // Gestion, A, B dans cet ordre ; rien de perdu.
        assert_eq!(d.addrs[0].want, "10.0.0.30");
        assert_eq!(d.addrs[0].at, "gestion:Eth1/7");
        assert_eq!((d.addrs[1].mode, d.addrs[1].seen), (Mode::Fixed, 5));
        assert_eq!(d.addrs[2].want, "192.168.20.31");
        assert_eq!(
            (d.id2110, d.mcast.len(), d.found[&Src::Dns].as_str()),
            (23, 1, "cam1")
        );
        // Le plan d'avant (suites par partie) est repris en flux, sa copie gardée.
        assert_eq!(d.mcast[0].video, Some(20));
        assert!(d.flows.is_empty() && dir.join(OLD_PLAN_FILE).exists());
        assert_eq!(d.mac(), "08:00:46:a1:01:11");
        // Le fichier d'avant est gardé, le nouveau n'a plus d'interfaces.
        assert!(dir.join(OLD_FILE).exists());
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("\"addrs\"") && !text.contains("\"ifs\""));
        assert!(text.contains("\"mcast\"") && !text.contains("\"flows\""));
        // Chaque IP est dans la plage qui la contient.
        inv.learn_ranges(&ranges());
        let keys: Vec<String> = inv.devices[0].addrs.iter().map(|a| inv.key(a)).collect();
        assert_eq!(keys, ["10.0.0.0/24", "192.168.10.0/24", "192.168.20.0/24"]);
        // Relu : la même chose, sans nouvelle migration.
        let again = Inventory::load(&dir);
        assert_eq!(again.devices[0].addrs, inv.devices[0].addrs);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn observing() {
        let mut inv = inv_with(Vec::new());
        // Déclaré à la main, jamais vu : rattaché par son IP voulue.
        inv.devices.push(Device {
            id: "cam4".into(),
            name: "CAM 4".into(),
            manual: true,
            known: true,
            addrs: vec![addr("", "", "10.0.0.34")],
            ..Device::default()
        });
        inv.observe(
            &[
                seen("10.0.0.34", "08:00:46:a1:01:14"),
                seen("10.0.0.118", "08:00:46:a1:01:19"),
                // Une MAC voisine sur une autre plage : la même machine.
                seen("192.168.10.118", "08:00:46:a1:01:1a"),
                seen("10.0.0.121", "7c:2e:0d:11:4e:02"),
                // Deux IP sur le même port, dans la même plage.
                seen("10.0.0.122", "7c:2e:0d:11:4e:02"),
            ],
            5000,
        );
        assert_eq!(inv.devices.len(), 3);
        let cam4 = inv.get("cam4").unwrap();
        assert_eq!(cam4.addrs[0].mac, "08:00:46:a1:01:14");
        assert_eq!(cam4.seen(), 5000);
        let new = &inv.devices[1];
        assert!(!new.known && !new.st2110);
        assert_eq!(new.addrs[1].ip, "192.168.10.118");
        assert_eq!(Inventory::vendor(new), "Sony");
        assert_eq!(inv.devices[2].addrs.len(), 2);
        assert_eq!(inv.devices[2].first_ip(), "10.0.0.121");
        // Revu : .121 a changé pour .125, .122 reste ; le même équipement, la même adresse.
        inv.observe(
            &[
                seen("10.0.0.125", "7c:2e:0d:11:4e:02"),
                seen("10.0.0.122", "7c:2e:0d:11:4e:02"),
            ],
            9000,
        );
        assert_eq!(inv.devices.len(), 3);
        let ips: Vec<&str> = inv.devices[2].addrs.iter().map(|a| a.ip.as_str()).collect();
        assert_eq!(ips, ["10.0.0.125", "10.0.0.122"]);
        // Une 2e carte de la caméra, voisine, sur une plage où elle a déjà une adresse : un
        // autre équipement (deux machines voisines).
        inv.observe(&[seen("10.0.0.119", "08:00:46:a1:01:1b")], 9500);
        assert_eq!(inv.devices.len(), 4);
        assert!(siblings("08:00:46:a1:01:19", "08:00:46:a1:01:1a"));
        assert!(!siblings("08:00:46:a1:01:19", "08:00:46:a1:02:19"));
        assert!(!siblings("08:00:46:a1:01:19", "08:00:47:a1:01:19"));
    }

    #[test]
    fn conflicts_and_gaps() {
        let mut inv = inv_with(Vec::new());
        inv.devices.push(dev(
            "cam1",
            &[
                ("08:00:46:a1:01:11", "10.0.0.31", "10.0.0.31"),
                ("08:00:46:a1:01:12", "192.168.10.31", "192.168.10.31"),
                ("08:00:46:a1:01:13", "192.168.20.31", "192.168.20.31"),
            ],
        ));
        // L'encodeur est vu sur l'IP de CAM 1 en 192.168.10 : conflit (même IP, deux MAC).
        inv.devices.push(dev(
            "enc",
            &[
                ("00:1c:ea:20:10:09", "10.0.0.80", "10.0.0.80"),
                ("00:1c:ea:20:10:0a", "192.168.10.31", "192.168.10.80"),
                ("00:1c:ea:20:10:0b", "192.168.20.80", "192.168.20.80"),
            ],
        ));
        // Vu ailleurs que son IP voulue : un écart.
        inv.devices.push(dev(
            "mv",
            &[
                ("00:0b:72:30:bb:02", "10.0.0.61", "10.0.0.60"),
                ("", "", "192.168.10.60"),
            ],
        ));
        // Sans IP voulue : non fixée ; rien en 192.168.20 : absent.
        inv.devices.push(dev(
            "new",
            &[
                ("08:00:46:a1:01:19", "10.0.0.118", ""),
                ("08:00:46:a1:01:1a", "192.168.10.118", ""),
            ],
        ));
        // Deux IP voulues identiques ; deux IP d'un même équipement dans une plage.
        let mut x = dev("x", &[("", "", "10.0.0.200"), ("", "", "10.0.0.201")]);
        x.st2110 = false;
        let mut y = dev("y", &[("", "", "10.0.0.200")]);
        y.st2110 = false;
        inv.devices.extend([x, y]);
        let f = inv.flags(1500, 600_000, &Leases::new());
        assert!(f["enc"].conflict && f["enc"].cells[1] == Cell::Conflict);
        assert_eq!(f["enc"].cells[0], Cell::Fixed);
        assert_eq!(f["enc"].with, vec!["cam1"]);
        assert!(!f["cam1"].conflict);
        assert_eq!(f["cam1"].cells, vec![Cell::Fixed; 3]);
        assert!(!f["cam1"].nofix && f["cam1"].absent.is_empty());
        assert_eq!(f["mv"].cells[0], Cell::Diff);
        assert_eq!(f["new"].cells, vec![Cell::Unset, Cell::Unset]);
        assert_eq!(f["new"].absent, vec!["192.168.20.0/24"]);
        assert!(f["new"].nofix && !f["new"].dhcp);
        // Deux ST 2110 en ligne sur quatre sont en 192.168.20 (la moitié) : mv y est absent aussi.
        assert_eq!(f["mv"].absent, vec!["192.168.20.0/24"]);
        assert!(f["x"].conflict && f["y"].conflict);
        assert_eq!(f["x"].cells, vec![Cell::Conflict, Cell::Fixed]);
        assert!(f["x"].absent.is_empty());
        assert!(f["cam1"].online);
        // Plus vu depuis longtemps : hors ligne, plus de conflit de vue ni d'absence.
        let f = inv.flags(10_000_000, 600_000, &Leases::new());
        assert!(!f["cam1"].online);
        assert!(!f["enc"].conflict);
        assert!(f["new"].absent.is_empty());
    }

    #[test]
    fn dhcp_export() {
        let mut inv = inv_with(Vec::new());
        inv.devices.push(dev(
            "CAM 1 Plateau",
            &[
                ("08:00:46:a1:01:11", "10.0.0.31", "10.0.0.31"),
                ("08:00:46:a1:01:12", "", "192.168.10.31"),
                ("08:00:46:a1:01:11", "", "10.0.0.32"),
                ("", "", "192.168.20.31"),
            ],
        ));
        inv.devices.push(dev(
            "Poste",
            &[("18:66:da:31:02:10", "10.0.0.150", "10.0.0.150")],
        ));
        // Réglée dans l'équipement : pas de réservation.
        inv.devices.push(dev("Mélangeur", &[("00:0f:9b:44:10:02", "", "10.0.0.40")]));
        for d in inv.devices.iter_mut().filter(|d| d.name != "Mélangeur") {
            for a in &mut d.addrs {
                a.reserve = true;
            }
        }
        let r = inv.reservations();
        assert_eq!(r.len(), 4);
        let d = dnsmasq(&r);
        assert_eq!(
            d.lines().nth(1),
            Some("dhcp-host=08:00:46:a1:01:11,10.0.0.31,cam-1-plateau-1")
        );
        assert!(d.contains("dhcp-host=08:00:46:a1:01:11,10.0.0.32,cam-1-plateau-2\n"));
        assert!(d.contains("dhcp-host=18:66:da:31:02:10,10.0.0.150,poste\n"));
        assert!(isc(&r).contains("host cam-1-plateau-3 {\n  hardware ethernet 08:00:46:a1:01:12;\n  fixed-address 192.168.10.31;\n}"));
        assert_eq!(slug("Mélangeur 2 · régie"), "melangeur-2-regie");
    }

    #[test]
    fn badge_priority() {
        let i = |ip: &str, want: &str, mode: Mode| Addr {
            mac: "7c:2e:0d:11:4e:02".into(),
            ip: ip.into(),
            want: want.into(),
            seen: 1000,
            mode,
            ..Addr::default()
        };
        // Auto : Fixe si l'IP vue est l'IP fixe, Écart sinon, DHCP seulement par le snooping,
        // sinon Non fixée.
        assert_eq!(
            cell(&i("10.0.0.5", "10.0.0.5", Mode::Auto), false),
            Cell::Fixed
        );
        assert_eq!(
            cell(&i("10.0.0.5", "10.0.0.5", Mode::Auto), true),
            Cell::Fixed
        );
        assert_eq!(
            cell(&i("10.0.0.6", "10.0.0.5", Mode::Auto), false),
            Cell::Diff
        );
        assert_eq!(cell(&i("10.0.0.6", "", Mode::Auto), true), Cell::Dhcp);
        assert_eq!(cell(&i("10.0.0.6", "", Mode::Auto), false), Cell::Unset);
        // Choisi à la main : tel quel, sauf l'écart, qui reste signalé.
        assert_eq!(cell(&i("10.0.0.6", "", Mode::Fixed), true), Cell::Fixed);
        assert_eq!(cell(&i("10.0.0.6", "", Mode::Dhcp), false), Cell::Dhcp);
        assert_eq!(
            cell(&i("10.0.0.5", "10.0.0.5", Mode::Dhcp), false),
            Cell::Dhcp
        );
        assert_eq!(
            cell(&i("10.0.0.6", "10.0.0.5", Mode::Fixed), false),
            Cell::Diff
        );
        assert_eq!(cell(&i("", "", Mode::Fixed), false), Cell::None);

        // Dans le tableau, IP par IP : le snooping (même MAC) donne DHCP et son switch ; un
        // conflit passe avant un badge choisi à la main.
        let mut a = dev(
            "a",
            &[
                ("7c:2e:0d:11:4e:02", "10.0.0.121", ""),
                ("7c:2e:0d:11:4e:02", "10.0.0.122", ""),
            ],
        );
        a.st2110 = false;
        a.addrs[1].mode = Mode::Fixed;
        let mut b = dev("b", &[("00:02:c5:aa:12:aa", "10.0.0.124", "")]);
        b.st2110 = false;
        b.addrs[0].mode = Mode::Fixed;
        let mut c = dev("c", &[("00:02:c5:aa:12:ab", "10.0.0.130", "10.0.0.124")]);
        c.st2110 = false;
        c.addrs[0].mode = Mode::Dhcp;
        let inv = inv_with(vec![a, b, c]);
        let mut leases = Leases::new();
        leases.insert(
            "10.0.0.121".into(),
            Lease {
                mac: "7c:2e:0d:11:4e:02".into(),
                by: "Gestion".into(),
            },
        );
        // Un bail pour une autre MAC ne compte pas.
        leases.insert(
            "10.0.0.124".into(),
            Lease {
                mac: "08:00:46:a1:01:19".into(),
                by: "Gestion".into(),
            },
        );
        let f = inv.flags(1500, 600_000, &leases);
        assert_eq!(f["a"].cells, vec![Cell::Dhcp, Cell::Fixed]);
        assert_eq!(f["a"].by, vec!["Gestion".to_string(), String::new()]);
        assert!(f["a"].dhcp && f["a"].nofix);
        // Fixe choisi à la main, mais une autre fiche veut cette IP : le conflit reste.
        assert_eq!(f["b"].cells[0], Cell::Conflict);
        assert_eq!(f["c"].cells[0], Cell::Diff);
        assert!(f["c"].nofix);
    }

    #[test]
    fn removing_frees_id_ips_and_flows() {
        let mut inv = inv_with(Vec::new());
        let mut cam = dev(
            "cam1",
            &[
                ("08:00:46:a1:01:11", "10.0.0.31", "10.0.0.31"),
                ("08:00:46:a1:01:12", "192.168.10.31", "192.168.10.31"),
            ],
        );
        cam.id2110 = 23;
        cam.mcast = vec![crate::multicast::Flow::full(1, "", 20, 30, false)];
        inv.devices.push(cam);
        let mut other = dev("cam2", &[("", "", "10.0.0.31")]);
        other.id2110 = 0;
        inv.devices.push(other);
        assert!(inv.flags(1500, 600_000, &Leases::new())["cam2"].conflict);
        assert_eq!(crate::plan::emitters(&inv, None).len(), 1);
        // Des flux : refusé sans les retirer aussi.
        assert_eq!(
            inv.remove(&["cam1".to_string()], false),
            Err("this device has flows".to_string())
        );
        assert_eq!(inv.devices.len(), 2);
        assert!(inv.remove(&["nope".to_string()], true).is_err());
        assert_eq!(inv.remove(&["cam1".to_string()], true), Ok(1));
        // Son ID, ses IP fixes et ses flux sont libres.
        assert!(crate::plan::emitters(&inv, None).is_empty());
        assert!(!inv.flags(1500, 600_000, &Leases::new())["cam2"].conflict);
        assert!(inv.reservations().iter().all(|r| r.2 != "192.168.10.31"));
        // Revu au scan suivant : un nouvel équipement.
        inv.observe(&[seen("10.0.0.77", "08:00:46:a1:01:11")], 9000);
        let back = inv
            .devices
            .iter()
            .find(|d| d.mac() == "08:00:46:a1:01:11")
            .unwrap();
        assert!(!back.known && back.id2110 == 0 && !back.has_plan());
    }

    #[test]
    fn found_names() {
        let mut d = dev(
            "x",
            &[
                ("18:66:da:31:02:10", "10.0.0.150", ""),
                ("18:66:da:31:02:11", "192.168.10.150", ""),
            ],
        );
        d.name.clear();
        let mut inv = inv_with(vec![d]);
        let g: Ipv4Addr = "10.0.0.150".parse().unwrap();
        let a: Ipv4Addr = "192.168.10.150".parse().unwrap();
        inv.apply_names(&vec![
            (g, Src::Dns, None),
            (a, Src::Dns, Some("media-150".into())),
            (g, Src::Netbios, Some("REAL-PC01".into())),
        ]);
        assert_eq!(inv.devices[0].label(), "media-150");
        // Le DNS ne répond plus rien : son nom part ; sans réponse du tout, rien ne change.
        inv.apply_names(&vec![(g, Src::Dns, None), (a, Src::Dns, None)]);
        assert_eq!(inv.devices[0].label(), "REAL-PC01");
        inv.apply_names(&vec![]);
        assert_eq!(inv.devices[0].label(), "REAL-PC01");
        // Le LLDP (MAC du châssis à points) passe avant ; le nom saisi avant tout.
        let n = Neighbor {
            local: "Eth1/7".into(),
            name: "real-pc01.regie.lan".into(),
            chassis: "1866.da31.0210".into(),
            ..Neighbor::default()
        };
        assert!(inv.lldp_names(std::slice::from_ref(&n)));
        assert!(!inv.lldp_names(&[n]));
        assert_eq!(inv.devices[0].label(), "real-pc01");
        // Par l'adresse de gestion annoncée.
        let mut inv2 = inv.clone();
        inv2.devices[0].found.clear();
        let m = Neighbor {
            local: "Eth1/8".into(),
            name: "SW-X".into(),
            mgmt: Some(g),
            ..Neighbor::default()
        };
        assert!(inv2.lldp_names(&[m]));
        assert_eq!(inv2.devices[0].label(), "SW-X");
        inv.devices[0].name = "Poste réalisateur".into();
        assert_eq!(inv.devices[0].label(), "Poste réalisateur");
        assert_eq!(slug(inv.devices[0].label()), "poste-realisateur");
    }

    fn ip(s: &str) -> u32 {
        ip_num(s).unwrap()
    }

    #[test]
    fn free_gaps_in_ranges() {
        let r = Range::of(ip("10.0.0.77").into(), 24, "eno1");
        assert_eq!(r.hosts(), (ip("10.0.0.1"), ip("10.0.0.254")));
        // Rien de pris : toute la plage, sans le réseau ni la diffusion.
        assert_eq!(free_gaps(&r, &[]), vec![(ip("10.0.0.1"), ip("10.0.0.254"))]);
        assert_eq!(gaps_len(&free_gaps(&r, &[])), 254);
        // Prises dans le désordre, en double, hors plage, au bord : des intervalles dans l'ordre,
        // une IP seule est un intervalle d'une IP.
        let taken = [
            ip("10.0.0.30"),
            ip("10.0.0.1"),
            ip("10.0.0.11"),
            ip("10.0.0.11"),
            ip("10.0.0.32"),
            ip("10.0.1.5"),
            ip("10.0.0.0"),
            ip("10.0.0.254"),
            ip("10.0.0.255"),
        ];
        let g = free_gaps(&r, &taken);
        assert_eq!(
            g,
            vec![
                (ip("10.0.0.2"), ip("10.0.0.10")),
                (ip("10.0.0.12"), ip("10.0.0.29")),
                (ip("10.0.0.31"), ip("10.0.0.31")),
                (ip("10.0.0.33"), ip("10.0.0.253")),
            ]
        );
        assert_eq!(gaps_len(&g), 254 - 5);
        // Tout pris : rien.
        let all: Vec<u32> = (ip("10.0.0.1")..=ip("10.0.0.254")).collect();
        assert!(free_gaps(&r, &all).is_empty());
        // /30 : deux adresses ; /31 et /32 : toutes.
        let r30 = Range::of(ip("10.9.0.6").into(), 30, "x");
        assert_eq!(
            free_gaps(&r30, &[ip("10.9.0.5")]),
            vec![(ip("10.9.0.6"), ip("10.9.0.6"))]
        );
        let r31 = Range::of(ip("10.9.0.6").into(), 31, "x");
        assert_eq!(free_gaps(&r31, &[]), vec![(ip("10.9.0.6"), ip("10.9.0.7"))]);
        // Une /16 (et même une /8) se calcule d'après les IP prises, pas d'après sa taille.
        let r16 = Range::of(ip("172.16.4.1").into(), 16, "x");
        let taken: Vec<u32> = (0..5000u32).map(|k| ip("172.16.0.0") + k * 13).collect();
        let t = std::time::Instant::now();
        let g = free_gaps(&r16, &taken);
        assert_eq!(gaps_len(&g), 65534 - 5000 + 1);
        assert_eq!(g[0], (ip("172.16.0.1"), ip("172.16.0.12")));
        let r8 = Range::of(ip("10.1.2.3").into(), 8, "x");
        assert_eq!(gaps_len(&free_gaps(&r8, &taken)), (1 << 24) - 2);
        assert!(t.elapsed() < std::time::Duration::from_millis(200));
    }

    #[test]
    fn free_ips_of_the_inventory() {
        // Vue (même hors ligne : la machine peut être éteinte), déclarée, du serveur : prises.
        let mut off = addr("aa:00:00:00:00:02", "10.0.0.21", "");
        off.seen = 1;
        let mut inv = inv_with(vec![
            dev("cam1", &[("aa:00:00:00:00:01", "10.0.0.20", "10.0.0.22")]),
            Device {
                addrs: vec![off],
                ..dev("cam2", &[])
            },
            dev("cam3", &[("", "", "10.0.1.40")]),
        ]);
        let own = ["10.0.0.10".parse().unwrap()];
        let f = inv.free(&own);
        assert_eq!(f.len(), 4);
        assert_eq!(
            f["10.0.0.0/24"],
            vec![
                (ip("10.0.0.1"), ip("10.0.0.9")),
                (ip("10.0.0.11"), ip("10.0.0.19")),
                (ip("10.0.0.23"), ip("10.0.0.254")),
            ]
        );
        assert_eq!(gaps_len(&f["10.0.0.0/24"]), 250);
        assert_eq!(gaps_len(&f["10.0.1.0/24"]), 253);
        assert_eq!(gaps_len(&f["192.168.10.0/24"]), 254);
        // Ce que le scan ne voit plus reste pris ; un équipement retiré libère ses IP.
        inv.observe(&[], 5000);
        assert_eq!(gaps_len(&inv.free(&own)["10.0.0.0/24"]), 250);
        inv.remove(&["cam2".into()], false).unwrap();
        assert_eq!(gaps_len(&inv.free(&own)["10.0.0.0/24"]), 251);
    }

    #[test]
    fn where_to_look_for_ports() {
        let mut inv = Inventory {
            ranges: ranges(),
            ..Inventory::default()
        };
        let mut cam = Device {
            id: "cam".into(),
            addrs: vec![
                addr("aa:00:00:00:00:01", "192.168.10.21", ""),
                addr("aa:00:00:00:00:02", "10.0.0.21", ""),
            ],
            ..Device::default()
        };
        let mut old = cam.clone();
        old.id = "old".into();
        old.addrs[0].seen = 0;
        old.addrs[1].seen = 0;
        cam.ports = vec![];
        inv.devices = vec![cam, old];
        let mgmt = Some(Ipv4Addr::new(10, 0, 0, 10));
        let t = inv.port_targets(mgmt, 2000, 5000);
        assert_eq!(t, vec![("cam".to_string(), Ipv4Addr::new(10, 0, 0, 21))]);
        // Sans plage de gestion : la première IP vue.
        let t = inv.port_targets(None, 2000, 5000);
        assert_eq!(t[0].1, Ipv4Addr::new(10, 0, 0, 21));
        let t = inv.port_targets(Some(Ipv4Addr::new(192, 168, 10, 10)), 2000, 5000);
        assert_eq!(t[0].1, Ipv4Addr::new(192, 168, 10, 21));
        // Vu il y a trop longtemps : rien.
        assert!(inv.port_targets(mgmt, 10_000, 5000).is_empty());
        let p = crate::ports::OpenPort {
            ip: "10.0.0.21".into(),
            port: 80,
            service: "HTTP".into(),
            web: Some("http".into()),
        };
        inv.set_ports(vec![("cam".into(), vec![p.clone()])]);
        assert_eq!(inv.devices[0].ports, [p]);
        let back: Inventory = serde_json::from_str(&serde_json::to_string(&inv).unwrap()).unwrap();
        assert_eq!(back.devices[0].ports, inv.devices[0].ports);
    }

    #[test]
    fn anc_is_always_on() {
        use crate::multicast::{Extra, Flow};
        let mut d = Device {
            mcast: vec![
                Flow::full(1, "", 20, 30, false),
                Flow::full(2, "", 20, 30, false),
                Flow {
                    n: 3,
                    audio: [Some(30), Some(30)],
                    ..Flow::default()
                },
            ],
            // Le F 2 des données est à une 2110-41 : le flux 2 reste sans ANC.
            extras: vec![Extra { part: 41, n: 2 }],
            ..Device::default()
        };
        assert!(d.anc_always());
        let anc: Vec<bool> = d.mcast.iter().map(|f| f.anc).collect();
        assert_eq!(anc, [true, false, false]);
        assert!(!d.anc_always());
    }
}
