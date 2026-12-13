//! Le plan multicast de la régie : les émetteurs (les équipements ST 2110 qui ont un ID), leurs
//! flux (vidéo, Audio 1, Audio 2, ANC) et leurs adresses selon la convention ; les groupes vus
//! sur les switchs qui sortent de la convention ou du plan (les écarts), avec l'adresse proposée.
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    net::Ipv4Addr,
};

use crate::{
    core::CoreFlow,
    inventory::{Device, Inventory},
    multicast::{self, Conv, Emitter, Ess, Slot},
    switches::Side,
};

/// L'émetteur d'un équipement (son ID, ses flux).
pub fn emitter_of(d: &Device) -> Emitter {
    Emitter {
        key: d.id.clone(),
        name: d.title(),
        id: d.id2110,
        flows: d.mcast.clone(),
        extras: d.extras.clone(),
    }
}

/// Les émetteurs de l'inventaire.
pub fn emitters(inv: &Inventory) -> Vec<Emitter> {
    let mut v: Vec<Emitter> = inv
        .devices
        .iter()
        .filter(|d| d.st2110 && d.id2110 > 0)
        .map(emitter_of)
        .collect();
    v.sort_by_key(|e| e.id);
    v
}

/// Les flux du Core par adresse (A ou B).
pub fn usage(flows: &[CoreFlow]) -> HashMap<Ipv4Addr, Vec<String>> {
    let mut m: HashMap<Ipv4Addr, Vec<String>> = HashMap::new();
    for f in flows {
        for (ip, _) in [f.red, f.blue].into_iter().flatten() {
            let e = m.entry(ip).or_default();
            if !e.contains(&f.name) {
                e.push(f.name.clone());
            }
        }
    }
    m
}

/// Une essence pour l'interface : sa norme, ses adresses A et B, son port, qui l'utilise, si
/// elle est vue (null : hors de la plage des ID).
fn ess_view(
    c: &Conv,
    e: &Emitter,
    x: &Ess,
    used: &HashMap<Ipv4Addr, Vec<String>>,
    seen: &BTreeSet<Ipv4Addr>,
) -> Value {
    let Ok(a) = c.address(e.id, x.part, x.f) else {
        return Value::Null;
    };
    let mut used_by = used.get(&a.a).cloned().unwrap_or_default();
    for u in used.get(&a.b).into_iter().flatten() {
        if !used_by.contains(u) {
            used_by.push(u.clone());
        }
    }
    json!({ "part": x.part, "f": x.f, "a": a.a, "b": a.b, "port": a.port, "usedBy": used_by,
            "seen": seen.contains(&a.a) || seen.contains(&a.b) })
}

/// Les flux d'un émetteur pour l'interface (chacun : vidéo, deux audios, ANC ; null : absent),
/// et ses données hors flux.
pub fn flows_view(
    c: &Conv,
    e: &Emitter,
    used: &HashMap<Ipv4Addr, Vec<String>>,
    seen: &BTreeSet<Ipv4Addr>,
) -> (Vec<Value>, Vec<Value>) {
    let all = e.essences();
    let get = |n: u32, slot: Slot| {
        all.iter()
            .find(|x| x.flow == n && x.slot == slot)
            .map_or(Value::Null, |x| ess_view(c, e, x, used, seen))
    };
    let mut flows: Vec<&multicast::Flow> = e.flows.iter().collect();
    flows.sort_by_key(|f| f.n);
    let flows = flows
        .into_iter()
        .map(|f| {
            json!({ "n": f.n, "name": f.name, "video": get(f.n, Slot::Video),
                    "audio": [get(f.n, Slot::Audio1), get(f.n, Slot::Audio2)], "anc": get(f.n, Slot::Anc) })
        })
        .collect();
    let extras = all
        .iter()
        .filter(|x| x.slot == Slot::Extra)
        .map(|x| ess_view(c, e, x, used, seen))
        .collect();
    (flows, extras)
}

/// Un groupe vu sur un switch.
#[derive(Clone, Debug, PartialEq)]
pub struct SeenGroup {
    pub group: Ipv4Addr,
    pub source: Option<Ipv4Addr>,
    /// Le réseau multicast du switch qui le voit.
    pub net: Side,
    pub switch: String,
}

/// Un écart : un flux vu hors convention ou hors plan, et l'adresse proposée.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Deviation {
    /// L'équipement émetteur, s'il est connu.
    pub device: Option<String>,
    pub name: String,
    pub part: Option<u8>,
    pub seen_a: Option<Ipv4Addr>,
    pub seen_b: Option<Ipv4Addr>,
    pub seen_port: Option<u16>,
    pub switches: Vec<String>,
    /// convention, plan.
    pub reason: String,
    pub proposal: Option<Proposal>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub n: u32,
    pub a: Ipv4Addr,
    pub b: Ipv4Addr,
    pub port: u16,
    /// Déjà dans le plan (rien à ajouter).
    pub in_plan: bool,
}

/// Les écarts des groupes vus.
pub fn deviations(
    c: &Conv,
    inv: &Inventory,
    plan: &[Emitter],
    seen: &[SeenGroup],
    core: &[CoreFlow],
) -> Vec<Deviation> {
    let all: BTreeSet<Ipv4Addr> = seen.iter().map(|g| g.group).collect();
    // Les groupes hors plan, réunis par adresse.
    let mut off: BTreeMap<Ipv4Addr, (Option<Ipv4Addr>, Side, Vec<String>)> = BTreeMap::new();
    for g in seen {
        if multicast::find(c, plan, g.group).is_some() {
            continue;
        }
        let e = off.entry(g.group).or_insert((None, g.net, Vec::new()));
        e.0 = e.0.or(g.source);
        if !e.2.contains(&g.switch) {
            e.2.push(g.switch.clone());
        }
    }
    let core_of = |ip: Ipv4Addr| {
        core.iter()
            .find(|f| f.red.map(|r| r.0) == Some(ip) || f.blue.map(|b| b.0) == Some(ip))
    };
    // (émetteur, partie) → adresses A et B vues.
    type Key = (Option<String>, Option<u8>);
    type Seen = (
        Vec<Ipv4Addr>,
        Vec<Ipv4Addr>,
        Vec<String>,
        Option<u16>,
        String,
    );
    let mut by: BTreeMap<Key, Seen> = BTreeMap::new();
    for (ip, (source, net, switches)) in off {
        let conv = c.parse(ip).ok();
        // L'émetteur : la source vue, sinon l'ID de l'adresse.
        // Deux équipements vus à la même adresse : l'intrus (celui dont ce n'est pas l'IP voulue).
        let by_source = source.and_then(|s| {
            let s = s.to_string();
            let seen = |d: &&crate::inventory::Device| d.addrs.iter().any(|i| i.ip == s);
            inv.devices
                .iter()
                .filter(seen)
                .find(|d| d.addrs.iter().any(|i| i.ip == s && i.want != s))
                .or_else(|| inv.devices.iter().find(seen))
                .or_else(|| {
                    inv.devices
                        .iter()
                        .find(|d| d.addrs.iter().any(|i| i.want == s))
                })
        });
        let dev = by_source.or_else(|| {
            conv.and_then(|c| {
                inv.devices.iter().find(|d| {
                    d.st2110
                        && d.id2110 > 0
                        && multicast::reserved(d.id2110, 1).contains(&(c.id as u32))
                })
            })
        });
        // Le réseau : R dans la convention, sinon celui du switch qui le voit.
        let net = match conv {
            Some(c) if c.net == 2 => Side::B,
            Some(_) => Side::A,
            None => net,
        };
        let cf = core_of(ip);
        let part = cf.map(|f| f.part()).or_else(|| {
            let p = conv?;
            let d = dev?;
            emitter_of(d)
                .essences()
                .iter()
                .find(|x| multicast::family(x.part) == Some(p.family))
                .map(|x| x.part)
                .or_else(|| multicast::default_part(p.family))
        });
        let part = part.or_else(|| conv.and_then(|c| multicast::default_part(c.family)));
        let reason = if conv.is_some() { "plan" } else { "convention" };
        let key = (dev.map(|d| d.id.clone()), part);
        // Un émetteur inconnu : chaque adresse à part.
        let key = if key.0.is_none() {
            (Some(format!("?{ip}")), part)
        } else {
            key
        };
        let e =
            by.entry(key)
                .or_insert((Vec::new(), Vec::new(), Vec::new(), None, reason.to_string()));
        if net == Side::B {
            e.1.push(ip);
        } else {
            e.0.push(ip);
        }
        for s in switches {
            if !e.2.contains(&s) {
                e.2.push(s);
            }
        }
        e.3 = e.3.or(cf
            .and_then(|f| {
                if f.red.map(|r| r.0) == Some(ip) {
                    f.red
                } else {
                    f.blue
                }
            })
            .map(|x| x.1)
            .filter(|p| *p > 0));
        if reason == "convention" {
            e.4 = reason.into();
        }
    }
    let mut out = Vec::new();
    for ((dev, part), (a, b, switches, port, reason)) in by {
        let device = dev.filter(|d| !d.starts_with('?'));
        let d = device.as_ref().and_then(|id| inv.get(id));
        let em = device
            .as_ref()
            .and_then(|id| plan.iter().find(|e| e.key == *id));
        // Les n° proposés : les flux du plan de cette partie encore jamais vus, puis les suivants.
        let mut free: Vec<(u32, bool)> = Vec::new();
        if let (Some(e), Some(p)) = (em, part) {
            for x in e.essences().into_iter().filter(|x| x.part == p) {
                if let Ok(a) = c.address(e.id, p, x.f) {
                    if !all.contains(&a.a) && !all.contains(&a.b) {
                        free.push((x.f, true));
                    }
                }
            }
        }
        let rows = a.len().max(b.len());
        let mut next = em.zip(part).map_or(1, |(e, p)| {
            multicast::family(p).map_or(1, |fam| e.last(fam) + 1)
        });
        for k in 0..rows {
            let proposal = match (d, part) {
                (Some(d), Some(p)) if d.id2110 > 0 => {
                    let (n, in_plan) = if k < free.len() {
                        free[k]
                    } else {
                        next += 1;
                        (next - 1, false)
                    };
                    c.address(d.id2110, p, n).ok().map(|x| Proposal {
                        n,
                        a: x.a,
                        b: x.b,
                        port: x.port,
                        in_plan,
                    })
                }
                _ => None,
            };
            out.push(Deviation {
                device: device.clone(),
                name: d.map(|d| d.label().to_string()).unwrap_or_default(),
                part,
                seen_a: a.get(k).copied(),
                seen_b: b.get(k).copied(),
                seen_port: port,
                switches: switches.clone(),
                reason: reason.clone(),
                proposal,
            });
        }
    }
    out
}

/// Le plan en CSV (séparé par des points-virgules, pour un tableur réglé en français).
pub fn csv(c: &Conv, plan: &[Emitter], used: &HashMap<Ipv4Addr, Vec<String>>) -> String {
    let q = |s: &str| {
        if s.contains([';', '"', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut s = String::from(
        "\u{feff}Équipement;ID;Flux;Nom;Essence;Norme;Réseau A;Réseau B;Port;Utilisé par\n",
    );
    for e in plan {
        for x in e.essences() {
            let Ok(a) = c.address(e.id, x.part, x.f) else {
                continue;
            };
            let what = match x.slot {
                Slot::Video => "Vidéo",
                Slot::Audio1 => "Audio 1",
                Slot::Audio2 => "Audio 2",
                Slot::Anc => "ANC",
                Slot::Extra => "Données",
            };
            let flow = e.flows.iter().find(|f| f.n == x.flow);
            let mut by = used.get(&a.a).cloned().unwrap_or_default();
            for u in used.get(&a.b).into_iter().flatten() {
                if !by.contains(u) {
                    by.push(u.clone());
                }
            }
            s.push_str(&format!(
                "{};{};{};{};{};ST 2110-{};{};{};{};{}\n",
                q(&e.name),
                e.id,
                if x.flow > 0 { x.flow.to_string() } else { String::new() },
                q(flow.map_or("", |f| f.name.as_str())),
                what,
                x.part,
                a.a,
                a.b,
                a.port,
                q(&by.join(", "))
            ));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{inventory::tests::addr, multicast::Flow};

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    fn inv() -> Inventory {
        let dev = |id: &str, name: &str, id2110: u32, a_ip: &str, mcast: Vec<Flow>| Device {
            id: id.into(),
            name: name.into(),
            st2110: true,
            id2110,
            known: true,
            addrs: vec![addr("", a_ip, a_ip)],
            mcast,
            ..Device::default()
        };
        Inventory {
            devices: vec![
                dev("cam1", "CAM 1", 23, "192.168.10.31", vec![Flow::full(1, "", 20, 30, false)]),
                dev("enc", "Encodeur", 70, "192.168.10.80", vec![Flow::full(1, "", 22, 30, false)]),
                dev(
                    "gfx",
                    "Graphics",
                    2,
                    "192.168.10.11",
                    vec![
                        Flow {
                            n: 1,
                            video: Some(20),
                            ..Flow::default()
                        },
                        Flow {
                            n: 2,
                            video: Some(20),
                            ..Flow::default()
                        },
                    ],
                ),
            ],
            ..Inventory::default()
        }
    }

    fn g(group: &str, source: Option<&str>, net: Side) -> SeenGroup {
        SeenGroup {
            group: ip(group),
            source: source.map(ip),
            net,
            switch: if net == Side::A {
                "Leaf A1".into()
            } else {
                "Leaf B1".into()
            },
        }
    }

    #[test]
    fn rows_and_usage() {
        let inv = inv();
        let plan = emitters(&inv);
        assert_eq!(plan.iter().map(|e| e.id).collect::<Vec<_>>(), [2, 23, 70]);
        let core = vec![CoreFlow {
            id: "c".into(),
            name: "CAM 1".into(),
            essence: "video".into(),
            output: false,
            jpegxs: false,
            red: Some((ip("239.21.23.1"), 20000)),
            blue: Some((ip("239.22.23.1"), 20000)),
        }];
        let used = usage(&core);
        let seen: BTreeSet<Ipv4Addr> = [ip("239.22.23.1")].into_iter().collect();
        let c = Conv::default();
        let (flows, extras) = flows_view(&c, &plan[1], &used, &seen);
        assert_eq!((flows.len(), extras.len()), (1, 0));
        let f = &flows[0];
        assert_eq!(f["video"]["a"], "239.21.23.1");
        assert_eq!(f["video"]["usedBy"], json!(["CAM 1"]));
        assert_eq!(f["video"]["seen"], true);
        assert_eq!((f["audio"][1]["a"].as_str(), f["audio"][1]["seen"].as_bool()), (Some("239.31.23.2"), Some(false)));
        assert!(f["anc"].is_null());
        let text = csv(&c, &plan, &used);
        assert!(text.contains("CAM 1;23;1;;Vidéo;ST 2110-20;239.21.23.1;239.22.23.1;20000;CAM 1\n"));
        assert!(text.contains("CAM 1;23;1;;Audio 2;ST 2110-30;239.31.23.2;239.32.23.2;30000;\n"));
    }

    #[test]
    fn gaps() {
        let inv = inv();
        let plan = emitters(&inv);
        let seen = vec![
            // Dans le plan : rien.
            g("239.21.23.1", None, Side::A),
            // Hors convention, source connue : l'encodeur ; A et B réunis.
            g("239.10.2.1", Some("192.168.10.80"), Side::A),
            g("239.11.2.1", Some("192.168.10.80"), Side::B),
            // Dans la convention, hors plan : un 3e flux vidéo de Graphics.
            g("239.21.2.3", None, Side::A),
            // Un émetteur inconnu.
            g("239.255.0.1", None, Side::A),
        ];
        let core = vec![CoreFlow {
            id: "l".into(),
            name: "Lyon".into(),
            essence: "video".into(),
            output: false,
            jpegxs: true,
            red: Some((ip("239.10.2.1"), 5004)),
            blue: Some((ip("239.11.2.1"), 5004)),
        }];
        let d = deviations(&Conv::default(), &inv, &plan, &seen, &core);
        assert_eq!(d.len(), 3, "{d:#?}");
        let enc = d
            .iter()
            .find(|x| x.device.as_deref() == Some("enc"))
            .unwrap();
        assert_eq!(
            (
                enc.reason.as_str(),
                enc.part,
                enc.seen_a,
                enc.seen_b,
                enc.seen_port
            ),
            (
                "convention",
                Some(22),
                Some(ip("239.10.2.1")),
                Some(ip("239.11.2.1")),
                Some(5004)
            )
        );
        // Le flux 2110-22 n° 1 du plan n'est jamais vu : c'est lui qu'on propose, déjà dans le plan.
        let p = enc.proposal.clone().unwrap();
        assert_eq!(
            (p.a, p.b, p.port, p.n, p.in_plan),
            (ip("239.21.70.1"), ip("239.22.70.1"), 22000, 1, true)
        );
        let gfx = d
            .iter()
            .find(|x| x.device.as_deref() == Some("gfx"))
            .unwrap();
        assert_eq!((gfx.reason.as_str(), gfx.part), ("plan", Some(20)));
        // Les deux flux vidéo du plan ne sont pas vus non plus : le premier est proposé.
        assert_eq!(gfx.proposal.clone().unwrap().a, ip("239.21.2.1"));
        let unknown = d.iter().find(|x| x.device.is_none()).unwrap();
        assert_eq!(
            (unknown.reason.as_str(), unknown.proposal.clone()),
            ("convention", None)
        );
    }

    #[test]
    fn proposal_beyond_the_plan() {
        let inv = inv();
        let plan = emitters(&inv);
        // CAM 1 : son flux vidéo est vu ; un 2e flux vidéo vu hors plan → le flux 2, à ajouter.
        let seen = vec![
            g("239.21.23.1", None, Side::A),
            g("239.21.23.2", Some("192.168.10.31"), Side::A),
        ];
        let d = deviations(&Conv::default(), &inv, &plan, &seen, &[]);
        assert_eq!(d.len(), 1);
        let p = d[0].proposal.clone().unwrap();
        assert_eq!((p.a, p.n, p.in_plan), (ip("239.21.23.2"), 2, false));
    }
}
