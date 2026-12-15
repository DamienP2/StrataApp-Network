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
    core::{CoreConv, CoreFlow},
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

/// Les émetteurs de l'inventaire ; celui du Core (ses flux envoyés, s'il répond) à la place de
/// l'équipement du serveur.
pub fn emitters(inv: &Inventory, core: Option<&Emitter>) -> Vec<Emitter> {
    let mut v: Vec<Emitter> = inv
        .devices
        .iter()
        .filter(|d| d.st2110 && d.id2110 > 0)
        .filter(|d| core.is_none_or(|c| c.key != d.id))
        .map(emitter_of)
        .chain(core.cloned())
        .collect();
    v.sort_by_key(|e| e.id);
    v
}

/// L'émetteur du Core : l'équipement `key` du serveur, l'ID du Core, ses flux envoyés (une ANC
/// coupée n'en est pas ; une adresse saisie à la main dans le Core l'est ici aussi).
pub fn core_emitter(key: &str, name: &str, cc: &CoreConv) -> Emitter {
    let flows = cc
        .senders
        .iter()
        .filter(|s| s.n > 0)
        .map(|s| {
            let part = |slot: &str| {
                s.essences
                    .iter()
                    .find(|x| x.slot == slot && (x.a.is_some() || x.b.is_some()))
            };
            let manual = [
                ("video", Slot::Video),
                ("audio1", Slot::Audio1),
                ("audio2", Slot::Audio2),
                ("anc", Slot::Anc),
            ]
            .into_iter()
            .filter_map(|(name, slot)| {
                let x = part(name).filter(|x| x.manual)?;
                let m = multicast::Manual {
                    a: x.a.map(|a| a.0),
                    b: x.b.map(|b| b.0),
                    port: x.a.or(x.b).map(|a| a.1).filter(|p| *p > 0),
                };
                Some((slot, m))
            })
            .collect();
            multicast::Flow {
                n: s.n,
                name: s.name.clone(),
                video: part("video").map(|x| x.part),
                audio: [part("audio1").map(|x| x.part), part("audio2").map(|x| x.part)],
                anc: part("anc").is_some_and(|x| x.used),
                manual,
            }
        })
        .collect();
    Emitter {
        key: key.to_string(),
        name: name.to_string(),
        id: cc.convention.core,
        flows,
        extras: Vec::new(),
    }
}

/// Les flux envoyés du Core pour l'interface, tels que le Core les envoie (une adresse saisie à
/// la main : `manual`).
pub fn core_flows_view(
    cc: &CoreConv,
    used: &HashMap<Ipv4Addr, Vec<String>>,
    seen: &BTreeSet<Ipv4Addr>,
) -> Vec<Value> {
    let mut senders: Vec<&crate::core::Sender> = cc.senders.iter().filter(|s| s.n > 0).collect();
    senders.sort_by_key(|s| s.n);
    senders
        .into_iter()
        .map(|s| {
            let get = |slot: &str, k: Slot| {
                let Some(x) = s.essences.iter().find(|x| x.slot == slot) else {
                    return Value::Null;
                };
                if slot == "anc" && !x.used {
                    return Value::Null;
                }
                let ips: Vec<Ipv4Addr> = [x.a, x.b].into_iter().flatten().map(|a| a.0).collect();
                let mut used_by: Vec<String> = Vec::new();
                for u in ips.iter().flat_map(|ip| used.get(ip).into_iter().flatten()) {
                    if !used_by.contains(u) {
                        used_by.push(u.clone());
                    }
                }
                json!({ "part": x.part, "f": multicast::f_of(k, s.n), "a": x.a.map(|a| a.0), "b": x.b.map(|b| b.0),
                        "port": x.a.or(x.b).map_or(0, |a| a.1), "usedBy": used_by,
                        "seen": ips.iter().any(|ip| seen.contains(ip)), "manual": x.manual })
            };
            json!({ "n": s.n, "name": s.name, "video": get("video", Slot::Video),
                    "audio": [get("audio1", Slot::Audio1), get("audio2", Slot::Audio2)], "anc": get("anc", Slot::Anc),
                    "enabled": s.enabled })
        })
        .collect()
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
/// elle est vue, ce qui est saisi à la main (`hand` : a, b, port ; null : hors de la plage des
/// ID).
fn ess_view(
    c: &Conv,
    e: &Emitter,
    x: &Ess,
    used: &HashMap<Ipv4Addr, Vec<String>>,
    seen: &BTreeSet<Ipv4Addr>,
) -> Value {
    let Ok(a) = c.at(e.id, x) else {
        return Value::Null;
    };
    let m = x.manual;
    let hand: Vec<&str> = [("a", m.a.is_some()), ("b", m.b.is_some()), ("port", m.port.is_some())]
        .into_iter()
        .filter(|x| x.1)
        .map(|x| x.0)
        .collect();
    let mut used_by = used.get(&a.a).cloned().unwrap_or_default();
    for u in used.get(&a.b).into_iter().flatten() {
        if !used_by.contains(u) {
            used_by.push(u.clone());
        }
    }
    json!({ "part": x.part, "f": x.f, "a": a.a, "b": a.b, "port": a.port, "usedBy": used_by,
            "seen": seen.contains(&a.a) || seen.contains(&a.b), "hand": hand })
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
    prev: Option<&Conv>,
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
    // Une adresse de la convention d'avant (changée dans le Core) : la même essence du plan,
    // à proposer à sa nouvelle adresse, comme une réattribution.
    type Moved = (Vec<Ipv4Addr>, Vec<Ipv4Addr>, Vec<String>, bool);
    let mut moved: BTreeMap<(String, u8, u32), Moved> = BTreeMap::new();
    if let Some(p) = prev.filter(|p| *p != c) {
        off.retain(|ip, (_, _, switches)| {
            let Some((e, x)) = multicast::find(p, plan, *ip) else {
                return true;
            };
            let m = moved.entry((e.key.clone(), x.part, x.f)).or_default();
            if p.parse(*ip).is_ok_and(|q| q.net == 2) {
                m.1.push(*ip);
            } else {
                m.0.push(*ip);
            }
            for s in switches.iter() {
                if !m.2.contains(s) {
                    m.2.push(s.clone());
                }
            }
            m.3 |= c.parse(*ip).is_err();
            false
        });
    }
    let mut out = Vec::new();
    for ((key, part, f), (a, b, switches, off_conv)) in moved {
        let Some(e) = plan.iter().find(|e| e.key == key) else {
            continue;
        };
        let proposal = c.address(e.id, part, f).ok().map(|x| Proposal {
            n: f,
            a: x.a,
            b: x.b,
            port: x.port,
            in_plan: true,
        });
        for k in 0..a.len().max(b.len()) {
            out.push(Deviation {
                device: Some(key.clone()),
                name: inv.get(&key).map_or(e.name.clone(), |d| d.label().to_string()),
                part: Some(part),
                seen_a: a.get(k).copied(),
                seen_b: b.get(k).copied(),
                seen_port: None,
                switches: switches.clone(),
                reason: if off_conv { "convention" } else { "plan" }.into(),
                proposal: proposal.clone(),
            });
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
                if let Ok(a) = c.at(e.id, &x) {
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
            let Ok(a) = c.at(e.id, &x) else {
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
        let plan = emitters(&inv, None);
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
        let plan = emitters(&inv, None);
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
        let d = deviations(&Conv::default(), None, &inv, &plan, &seen, &core);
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
        let plan = emitters(&inv, None);
        // CAM 1 : son flux vidéo est vu ; un 2e flux vidéo vu hors plan → le flux 2, à ajouter.
        let seen = vec![
            g("239.21.23.1", None, Side::A),
            g("239.21.23.2", Some("192.168.10.31"), Side::A),
        ];
        let d = deviations(&Conv::default(), None, &inv, &plan, &seen, &[]);
        assert_eq!(d.len(), 1);
        let p = d[0].proposal.clone().unwrap();
        assert_eq!((p.a, p.n, p.in_plan), (ip("239.21.23.2"), 2, false));
    }

    #[test]
    fn the_core_emitter() {
        let mut inv = inv();
        // L'équipement du serveur avait son plan dans Network : le Core le remplace.
        inv.devices.push(Device {
            id: "srv".into(),
            name: "Strata".into(),
            st2110: true,
            id2110: 9,
            mcast: vec![Flow::full(1, "", 20, 30, true)],
            ..Device::default()
        });
        let cc = CoreConv::of(&crate::core::tests::sample()).unwrap();
        let core = core_emitter("srv", "Strata", &cc);
        assert_eq!((core.id, core.flows.len()), (5, 1));
        // L'ANC coupée n'est pas dans le plan ; ses adresses restent au Core.
        assert_eq!(
            core.flows[0],
            Flow {
                n: 1,
                name: "PGM".into(),
                manual: [(
                    Slot::Audio2,
                    multicast::Manual {
                        a: Some(ip("239.10.9.9")),
                        b: Some(ip("239.11.9.9")),
                        port: Some(5004)
                    }
                )]
                .into_iter()
                .collect(),
                ..Flow::full(1, "", 20, 30, false)
            }
        );
        // L'adresse saisie dans le Core est celle de son essence dans le plan.
        let one = std::slice::from_ref(&core);
        assert_eq!(multicast::find(&Conv::default(), one, ip("239.11.9.9")).unwrap().1.slot, Slot::Audio2);
        let plan = emitters(&inv, Some(&core));
        let ids: Vec<(&str, u32)> = plan.iter().map(|e| (e.key.as_str(), e.id)).collect();
        assert_eq!(ids, [("gfx", 2), ("srv", 5), ("cam1", 23), ("enc", 70)]);
        // Les flux tels que le Core les envoie : l'adresse saisie à la main, sans B.
        let seen: BTreeSet<Ipv4Addr> = [ip("239.10.9.9")].into_iter().collect();
        let v = core_flows_view(&cc, &HashMap::new(), &seen);
        assert_eq!(v.len(), 1);
        let f = &v[0];
        assert_eq!((&f["name"], &f["video"]["a"], &f["video"]["port"]), (&json!("PGM"), &json!("239.21.5.1"), &json!(20000)));
        assert!(f["audio"][0]["b"].is_null());
        assert_eq!(
            (&f["audio"][1]["a"], &f["audio"][1]["manual"], &f["audio"][1]["seen"], &f["audio"][1]["f"]),
            (&json!("239.10.9.9"), &json!(true), &json!(true), &json!(2))
        );
        assert!(f["anc"].is_null());
    }

    #[test]
    fn a_new_convention_shows_gaps() {
        let inv = inv();
        let plan = emitters(&inv, None);
        // Les switchs voient les flux de CAM 1 à leurs adresses d'avant.
        let seen = vec![
            g("239.21.23.1", Some("192.168.10.31"), Side::A),
            g("239.31.23.1", Some("192.168.10.31"), Side::A),
        ];
        assert!(deviations(&Conv::default(), None, &inv, &plan, &seen, &[]).is_empty());
        // Le Core change le préfixe : ces flux sortent de la convention, l'adresse nouvelle est
        // proposée (déjà dans le plan).
        let c = Conv {
            prefix: 238,
            ..Conv::default()
        };
        let d = deviations(&c, Some(&Conv::default()), &inv, &plan, &seen, &[]);
        assert_eq!(d.len(), 2, "{d:#?}");
        assert!(d.iter().all(|x| x.reason == "convention"));
        let v = d.iter().find(|x| x.part == Some(20)).unwrap();
        let p = v.proposal.clone().unwrap();
        assert_eq!((p.a, p.in_plan), (ip("238.21.23.1"), true));
        assert_eq!(v.device.as_deref(), Some("cam1"));
        // Sans la convention d'avant : hors convention, sans proposition.
        let d = deviations(&c, None, &inv, &plan, &seen, &[]);
        assert!(d.iter().all(|x| x.proposal.is_none()));
        // Un autre E pour l'audio : l'audio vu sort du plan.
        let c = Conv {
            e: multicast::Digits {
                audio: 5,
                ..multicast::Digits::default()
            },
            ..Conv::default()
        };
        let d = deviations(&c, Some(&Conv::default()), &inv, &plan, &seen, &[]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].device.as_deref(), Some("cam1"));
        assert_eq!(d[0].proposal.clone().unwrap().a, ip("239.51.23.1"));
    }
}
