//! Les équipements : ceux que le scan a vus (gardés quand ils disparaissent) et ceux déclarés à la
//! main ; leurs adresses vues et leurs IP fixes voulues (le plan), sur les trois réseaux du serveur.
//! Les écarts (IP vue ≠ IP voulue) et les conflits (une IP, deux équipements) se calculent ici.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    net::Ipv4Addr,
    path::Path,
};

use crate::{
    names::{self, Src},
    nxos::Neighbor,
    oui,
};

/// Un réseau du serveur : Gestion, Média A (rouge), Média B (bleu).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Net {
    #[serde(rename = "g")]
    G,
    #[serde(rename = "a")]
    A,
    #[serde(rename = "b")]
    B,
}

impl Net {
    pub const ALL: [Net; 3] = [Net::G, Net::A, Net::B];

    pub fn key(self) -> &'static str {
        match self {
            Net::G => "g",
            Net::A => "a",
            Net::B => "b",
        }
    }

    pub fn from_key(k: &str) -> Option<Net> {
        Net::ALL.into_iter().find(|n| n.key() == k)
    }
}

/// Une interface d'un équipement sur un réseau.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Iface {
    pub mac: String,
    /// La dernière adresse vue ("" : jamais vue).
    pub ip: String,
    /// L'IP fixe voulue ("" : aucune).
    pub want: String,
    /// Vue pour la dernière fois (ms depuis 1970 ; 0 : jamais).
    pub seen: u64,
    /// Le dernier port de switch où sa MAC a été apprise : `<switch>:<port>`.
    pub at: String,
    /// Le badge choisi à la main (sinon calculé).
    #[serde(skip_serializing_if = "Mode::is_auto")]
    pub mode: Mode,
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

impl Iface {
    pub fn is_empty(&self) -> bool {
        self.mac.is_empty() && self.ip.is_empty() && self.want.is_empty()
    }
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
    /// cam, srv, sw, aud, mix, mon, clk, pc, nas, ap, prt, q (inconnu).
    pub kind: String,
    pub st2110: bool,
    /// L'ID ST 2110 (1 à 254 ; 0 : aucun).
    pub id2110: u32,
    pub assign: Assign,
    /// Déclaré à la main.
    pub manual: bool,
    /// Enregistré par quelqu'un (sinon : « Nouveau »).
    pub known: bool,
    pub ifs: BTreeMap<Net, Iface>,
    /// Ses flux ST 2110 (des suites par partie : 20, 22, 30…) : le plan multicast.
    pub flows: Vec<crate::multicast::Run>,
    /// Vu pour la première fois (ms).
    pub first: u64,
    /// Les noms trouvés sur le réseau, par source (le nom saisi à la main passe avant).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub found: BTreeMap<Src, String>,
}

impl Device {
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

    /// L'IP de gestion : vue, sinon voulue.
    pub fn mgmt_ip(&self) -> &str {
        self.ifs
            .get(&Net::G)
            .map(|i| {
                if i.ip.is_empty() {
                    i.want.as_str()
                } else {
                    i.ip.as_str()
                }
            })
            .unwrap_or("")
    }

    pub fn iface(&self, n: Net) -> Option<&Iface> {
        self.ifs.get(&n).filter(|i| !i.is_empty())
    }

    /// La dernière fois qu'il a été vu, sur un réseau ou un autre.
    pub fn seen(&self) -> u64 {
        self.ifs.values().map(|i| i.seen).max().unwrap_or(0)
    }

    /// La MAC montrée : celle de la gestion, sinon la première.
    pub fn mac(&self) -> &str {
        Net::ALL
            .iter()
            .filter_map(|n| self.ifs.get(n))
            .map(|i| i.mac.as_str())
            .find(|m| !m.is_empty())
            .unwrap_or("")
    }

    /// Les réseaux qui comptent pour lui : la gestion ; A et B s'il est ST 2110.
    pub fn nets(&self) -> Vec<Net> {
        if self.st2110 {
            Net::ALL.to_vec()
        } else {
            vec![Net::G]
        }
    }
}

/// Ce que le scan a vu : une adresse, sa MAC, sur un réseau.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub net: Net,
    pub ip: Ipv4Addr,
    pub mac: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Inventory {
    pub devices: Vec<Device>,
    /// La fin du dernier scan (ms).
    pub scanned: u64,
}

const FILE: &str = "devices.json";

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

impl Inventory {
    pub fn load(dir: &Path) -> Inventory {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::store::write_json(&dir.join(FILE), self, false)
    }

    pub fn get(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Ce que le scan a vu, à l'instant `now` : chaque adresse rattachée à son équipement (par sa
    /// MAC ; par l'IP voulue d'un équipement déclaré jamais vu ; par une MAC voisine d'un même
    /// équipement), sinon un nouvel équipement.
    pub fn observe(&mut self, seen: &[Seen], now: u64) {
        for s in seen {
            let ip = s.ip.to_string();
            let by_mac = self
                .devices
                .iter()
                .position(|d| d.ifs.get(&s.net).is_some_and(|i| i.mac == s.mac));
            let by_want = || {
                self.devices.iter().position(|d| {
                    d.ifs
                        .get(&s.net)
                        .is_some_and(|i| i.mac.is_empty() && i.want == ip)
                })
            };
            // La MAC la plus proche d'une autre carte (même constructeur, à 8 près).
            let by_sibling = || {
                self.devices
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| d.ifs.get(&s.net).is_none_or(|i| i.mac.is_empty()))
                    .filter_map(|(k, d)| {
                        d.ifs
                            .iter()
                            .filter(|(n, _)| **n != s.net)
                            .filter_map(|(_, i)| distance(&i.mac, &s.mac))
                            .filter(|x| *x <= 8)
                            .min()
                            .map(|x| (x, k))
                    })
                    .min()
                    .map(|(_, k)| k)
            };
            let at = by_mac.or_else(by_want).or_else(by_sibling);
            let d = match at {
                Some(i) => &mut self.devices[i],
                None => {
                    self.devices.push(Device {
                        id: new_id(),
                        kind: "q".into(),
                        first: now,
                        ..Device::default()
                    });
                    self.devices.last_mut().unwrap()
                }
            };
            let i = d.ifs.entry(s.net).or_default();
            i.mac = s.mac.clone();
            i.ip = ip;
            i.seen = now;
            if s.net != Net::G && !d.known {
                // Vu sur un réseau média : un équipement ST 2110.
                d.st2110 = true;
            }
        }
        self.scanned = now;
    }

    /// Les écarts et les conflits de chaque équipement ; `leases` : les baux DHCP vus par le
    /// snooping des switchs.
    pub fn flags(&self, now: u64, window: u64, leases: &Leases) -> BTreeMap<String, Flags> {
        let online = |i: &Iface| i.seen > 0 && now.saturating_sub(i.seen) <= window;
        let mut out: BTreeMap<String, Flags> = BTreeMap::new();
        for d in &self.devices {
            let mut f = Flags {
                online: d.ifs.values().any(online),
                ..Flags::default()
            };
            for n in d.nets() {
                let i = d.ifs.get(&n).cloned().unwrap_or_default();
                let lease = leases
                    .get(&i.ip)
                    .filter(|l| !i.ip.is_empty() && (l.mac == i.mac || i.mac.is_empty()));
                let st = cell(&i, n == Net::G || !f.online, lease.is_some());
                if st == Cell::Dhcp && i.mode.is_auto() {
                    if let Some(l) = lease {
                        f.by.insert(n, l.by.clone());
                    }
                }
                if matches!(st, Cell::Unset | Cell::Dhcp | Cell::Diff | Cell::Absent) {
                    f.nofix = true;
                }
                if st == Cell::Dhcp {
                    f.dhcp = true;
                }
                f.cells.insert(n, st);
            }
            out.insert(d.id.clone(), f);
        }
        // Les conflits : une IP voulue par deux équipements ; une IP vue chez l'un, voulue par un
        // autre ; une IP vue chez deux équipements à la fois.
        for n in Net::ALL {
            for (x, d) in self.devices.iter().enumerate() {
                let Some(i) = d.ifs.get(&n) else { continue };
                for (y, e) in self.devices.iter().enumerate() {
                    if x == y {
                        continue;
                    }
                    let Some(j) = e.ifs.get(&n) else { continue };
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
                        f.cells.insert(n, Cell::Conflict);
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

    /// Les réservations DHCP : (réseau, nom, MAC, IP) des équipements en « Réservation DHCP ».
    pub fn reservations(&self) -> Vec<(Net, String, String, String)> {
        let mut v = Vec::new();
        for d in &self.devices {
            if d.assign != Assign::Dhcp {
                continue;
            }
            for n in d.nets() {
                if let Some(i) = d.ifs.get(&n) {
                    if !i.mac.is_empty() && i.want.parse::<Ipv4Addr>().is_ok() {
                        let base = match slug(d.label()) {
                            s if s.is_empty() => format!("eq-{}", i.mac.replace(':', "")),
                            s => s,
                        };
                        v.push((
                            n,
                            format!("{base}-{}", n.key()),
                            i.mac.clone(),
                            i.want.clone(),
                        ));
                    }
                }
            }
        }
        v
    }

    /// Les noms trouvés au scan (DNS, mDNS, NetBIOS), rangés sur les équipements qui ont ces
    /// adresses (la gestion d'abord, puis Média A, Média B) : un nom trouvé est gardé ; des
    /// réponses toutes sans nom retirent l'ancien ; sans réponse, rien ne change.
    pub fn apply_names(&mut self, found: &names::Found) {
        let by: HashMap<(String, Src), &Option<String>> = found
            .iter()
            .map(|(ip, src, n)| ((ip.to_string(), *src), n))
            .collect();
        for d in &mut self.devices {
            for src in Src::LOOKUPS {
                let answers: Vec<&Option<String>> = Net::ALL
                    .iter()
                    .filter_map(|n| d.ifs.get(n))
                    .filter_map(|i| by.get(&(i.ip.clone(), src)).copied())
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
                    .ifs
                    .values()
                    .any(|i| !i.mac.is_empty() && macs.iter().flatten().any(|m| *m == i.mac));
                let by_ip = n.mgmt.is_some_and(|ip| {
                    let ip = ip.to_string();
                    d.ifs.values().any(|i| i.ip == ip)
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
            if !flows && !d.flows.is_empty() {
                return Err("this device has flows".into());
            }
        }
        let n = self.devices.len();
        self.devices.retain(|d| !ids.contains(&d.id));
        Ok(n - self.devices.len())
    }

    /// Le constructeur d'un équipement (d'après ses MAC).
    pub fn vendor(d: &Device) -> String {
        d.ifs
            .values()
            .find_map(|i| oui::vendor(&i.mac))
            .unwrap_or_default()
            .to_string()
    }
}

/// L'état d'une adresse dans le tableau.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Cell {
    /// Rien sur ce réseau (gestion).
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
    /// Un équipement ST 2110 sans rien sur ce réseau média.
    Absent,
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
    pub cells: BTreeMap<Net, Cell>,
    /// Le switch dont le snooping DHCP a vu le bail, par réseau.
    pub by: BTreeMap<Net, String>,
}

/// Un bail DHCP vu par le snooping d'un switch : la MAC qui l'a, le switch qui l'a vu.
#[derive(Clone, Debug, PartialEq)]
pub struct Lease {
    pub mac: String,
    pub by: String,
}

/// Les baux par adresse.
pub type Leases = HashMap<String, Lease>;

/// L'état d'une adresse. Les conflits et l'écart (IP vue ≠ IP fixe déclarée) passent avant le
/// badge ; le badge choisi à la main passe avant celui calculé ; calculé : Fixe si l'IP vue est
/// l'IP fixe, DHCP si le snooping l'a vue, sinon Non fixée. `quiet` : rien sur ce réseau n'est
/// une absence à signaler (la gestion, ou hors ligne).
pub fn cell(i: &Iface, quiet: bool, leased: bool) -> Cell {
    if i.ip.is_empty() && i.want.is_empty() {
        return if quiet { Cell::None } else { Cell::Absent };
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
pub fn dnsmasq(r: &[(Net, String, String, String)]) -> String {
    let mut s = String::from("# Strata Network : réservations DHCP (dnsmasq)\n");
    for (_, name, mac, ip) in r {
        s.push_str(&format!("dhcp-host={mac},{ip},{name}\n"));
    }
    s
}

/// Les réservations pour ISC dhcpd (`host … { … }`).
pub fn isc(r: &[(Net, String, String, String)]) -> String {
    let mut s = String::from("# Strata Network : réservations DHCP (ISC dhcpd)\n");
    for (_, name, mac, ip) in r {
        s.push_str(&format!(
            "host {name} {{\n  hardware ethernet {mac};\n  fixed-address {ip};\n}}\n"
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(net: Net, ip: &str, mac: &str) -> Seen {
        Seen {
            net,
            ip: ip.parse().unwrap(),
            mac: mac.into(),
        }
    }

    fn dev(name: &str, g: (&str, &str, &str), a: (&str, &str, &str)) -> Device {
        let iface = |(mac, ip, want): (&str, &str, &str)| Iface {
            mac: mac.into(),
            ip: ip.into(),
            want: want.into(),
            seen: if ip.is_empty() { 0 } else { 1000 },
            ..Iface::default()
        };
        let mut ifs = BTreeMap::new();
        ifs.insert(Net::G, iface(g));
        ifs.insert(Net::A, iface(a));
        Device {
            id: name.into(),
            name: name.into(),
            kind: "cam".into(),
            st2110: true,
            known: true,
            ifs,
            ..Device::default()
        }
    }

    #[test]
    fn observing() {
        let mut inv = Inventory::default();
        // Déclaré à la main, jamais vu : rattaché par son IP voulue.
        inv.devices.push(Device {
            id: "cam4".into(),
            name: "CAM 4".into(),
            manual: true,
            known: true,
            ifs: [(
                Net::G,
                Iface {
                    want: "10.0.0.34".into(),
                    ..Iface::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Device::default()
        });
        inv.observe(
            &[
                seen(Net::G, "10.0.0.34", "08:00:46:a1:01:14"),
                seen(Net::G, "10.0.0.118", "08:00:46:a1:01:19"),
                // Une MAC voisine sur Média A : la même machine.
                seen(Net::A, "192.168.10.118", "08:00:46:a1:01:1a"),
                seen(Net::G, "10.0.0.121", "7c:2e:0d:11:4e:02"),
            ],
            5000,
        );
        assert_eq!(inv.devices.len(), 3);
        let cam4 = inv.get("cam4").unwrap();
        assert_eq!(cam4.ifs[&Net::G].mac, "08:00:46:a1:01:14");
        assert_eq!(cam4.seen(), 5000);
        let new = &inv.devices[1];
        assert!(!new.known && new.st2110);
        assert_eq!(new.ifs[&Net::A].ip, "192.168.10.118");
        assert_eq!(Inventory::vendor(new), "Sony");
        assert!(!inv.devices[2].st2110);
        // Revu plus tard à une autre adresse : le même équipement.
        inv.observe(&[seen(Net::G, "10.0.0.122", "7c:2e:0d:11:4e:02")], 9000);
        assert_eq!(inv.devices.len(), 3);
        assert_eq!(inv.devices[2].ifs[&Net::G].ip, "10.0.0.122");
        assert!(siblings("08:00:46:a1:01:19", "08:00:46:a1:01:1a"));
        assert!(!siblings("08:00:46:a1:01:19", "08:00:46:a1:02:19"));
        assert!(!siblings("08:00:46:a1:01:19", "08:00:47:a1:01:19"));
    }

    #[test]
    fn conflicts_and_gaps() {
        let mut inv = Inventory::default();
        inv.devices.push(dev(
            "cam1",
            ("08:00:46:a1:01:11", "10.0.0.31", "10.0.0.31"),
            ("08:00:46:a1:01:12", "192.168.10.31", "192.168.10.31"),
        ));
        // L'encodeur est vu sur l'IP de CAM 1 en Média A : conflit (même IP, deux MAC).
        inv.devices.push(dev(
            "enc",
            ("00:1c:ea:20:10:09", "10.0.0.80", "10.0.0.80"),
            ("00:1c:ea:20:10:0a", "192.168.10.31", "192.168.10.80"),
        ));
        // Vu ailleurs que son IP voulue : un écart.
        inv.devices.push(dev(
            "mv",
            ("00:0b:72:30:bb:02", "10.0.0.61", "10.0.0.60"),
            ("", "", "192.168.10.60"),
        ));
        // Sans IP voulue : non fixée ; rien sur B : absent.
        inv.devices.push(dev(
            "new",
            ("08:00:46:a1:01:19", "10.0.0.118", ""),
            ("", "", ""),
        ));
        // Deux IP voulues identiques.
        inv.devices
            .push(dev("x", ("", "", "10.0.0.200"), ("", "", "")));
        inv.devices
            .push(dev("y", ("", "", "10.0.0.200"), ("", "", "")));
        let f = inv.flags(1500, 600_000, &Leases::new());
        assert!(f["enc"].conflict && f["enc"].cells[&Net::A] == Cell::Conflict);
        assert_eq!(f["enc"].with, vec!["cam1"]);
        assert!(!f["cam1"].conflict);
        assert_eq!(f["cam1"].cells[&Net::A], Cell::Fixed);
        assert_eq!(f["cam1"].cells[&Net::B], Cell::Absent);
        assert!(f["cam1"].nofix);
        assert_eq!(f["mv"].cells[&Net::G], Cell::Diff);
        assert_eq!(f["new"].cells[&Net::G], Cell::Unset);
        assert!(f["new"].nofix && !f["new"].dhcp);
        assert_eq!(f["new"].cells[&Net::A], Cell::Absent);
        assert!(f["x"].conflict && f["y"].conflict);
        assert!(f["cam1"].online);
        // Plus vu depuis longtemps : hors ligne, plus de conflit de vue.
        let f = inv.flags(10_000_000, 600_000, &Leases::new());
        assert!(!f["cam1"].online);
        assert!(!f["enc"].conflict);
    }

    #[test]
    fn dhcp_export() {
        let mut inv = Inventory::default();
        inv.devices.push(dev(
            "CAM 1 Plateau",
            ("08:00:46:a1:01:11", "10.0.0.31", "10.0.0.31"),
            ("08:00:46:a1:01:12", "", "192.168.10.31"),
        ));
        let mut m = dev(
            "Mélangeur",
            ("00:0f:9b:44:10:02", "", "10.0.0.40"),
            ("", "", ""),
        );
        m.assign = Assign::Manual;
        inv.devices.push(m);
        let r = inv.reservations();
        assert_eq!(r.len(), 2);
        assert_eq!(
            dnsmasq(&r).lines().nth(1),
            Some("dhcp-host=08:00:46:a1:01:11,10.0.0.31,cam-1-plateau-g")
        );
        assert!(isc(&r).contains("host cam-1-plateau-a {\n  hardware ethernet 08:00:46:a1:01:12;\n  fixed-address 192.168.10.31;\n}"));
        assert_eq!(slug("Mélangeur 2 · régie"), "melangeur-2-regie");
    }

    #[test]
    fn badge_priority() {
        let i = |ip: &str, want: &str, mode: Mode| Iface {
            mac: "7c:2e:0d:11:4e:02".into(),
            ip: ip.into(),
            want: want.into(),
            seen: 1000,
            mode,
            ..Iface::default()
        };
        // Auto : Fixe si l'IP vue est l'IP fixe, Écart sinon, DHCP seulement par le snooping,
        // sinon Non fixée.
        assert_eq!(
            cell(&i("10.0.0.5", "10.0.0.5", Mode::Auto), true, false),
            Cell::Fixed
        );
        assert_eq!(
            cell(&i("10.0.0.5", "10.0.0.5", Mode::Auto), true, true),
            Cell::Fixed
        );
        assert_eq!(
            cell(&i("10.0.0.6", "10.0.0.5", Mode::Auto), true, false),
            Cell::Diff
        );
        assert_eq!(cell(&i("10.0.0.6", "", Mode::Auto), true, true), Cell::Dhcp);
        assert_eq!(
            cell(&i("10.0.0.6", "", Mode::Auto), true, false),
            Cell::Unset
        );
        // Choisi à la main : tel quel, sauf l'écart, qui reste signalé.
        assert_eq!(
            cell(&i("10.0.0.6", "", Mode::Fixed), true, true),
            Cell::Fixed
        );
        assert_eq!(
            cell(&i("10.0.0.6", "", Mode::Dhcp), true, false),
            Cell::Dhcp
        );
        assert_eq!(
            cell(&i("10.0.0.5", "10.0.0.5", Mode::Dhcp), true, false),
            Cell::Dhcp
        );
        assert_eq!(
            cell(&i("10.0.0.6", "10.0.0.5", Mode::Fixed), true, false),
            Cell::Diff
        );
        assert_eq!(cell(&i("", "", Mode::Fixed), false, false), Cell::Absent);

        // Dans le tableau : le snooping (même MAC) donne DHCP et son switch ; un conflit passe
        // avant un badge choisi à la main.
        let mut inv = Inventory::default();
        let mut a = dev("a", ("7c:2e:0d:11:4e:02", "10.0.0.121", ""), ("", "", ""));
        a.st2110 = false;
        let mut b = dev("b", ("00:02:c5:aa:12:aa", "10.0.0.124", ""), ("", "", ""));
        b.st2110 = false;
        b.ifs.get_mut(&Net::G).unwrap().mode = Mode::Fixed;
        let mut c = dev(
            "c",
            ("00:02:c5:aa:12:ab", "10.0.0.130", "10.0.0.124"),
            ("", "", ""),
        );
        c.st2110 = false;
        c.ifs.get_mut(&Net::G).unwrap().mode = Mode::Dhcp;
        inv.devices.extend([a, b, c]);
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
        assert_eq!(f["a"].cells[&Net::G], Cell::Dhcp);
        assert_eq!(f["a"].by[&Net::G], "Gestion");
        assert!(f["a"].dhcp && f["a"].nofix);
        // Fixe choisi à la main, mais une autre fiche veut cette IP : le conflit reste.
        assert_eq!(f["b"].cells[&Net::G], Cell::Conflict);
        assert_eq!(f["c"].cells[&Net::G], Cell::Diff);
        assert!(f["c"].nofix);
        assert!(!f["a"].by.contains_key(&Net::A));
    }

    #[test]
    fn removing_frees_id_ips_and_flows() {
        let mut inv = Inventory::default();
        let mut cam = dev(
            "cam1",
            ("08:00:46:a1:01:11", "10.0.0.31", "10.0.0.31"),
            ("08:00:46:a1:01:12", "192.168.10.31", "192.168.10.31"),
        );
        cam.id2110 = 23;
        cam.flows = vec![crate::multicast::Run {
            part: 20,
            count: 12,
        }];
        inv.devices.push(cam);
        let mut other = dev("cam2", ("", "", "10.0.0.31"), ("", "", ""));
        other.id2110 = 0;
        inv.devices.push(other);
        assert!(inv.flags(1500, 600_000, &Leases::new())["cam2"].conflict);
        assert_eq!(crate::plan::emitters(&inv).len(), 1);
        // Des flux : refusé sans les retirer aussi.
        assert_eq!(
            inv.remove(&["cam1".to_string()], false),
            Err("this device has flows".to_string())
        );
        assert_eq!(inv.devices.len(), 2);
        assert!(inv.remove(&["nope".to_string()], true).is_err());
        assert_eq!(inv.remove(&["cam1".to_string()], true), Ok(1));
        // Son ID, ses IP fixes et ses flux sont libres.
        assert!(crate::plan::emitters(&inv).is_empty());
        assert!(!inv.flags(1500, 600_000, &Leases::new())["cam2"].conflict);
        assert!(inv.reservations().iter().all(|r| r.3 != "192.168.10.31"));
        // Revu au scan suivant : un nouvel équipement.
        inv.observe(&[seen(Net::G, "10.0.0.77", "08:00:46:a1:01:11")], 9000);
        let back = inv
            .devices
            .iter()
            .find(|d| d.mac() == "08:00:46:a1:01:11")
            .unwrap();
        assert!(!back.known && back.id2110 == 0 && back.flows.is_empty());
    }

    #[test]
    fn found_names() {
        let mut inv = Inventory::default();
        let mut d = dev(
            "x",
            ("18:66:da:31:02:10", "10.0.0.150", ""),
            ("18:66:da:31:02:11", "192.168.10.150", ""),
        );
        d.name.clear();
        inv.devices.push(d);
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
}
