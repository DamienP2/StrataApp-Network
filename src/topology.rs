//! Le schéma du réseau, fait tout seul : les switchs reliés entre eux par LLDP ; chaque équipement
//! relié au port où sa MAC est apprise (le port de bord : sans switch voisin, le moins de MAC).
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{
    inventory::{Flags, Inventory, Net},
    switches::{Role, SwState, SwitchDef},
};

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    /// `sw` pour un switch, sinon le type de l'équipement.
    pub kind: String,
    pub name: String,
    /// L'adresse de gestion.
    pub ip: String,
    /// Les adresses de l'équipement, par réseau.
    pub ips: BTreeMap<Net, String>,
    /// Le réseau d'un switch.
    pub net: Option<Net>,
    pub role: Option<Role>,
    /// ok, warn, bad, off.
    pub tone: String,
    pub offline: bool,
    pub conflict: bool,
    pub device: Option<String>,
    pub switch: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub from: String,
    pub to: String,
    pub net: Net,
    /// La charge (%).
    pub load: f64,
    /// Le nombre de liens réunis et leur débit (entre switchs).
    pub count: u32,
    pub speed: u64,
    pub offline: bool,
    /// Les ports : « Leaf A1 · Eth1/7 ».
    pub ports: Vec<String>,
}

fn ip_of(s: &str) -> Option<std::net::Ipv4Addr> {
    s.parse().ok()
}

/// Le switch d'un voisin LLDP : par son adresse de gestion, sinon son nom.
fn which<'a>(
    n: &crate::nxos::Neighbor,
    defs: &'a [SwitchDef],
    states: &HashMap<String, SwState>,
) -> Option<&'a SwitchDef> {
    defs.iter().find(|d| {
        let by_ip = n.mgmt.is_some() && n.mgmt == ip_of(&d.host);
        let host = states
            .get(&d.id)
            .map(|s| s.version.hostname.as_str())
            .unwrap_or("");
        let name = n.name.split('.').next().unwrap_or("").to_ascii_lowercase();
        by_ip
            || (!name.is_empty()
                && (name == d.name.to_ascii_lowercase() || name == host.to_ascii_lowercase()))
    })
}

/// Où une interface d'un équipement a été trouvée : (équipement, réseau, `<switch>:<port>`).
pub type Attach = (String, Net, String);

pub fn build(
    defs: &[SwitchDef],
    states: &HashMap<String, SwState>,
    inv: &Inventory,
    flags: &BTreeMap<String, Flags>,
) -> (Vec<Node>, Vec<Link>, Vec<Attach>) {
    let mut nodes: Vec<Node> = defs
        .iter()
        .map(|d| {
            let st = states.get(&d.id);
            Node {
                id: format!("sw:{}", d.id),
                kind: "sw".into(),
                name: d.name.clone(),
                ip: d.host.clone(),
                ips: BTreeMap::new(),
                net: Some(d.net),
                role: Some(d.role),
                tone: st.map_or("off", |s| s.tone()).into(),
                offline: st.is_none_or(|s| !s.reachable),
                conflict: false,
                device: None,
                switch: Some(d.id.clone()),
            }
        })
        .collect();
    // Les ports vers un autre switch (liens montants) : ni bord ni équipement.
    let mut uplinks: HashSet<(String, String)> = HashSet::new();
    type Ports = HashMap<String, Vec<String>>;
    let mut pairs: BTreeMap<(String, String), (Net, Ports)> = BTreeMap::new();
    let mut lldp_dev: Vec<(String, String, String, Net)> = Vec::new();
    for d in defs {
        let Some(st) = states.get(&d.id) else {
            continue;
        };
        for n in &st.lldp {
            if let Some(t) = which(n, defs, states).filter(|t| t.id != d.id) {
                uplinks.insert((d.id.clone(), n.local.clone()));
                let key = if d.id < t.id {
                    (d.id.clone(), t.id.clone())
                } else {
                    (t.id.clone(), d.id.clone())
                };
                let net = if d.net == t.net {
                    d.net
                } else if d.net == Net::G || t.net == Net::G {
                    Net::G
                } else {
                    d.net
                };
                let e = pairs.entry(key).or_insert((net, HashMap::new()));
                e.1.entry(d.id.clone()).or_default().push(n.local.clone());
            } else {
                // Un équipement qui parle LLDP : par son adresse de gestion ou sa MAC.
                let chassis = crate::nxos::mac(&n.chassis).unwrap_or_default();
                let mgmt = n.mgmt.map(|m| m.to_string()).unwrap_or_default();
                if let Some(dev) = inv.devices.iter().find(|x| {
                    x.ifs.iter().any(|(_, i)| {
                        (!chassis.is_empty() && i.mac == chassis)
                            || (!mgmt.is_empty() && (i.ip == mgmt || i.want == mgmt))
                    })
                }) {
                    uplinks.insert((d.id.clone(), n.local.clone()));
                    let net = dev
                        .ifs
                        .iter()
                        .find(|(_, i)| !chassis.is_empty() && i.mac == chassis)
                        .map(|(n, _)| *n)
                        .unwrap_or(d.net);
                    lldp_dev.push((
                        dev.id.clone(),
                        d.id.clone(),
                        n.local.clone(),
                        if d.net == Net::G { Net::G } else { net },
                    ));
                }
            }
        }
    }
    let port = |sw: &str, p: &str| {
        states
            .get(sw)
            .and_then(|s| s.ports.iter().find(|x| x.name == p))
    };
    let name_of = |sw: &str| {
        defs.iter()
            .find(|d| d.id == sw)
            .map(|d| d.name.clone())
            .unwrap_or_default()
    };
    let mut links = Vec::new();
    for ((a, b), (net, sides)) in &pairs {
        // Chaque lien est vu des deux côtés : le côté qui en voit le plus.
        let (side, ports) = sides
            .iter()
            .max_by_key(|(_, p)| p.len())
            .map(|(s, p)| (s.clone(), p.clone()))
            .unwrap_or_default();
        let (mut used, mut cap) = (0u64, 0u64);
        let mut down = 0;
        for p in &ports {
            if let Some(x) = port(&side, p) {
                used += x.in_bps.max(x.out_bps);
                cap += x.speed;
                if !x.up {
                    down += 1;
                }
            }
        }
        links.push(Link {
            from: format!("sw:{a}"),
            to: format!("sw:{b}"),
            net: *net,
            load: if cap > 0 {
                used as f64 / cap as f64 * 100.0
            } else {
                0.0
            },
            count: ports.len() as u32,
            speed: if ports.is_empty() {
                0
            } else {
                cap / ports.len() as u64
            },
            offline: down == ports.len() && !ports.is_empty(),
            ports: ports
                .iter()
                .map(|p| format!("{} · {p}", name_of(&side)))
                .collect(),
        });
    }
    // MAC → (switch, port) des ports de bord ; le nombre de MAC de chaque port.
    let mut per_port: HashMap<(String, String), usize> = HashMap::new();
    let mut where_: HashMap<&str, Vec<(String, String)>> = HashMap::new();
    for d in defs {
        let Some(st) = states.get(&d.id) else {
            continue;
        };
        for m in &st.macs {
            if uplinks.contains(&(d.id.clone(), m.port.clone())) || !m.port.starts_with("Eth") {
                continue;
            }
            *per_port.entry((d.id.clone(), m.port.clone())).or_default() += 1;
            where_
                .entry(m.mac.as_str())
                .or_default()
                .push((d.id.clone(), m.port.clone()));
        }
    }
    let switch_ips: HashSet<&str> = defs.iter().map(|d| d.host.as_str()).collect();
    let mut seen_links: HashSet<(String, String, Net)> = HashSet::new();
    let mut attach = Vec::new();
    for dev in &inv.devices {
        // Un switch surveillé est déjà là, sous sa fiche.
        if dev.ifs.get(&Net::G).is_some_and(|i| {
            switch_ips.contains(i.ip.as_str()) || switch_ips.contains(i.want.as_str())
        }) {
            continue;
        }
        let f = flags.get(&dev.id).cloned().unwrap_or_default();
        let mut mine = Vec::new();
        for (net, i) in &dev.ifs {
            if i.mac.is_empty() {
                continue;
            }
            let best = where_.get(i.mac.as_str()).and_then(|c| {
                c.iter().min_by_key(|(sw, p)| {
                    let same = defs
                        .iter()
                        .find(|d| d.id == *sw)
                        .is_some_and(|d| d.net == *net);
                    (
                        per_port.get(&(sw.clone(), p.clone())).copied().unwrap_or(0),
                        !same,
                    )
                })
            });
            match best {
                Some((sw, p)) => {
                    let at = format!("{sw}:{p}");
                    if i.at != at {
                        attach.push((dev.id.clone(), *net, at));
                    }
                    mine.push((sw.clone(), p.clone(), *net));
                }
                // Plus vue : là où elle était la dernière fois.
                None => {
                    if let Some((sw, p)) =
                        i.at.split_once(':')
                            .filter(|(sw, _)| defs.iter().any(|d| d.id == *sw))
                    {
                        mine.push((sw.to_string(), p.to_string(), *net));
                    }
                }
            }
        }
        for (d, sw, p, net) in &lldp_dev {
            if *d == dev.id {
                mine.push((sw.clone(), p.clone(), *net));
            }
        }
        if mine.is_empty() {
            continue;
        }
        let id = format!("dev:{}", dev.id);
        for (sw, p, net) in mine {
            if !seen_links.insert((id.clone(), sw.clone(), net)) {
                continue;
            }
            let x = port(&sw, &p);
            links.push(Link {
                from: id.clone(),
                to: format!("sw:{sw}"),
                net,
                load: x.map_or(0.0, |x| x.load()),
                count: 1,
                speed: x.map_or(0, |x| x.speed),
                offline: !f.online || x.is_none_or(|x| !x.up),
                ports: vec![format!("{} · {p}", name_of(&sw))],
            });
        }
        let ips = dev.ifs.iter().filter_map(|(n, i)| {
            let ip = if i.ip.is_empty() { &i.want } else { &i.ip };
            (!ip.is_empty()).then(|| (*n, ip.clone()))
        });
        let ips: BTreeMap<Net, String> = ips.collect();
        nodes.push(Node {
            id,
            kind: if dev.kind.is_empty() {
                "q".into()
            } else {
                dev.kind.clone()
            },
            name: if dev.name.is_empty() {
                dev.mac().to_string()
            } else {
                dev.name.clone()
            },
            ip: ips.get(&Net::G).cloned().unwrap_or_default(),
            ips,
            net: None,
            role: None,
            tone: if f.conflict {
                "bad"
            } else if f.online {
                "ok"
            } else {
                "off"
            }
            .into(),
            offline: !f.online,
            conflict: f.conflict,
            device: Some(dev.id.clone()),
            switch: None,
        });
    }
    (nodes, links, attach)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{demo::World, switches::assemble};

    #[test]
    fn from_the_simulated_network() {
        let w = World::new();
        let defs = w.defs();
        let mut states = HashMap::new();
        for d in &defs {
            let mut out = HashMap::new();
            for c in crate::nxos::COMMANDS {
                out.insert(
                    c,
                    crate::switches::json_of(&w.run(&d.id, &format!("{c} | json")).unwrap())
                        .unwrap_or_default(),
                );
            }
            states.insert(d.id.clone(), assemble(&out, &SwState::default(), 1000));
        }
        let mut inv = w.inventory();
        inv.observe(&w.scan(), crate::switches::now_ms());
        let flags = inv.flags(crate::switches::now_ms(), 600_000);
        let (nodes, links, attach) = build(&defs, &states, &inv, &flags);
        assert!(attach
            .iter()
            .any(|(_, n, at)| *n == Net::A && at == "leaf-a1:Eth1/10"));
        let l = |a: &str, b: &str| {
            links
                .iter()
                .find(|l| (l.from == a && l.to == b) || (l.from == b && l.to == a))
                .cloned()
        };
        // Spine A ↔ Leaf A1 : deux liens de 100G.
        let up = l("sw:leaf-a1", "sw:spine-a").unwrap();
        assert_eq!((up.count, up.speed, up.net), (2, 100_000_000_000, Net::A));
        assert!(up.load > 30.0 && up.load < 100.0);
        // La gestion voit les switchs par leur mgmt0.
        assert_eq!(l("sw:gestion", "sw:spine-a").unwrap().net, Net::G);
        // Les caméras : sur Leaf A1 et Leaf B1 ; le grandmaster, sur les spines.
        let cam = nodes.iter().find(|n| n.name == "CAM 1 Plateau").unwrap();
        let cam_links: Vec<&Link> = links.iter().filter(|l| l.from == cam.id).collect();
        assert!(cam_links.iter().any(|l| l.to == "sw:leaf-a1"
            && l.net == Net::A
            && l.ports == vec!["Leaf A1 · Eth1/2".to_string()]));
        assert!(cam_links
            .iter()
            .any(|l| l.to == "sw:leaf-b1" && l.net == Net::B));
        assert!(cam_links
            .iter()
            .any(|l| l.to == "sw:gestion" && l.net == Net::G));
        let gm = nodes.iter().find(|n| n.name == "Grandmaster PTP").unwrap();
        assert!(links
            .iter()
            .any(|l| l.from == gm.id && l.to == "sw:spine-a" && l.net == Net::A));
        // Les switchs ne sont pas aussi des équipements.
        assert!(!nodes.iter().any(|n| n.name == "Spine A" && n.kind != "sw"));
        // CAM 3 hors ligne : sa MAC n'est plus apprise ; là où elle était, en pointillés.
        let cam3 = nodes.iter().find(|n| n.name == "CAM 3 Plateau").unwrap();
        assert!(cam3.offline);
        assert!(links
            .iter()
            .any(|l| l.from == cam3.id && l.to == "sw:leaf-a1" && l.offline));
        let enc = nodes.iter().find(|n| n.name == "Encodeur Lyon").unwrap();
        assert!(enc.conflict);
    }
}
