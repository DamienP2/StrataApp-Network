//! Le schéma du réseau, fait tout seul : les switchs reliés entre eux par LLDP ; chaque équipement
//! relié au port où sa MAC est apprise (le port de bord : sans switch voisin, le moins de MAC).
//! Chaque lien dit les plages qui y passent (celles des adresses de ces MAC) : l'interface en
//! fait une vue par plage.
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::{
    inventory::{self, Cell, Flags, Inventory},
    switches::{Role, Side, SwState, SwitchDef},
};

/// Une adresse d'un équipement, avec sa plage ("" : aucune).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct NodeIp {
    pub range: String,
    pub ip: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    /// `sw` pour un switch, sinon le type de l'équipement.
    pub kind: String,
    pub name: String,
    /// L'adresse SSH d'un switch, la première IP d'un équipement.
    pub ip: String,
    /// Les adresses de l'équipement, dans l'ordre.
    pub ips: Vec<NodeIp>,
    /// Le réseau multicast d'un switch (A, B ou aucun).
    pub side: Option<Side>,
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
    /// Les plages qui passent par ce lien.
    pub ranges: Vec<String>,
    /// Le switch (son nœud) joint par son port de gestion.
    pub mgmt: Option<String>,
    /// Une adresse en conflit passe par ce lien.
    pub conflict: bool,
    /// La charge (%).
    pub load: f64,
    /// Le nombre de liens réunis et leur débit.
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

fn is_mgmt(port: &str) -> bool {
    port.to_ascii_lowercase().starts_with("mgmt")
}

/// Où une MAC d'un équipement a été trouvée : (équipement, MAC, `<switch>:<port>`).
pub type Attach = (String, String, String);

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
                ips: Vec::new(),
                side: Some(d.net),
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
    // (switch, switch) → (le switch joint par son port de gestion, ports de chaque côté).
    let mut pairs: BTreeMap<(String, String), (Option<String>, Ports)> = BTreeMap::new();
    // Les équipements qui parlent LLDP : (équipement, switch, port, MAC).
    let mut lldp_dev: Vec<(String, String, String, String)> = Vec::new();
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
                let e = pairs.entry(key).or_insert((None, HashMap::new()));
                if is_mgmt(&n.port) {
                    e.0 = Some(t.id.clone());
                } else if is_mgmt(&n.local) {
                    e.0 = Some(d.id.clone());
                }
                e.1.entry(d.id.clone()).or_default().push(n.local.clone());
            } else {
                // Un équipement qui parle LLDP : par sa MAC ou son adresse de gestion.
                let chassis = crate::nxos::mac(&n.chassis).unwrap_or_default();
                let mgmt = n.mgmt.map(|m| m.to_string()).unwrap_or_default();
                let hit = inv.devices.iter().find_map(|x| {
                    x.addrs
                        .iter()
                        .find(|i| !chassis.is_empty() && i.mac == chassis)
                        .or_else(|| {
                            x.addrs
                                .iter()
                                .find(|i| !mgmt.is_empty() && (i.ip == mgmt || i.want == mgmt))
                        })
                        .map(|i| (x, i))
                });
                if let Some((dev, i)) = hit {
                    uplinks.insert((d.id.clone(), n.local.clone()));
                    lldp_dev.push((dev.id.clone(), d.id.clone(), n.local.clone(), i.mac.clone()));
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
    let mut links = Vec::new();
    let mut attach = Vec::new();
    // Les plages que sert chaque switch (celles de ses équipements).
    let mut served: HashMap<String, BTreeSet<String>> = HashMap::new();
    for dev in &inv.devices {
        // Un switch surveillé est déjà là, sous sa fiche.
        if dev
            .addrs
            .iter()
            .any(|i| switch_ips.contains(i.ip.as_str()) || switch_ips.contains(i.want.as_str()))
        {
            continue;
        }
        let f = flags.get(&dev.id).cloned().unwrap_or_default();
        // (switch, port, MAC)
        let mut mine: Vec<(String, String, String)> = Vec::new();
        let macs: BTreeSet<&str> = dev
            .addrs
            .iter()
            .map(|a| a.mac.as_str())
            .filter(|m| !m.is_empty())
            .collect();
        for mac in macs {
            let best = where_.get(mac).and_then(|c| {
                c.iter().min_by_key(|(sw, p)| {
                    per_port.get(&(sw.clone(), p.clone())).copied().unwrap_or(0)
                })
            });
            match best {
                Some((sw, p)) => {
                    let at = format!("{sw}:{p}");
                    if dev.addrs.iter().any(|a| a.mac == mac && a.at != at) {
                        attach.push((dev.id.clone(), mac.to_string(), at));
                    }
                    mine.push((sw.clone(), p.clone(), mac.to_string()));
                }
                // Plus vue : là où elle était la dernière fois.
                None => {
                    let last = dev.addrs.iter().find(|a| a.mac == mac && !a.at.is_empty());
                    if let Some((sw, p)) = last
                        .and_then(|a| a.at.split_once(':'))
                        .filter(|(sw, _)| defs.iter().any(|d| d.id == *sw))
                    {
                        mine.push((sw.to_string(), p.to_string(), mac.to_string()));
                    }
                }
            }
        }
        for (d, sw, p, mac) in &lldp_dev {
            if *d == dev.id && !mine.iter().any(|m| m.0 == *sw && m.2 == *mac) {
                mine.push((sw.clone(), p.clone(), mac.clone()));
            }
        }
        if mine.is_empty() {
            continue;
        }
        let id = format!("dev:{}", dev.id);
        // Un lien par switch : ses ports, les plages de ces MAC.
        let mut per_sw: BTreeMap<String, (Vec<String>, BTreeSet<String>, bool)> = BTreeMap::new();
        for (sw, p, mac) in &mine {
            let e = per_sw.entry(sw.clone()).or_default();
            if !e.0.contains(p) {
                e.0.push(p.clone());
            }
            for (k, a) in dev.addrs.iter().enumerate() {
                if a.mac == *mac {
                    let key = inv.key(a);
                    if !key.is_empty() {
                        e.1.insert(key);
                    }
                    if f.cells.get(k) == Some(&Cell::Conflict) {
                        e.2 = true;
                    }
                }
            }
        }
        for (sw, (ports, ranges, conflict)) in per_sw {
            served
                .entry(sw.clone())
                .or_default()
                .extend(ranges.iter().cloned());
            let xs: Vec<_> = ports.iter().filter_map(|p| port(&sw, p)).collect();
            links.push(Link {
                from: id.clone(),
                to: format!("sw:{sw}"),
                ranges: ranges.into_iter().collect(),
                mgmt: None,
                conflict,
                load: xs.iter().map(|x| x.load()).fold(0.0, f64::max),
                count: ports.len() as u32,
                speed: xs.iter().map(|x| x.speed).max().unwrap_or(0),
                offline: !f.online || !xs.iter().any(|x| x.up),
                ports: ports
                    .iter()
                    .map(|p| format!("{} · {p}", name_of(&sw)))
                    .collect(),
            });
        }
        let mut ips: Vec<NodeIp> = dev
            .addrs
            .iter()
            .filter(|a| !a.shown().is_empty())
            .map(|a| NodeIp {
                range: inv.key(a),
                ip: a.shown().to_string(),
            })
            .collect();
        ips.sort_by_key(|x| inventory::ip_num(&x.ip));
        nodes.push(Node {
            id,
            kind: if dev.kind.is_empty() {
                "q".into()
            } else {
                dev.kind.clone()
            },
            name: dev.title(),
            ip: dev.first_ip().to_string(),
            ips,
            side: None,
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
    // Les liens entre switchs : par le port de gestion, la plage de l'adresse SSH du switch
    // joint ; sinon les plages que servent les deux (toutes celles de l'un si l'autre n'en a pas).
    let empty = BTreeSet::new();
    let mut sw_links = Vec::new();
    for ((a, b), (mgmt, sides)) in &pairs {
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
        let ranges: Vec<String> = match mgmt {
            Some(m) => defs
                .iter()
                .find(|d| d.id == *m)
                .and_then(|d| inventory::range_in(&inv.ranges, &d.host))
                .map(|r| vec![r.cidr()])
                .unwrap_or_default(),
            None => {
                let ra = served.get(a).unwrap_or(&empty);
                let rb = served.get(b).unwrap_or(&empty);
                let both: Vec<String> = ra.intersection(rb).cloned().collect();
                if !both.is_empty() {
                    both
                } else {
                    ra.union(rb).cloned().collect()
                }
            }
        };
        sw_links.push(Link {
            from: format!("sw:{a}"),
            to: format!("sw:{b}"),
            ranges,
            mgmt: mgmt.as_ref().map(|m| format!("sw:{m}")),
            conflict: false,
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
    sw_links.extend(links);
    (nodes, sw_links, attach)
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
                    w.run(&d.id, &format!("{c} | json"))
                        .ok()
                        .and_then(|t| crate::switches::json_of(&t))
                        .unwrap_or_default(),
                );
            }
            states.insert(d.id.clone(), assemble(&out, &SwState::default(), 1000));
        }
        let mut inv = w.inventory();
        inv.observe(&w.scan(), crate::switches::now_ms());
        let flags = inv.flags(crate::switches::now_ms(), 600_000, &Default::default());
        let (nodes, links, attach) = build(&defs, &states, &inv, &flags);
        assert!(attach.iter().any(|(_, _, at)| at == "leaf-a1:Eth1/10"));
        let l = |a: &str, b: &str| {
            links
                .iter()
                .find(|l| (l.from == a && l.to == b) || (l.from == b && l.to == a))
                .cloned()
        };
        let a = vec!["192.168.10.0/24".to_string()];
        // Spine A ↔ Leaf A1 : deux liens de 100G, la plage de leurs équipements.
        let up = l("sw:leaf-a1", "sw:spine-a").unwrap();
        assert_eq!(
            (up.count, up.speed, &up.ranges, &up.mgmt),
            (2, 100_000_000_000, &a, &None)
        );
        assert!(up.load > 30.0 && up.load < 100.0);
        // La gestion voit les switchs par leur mgmt0 : la plage de leur adresse SSH.
        let m = l("sw:gestion", "sw:spine-a").unwrap();
        assert_eq!(m.ranges, vec!["10.0.0.0/24".to_string()]);
        assert_eq!(m.mgmt.as_deref(), Some("sw:spine-a"));
        // Les caméras : sur Leaf A1, Leaf B1 et la gestion ; le grandmaster, sur les spines.
        let cam = nodes.iter().find(|n| n.name == "CAM 1 Plateau").unwrap();
        assert_eq!(cam.ip, "10.0.0.31");
        assert_eq!(cam.ips.len(), 3);
        let cam_links: Vec<&Link> = links.iter().filter(|l| l.from == cam.id).collect();
        assert!(cam_links.iter().any(|l| l.to == "sw:leaf-a1"
            && l.ranges == a
            && l.ports == vec!["Leaf A1 · Eth1/2".to_string()]));
        assert!(cam_links
            .iter()
            .any(|l| l.to == "sw:leaf-b1" && l.ranges == ["192.168.20.0/24"]));
        assert!(cam_links
            .iter()
            .any(|l| l.to == "sw:gestion" && l.ranges == ["10.0.0.0/24"]));
        // Deux ports sur le même switch (deux plages) : un lien, deux ports.
        let srv = nodes.iter().find(|n| n.name.starts_with("Strata")).unwrap();
        let g = links
            .iter()
            .find(|l| l.from == srv.id && l.to == "sw:gestion")
            .unwrap();
        assert_eq!(g.count, 2);
        assert_eq!(g.ranges, ["10.0.0.0/24", "10.0.1.0/24"]);
        let gm = nodes.iter().find(|n| n.kind == "clk").unwrap();
        assert!(links
            .iter()
            .any(|l| l.from == gm.id && l.to == "sw:spine-a" && l.ranges == a));
        // Les switchs ne sont pas aussi des équipements.
        assert!(!nodes.iter().any(|n| n.name == "Spine A" && n.kind != "sw"));
        // CAM 3 hors ligne : sa MAC n'est plus apprise ; là où elle était, en pointillés.
        let cam3 = nodes.iter().find(|n| n.name == "CAM 3 Plateau").unwrap();
        assert!(cam3.offline);
        assert!(links
            .iter()
            .any(|l| l.from == cam3.id && l.to == "sw:leaf-a1" && l.offline));
        // L'encodeur est en conflit sur 192.168.10 : ce lien-là seulement.
        let enc = nodes.iter().find(|n| n.name == "Encodeur Lyon").unwrap();
        assert!(enc.conflict);
        let enc_links: Vec<&Link> = links.iter().filter(|l| l.from == enc.id).collect();
        assert!(enc_links.iter().any(|l| l.ranges == a && l.conflict));
        assert!(enc_links.iter().any(|l| l.ranges != a && !l.conflict));
    }
}
