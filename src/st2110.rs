// Un switch ST 2110 : ce qui compte pour les flux (PTP, multicast, QoS, MTU, séparation des
// réseaux A et B) et des vérifications, chacune avec son état et la commande NX-OS à regarder.
// Seulement d'après ce que le pilote lit : l'état relevé (ports, PTP, groupes, LLDP) et la
// configuration (`show running-config`, lue à la demande). Rien n'est modifié.
//
// Sources des valeurs : Cisco, « Precision Time Protocol for Timing in IP Fabric for Media »
// (domaine 127, intervalles SMPTE 2059-2 / AES67, corrections sous 500 ns, ports en Master / Slave
// / Passive) ; Cisco IP Fabric for Media Design Guide (NBM, IGMP, PIM, QoS en entrée sur tous les
// ports) ; AES67 (PTP en DSCP 46, médias en DSCP 34) ; SMPTE ST 2022-7 (deux réseaux séparés).
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{json, Value};

use crate::switches::{Side, SwState};

/// Une vérification : `id` (son texte côté interface), son état, ce qu'elle a trouvé, la commande.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Check {
    pub id: &'static str,
    /// ok, warn (à vérifier), bad (problème).
    pub level: &'static str,
    /// Les ports, VLAN ou valeurs en cause.
    pub items: Vec<String>,
    pub cmd: String,
}

fn check(id: &'static str, level: &'static str, items: Vec<String>, cmd: impl Into<String>) -> Check {
    Check { id, level, items, cmd: cmd.into() }
}

/// Ce que la configuration dit, en bref.
#[derive(Default, Debug, PartialEq)]
pub struct Conf {
    pub ptp: bool,
    pub domain: Option<String>,
    pub priority1: Option<String>,
    /// Les profils vus sur les ports (`smpte-2059-2`, `aes67`).
    pub profiles: BTreeSet<String>,
    pub ptp_ports: BTreeSet<String>,
    pub snooping: bool,
    /// Les VLAN qui ont un querier IGMP (snooping), et leur adresse.
    pub queriers: BTreeMap<String, String>,
    pub igmp_v3: bool,
    pub pim: bool,
    pub pim_ifs: BTreeSet<String>,
    pub ssm: Option<String>,
    pub nbm: bool,
    pub nbm_mode: Option<String>,
    pub nbm_policies: Vec<String>,
    /// Les DSCP des classes QoS (`match dscp 46`).
    pub dscp: BTreeSet<u32>,
    /// Les ports qui ont une politique QoS en entrée.
    pub qos_ports: BTreeSet<String>,
    pub jumbo: Option<u32>,
    /// Les ports avec un storm-control multicast.
    pub storm: BTreeSet<String>,
}

fn port_name(line: &str) -> Option<String> {
    let rest = line.strip_prefix("interface ")?.trim();
    let lower = rest.to_ascii_lowercase();
    if let Some(n) = lower.strip_prefix("ethernet") {
        return Some(format!("Eth{}", n.trim()));
    }
    if let Some(n) = lower.strip_prefix("vlan") {
        return Some(format!("Vlan{}", n.trim()));
    }
    Some(rest.to_string())
}

/// Lit la configuration (`show running-config`).
pub fn conf(text: &str) -> Conf {
    let mut c = Conf {
        snooping: true,
        ..Conf::default()
    };
    // Le bloc en cours : une interface, un VLAN (`vlan 110`, `vlan configuration 110`).
    let mut iface: Option<String> = None;
    let mut vlans: Vec<String> = Vec::new();
    for raw in text.lines() {
        let indented = raw.starts_with(' ');
        let l = raw.trim();
        if !indented {
            iface = None;
            vlans.clear();
            if let Some(p) = port_name(l) {
                iface = Some(p);
            } else if let Some(v) = l.strip_prefix("vlan configuration ").or_else(|| l.strip_prefix("vlan ")) {
                if !v.contains(',') && !v.contains('-') {
                    vlans.push(v.trim().to_string());
                }
            }
        }
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.as_slice() {
            ["feature", "ptp"] => c.ptp = true,
            ["feature", "pim"] => c.pim = true,
            ["feature", "nbm"] => c.nbm = true,
            ["ptp", "domain", d] if !indented => c.domain = Some(d.to_string()),
            ["ptp", "priority1", p] if !indented => c.priority1 = Some(p.to_string()),
            ["ptp"] if indented => {
                if let Some(p) = &iface {
                    c.ptp_ports.insert(p.clone());
                }
            }
            ["ptp", .., prof, _] if indented && w.contains(&"interval") && (*prof == "smpte-2059-2" || *prof == "aes67") => {
                c.profiles.insert(prof.to_string());
            }
            ["ptp", .., prof, _, _] if indented && w.contains(&"interval") && *prof == "aes67" => {
                c.profiles.insert(prof.to_string());
            }
            ["no", "ip", "igmp", "snooping"] if !indented => c.snooping = false,
            ["ip", "igmp", "snooping", "querier", ip] if indented => {
                for v in &vlans {
                    c.queriers.insert(v.clone(), ip.to_string());
                }
            }
            ["ip", "igmp", "version", "3"] => c.igmp_v3 = true,
            ["ip", "pim", "sparse-mode"] if indented => {
                if let Some(p) = &iface {
                    c.pim_ifs.insert(p.clone());
                }
            }
            ["ip", "pim", "ssm", "range", r] => c.ssm = Some(r.to_string()),
            ["nbm", "mode", m, ..] => c.nbm_mode = Some(m.to_string()),
            ["policy", name] if c.nbm => c.nbm_policies.push(name.to_string()),
            ["match", "dscp", rest @ ..] => {
                for x in rest.iter().flat_map(|x| x.split(',')) {
                    if let Ok(n) = x.parse() {
                        c.dscp.insert(n);
                    }
                }
            }
            ["service-policy", "type", "qos", "input", _] if indented => {
                if let Some(p) = &iface {
                    c.qos_ports.insert(p.clone());
                }
            }
            ["system", "jumbomtu", m] => c.jumbo = m.parse().ok(),
            ["storm-control", "multicast", ..] if indented => {
                if let Some(p) = &iface {
                    c.storm.insert(p.clone());
                }
            }
            _ => {}
        }
    }
    c
}

/// Un autre switch : ses noms (nom, hostname, adresse) et son réseau.
pub struct Peer {
    pub names: Vec<String>,
    pub side: Side,
}

/// Les noms d'une liste, triés par numéro de port (`Eth1/2` avant `Eth1/10`).
fn sorted(mut v: Vec<String>) -> Vec<String> {
    let key = |s: &String| -> (String, Vec<u32>) {
        let head: String = s.chars().take_while(|c| !c.is_ascii_digit()).collect();
        let nums = s[head.len()..].split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
        (head, nums)
    };
    v.sort_by_key(key);
    v.dedup();
    v
}

/// Les ports reliés à un autre switch (LLDP).
fn uplinks<'a>(st: &'a SwState, peers: &[Peer]) -> BTreeMap<&'a str, Option<Side>> {
    st.lldp
        .iter()
        .filter_map(|n| {
            let peer = peers.iter().find(|p| {
                p.names.iter().any(|x| {
                    !x.is_empty() && (n.name.eq_ignore_ascii_case(x) || n.name.split('.').next().is_some_and(|h| h.eq_ignore_ascii_case(x)) || n.mgmt.is_some_and(|m| m.to_string() == *x))
                })
            });
            peer.map(|p| (n.local.as_str(), Some(p.side)))
        })
        .collect()
}

/// Les vérifications d'un switch ST 2110 ; `cfg` : sa configuration, si elle a pu être lue.
pub fn checks(st: &SwState, side: Side, cfg: Option<&Conf>, peers: &[Peer]) -> Vec<Check> {
    let mut out = Vec::new();
    let up: Vec<_> = st.ports.iter().filter(|p| p.up).collect();
    let links = uplinks(st, peers);
    // PTP : calé sur le grandmaster, corrections sous 500 ns, ports dans un état stable.
    let ptp = &st.ptp;
    let slave = ptp.ports.iter().any(|(_, s)| s == "Slave");
    // Un port listé « Disabled » n'a pas PTP.
    let on = |p: &str| ptp.ports.iter().any(|(x, s)| x == p && s != "Disabled");
    out.push(if !ptp.ports.iter().any(|(x, _)| on(x)) {
        check("ptp-off", "bad", vec![], "show ptp brief")
    } else if !slave {
        check("ptp-lock", "bad", vec![], "show ptp parent")
    } else {
        check("ptp-lock", "ok", vec![ptp.grandmaster.clone()], "show ptp parent")
    });
    if let Some(o) = ptp.offset_ns {
        let lvl = if o.abs() > 1000.0 { "bad" } else if o.abs() > 500.0 { "warn" } else { "ok" };
        out.push(check("ptp-offset", lvl, vec![format!("{o:.0}")], "show ptp corrections"));
    }
    let odd: Vec<String> = ptp
        .ports
        .iter()
        .filter(|(p, s)| !matches!(s.as_str(), "Master" | "Slave" | "Passive" | "Disabled") && up.iter().any(|x| &x.name == p))
        .map(|(p, s)| format!("{p} {s}"))
        .collect();
    out.push(check("ptp-ports", if odd.is_empty() { "ok" } else { "warn" }, sorted(odd), "show ptp brief"));
    // Les ports qui portent des flux sans PTP.
    let no_ptp: Vec<String> = up
        .iter()
        .filter(|p| p.groups > 0 && !on(&p.name))
        .map(|p| p.name.clone())
        .collect();
    if !no_ptp.is_empty() {
        out.push(check("ptp-missing", "warn", sorted(no_ptp), "show ptp brief"));
    }
    if let Some(c) = cfg {
        if let Some(d) = &c.domain {
            if d != "127" {
                out.push(check("ptp-domain", "warn", vec![d.clone()], "show ptp clock"));
            }
        }
        // Multicast : le snooping, un querier sur chaque VLAN qui porte des flux (ou PIM).
        out.push(check("igmp-snooping", if c.snooping { "ok" } else { "bad" }, vec![], "show ip igmp snooping"));
        let media: BTreeSet<String> = st.groups.iter().map(|g| g.vlan.trim_start_matches("Vlan").to_string()).filter(|v| !v.is_empty()).collect();
        let missing: Vec<String> = media
            .iter()
            .filter(|v| !c.queriers.contains_key(*v) && !c.pim_ifs.contains(&format!("Vlan{v}")))
            .cloned()
            .collect();
        if !media.is_empty() {
            out.push(check(
                "igmp-querier",
                if missing.is_empty() { "ok" } else { "bad" },
                missing.clone(),
                format!("show ip igmp snooping querier vlan {}", missing.first().or(media.first()).unwrap()),
            ));
        }
        // QoS : une politique en entrée sur les ports qui portent des flux ou le PTP ; PTP en DSCP 46.
        let media_ports: Vec<String> = up
            .iter()
            .filter(|p| p.groups > 0 || links.contains_key(p.name.as_str()))
            .map(|p| p.name.clone())
            .collect();
        let no_qos: Vec<String> = media_ports.iter().filter(|p| !c.qos_ports.contains(*p)).cloned().collect();
        out.push(check("qos-ports", if no_qos.is_empty() { "ok" } else { "warn" }, sorted(no_qos), "show policy-map interface"));
        if !c.dscp.contains(&46) {
            out.push(check("qos-ptp", "warn", vec![], "show class-map type qos"));
        }
        // Le storm-control multicast coupe des flux.
        if !c.storm.is_empty() {
            out.push(check("storm", "bad", sorted(c.storm.iter().cloned().collect()), "show interface counters storm-control"));
        }
    }
    // Charge des liens : à vérifier au-delà de 80 %, problème au-delà de 95 %.
    let hot: Vec<(String, f64)> = up.iter().filter(|p| p.load() > 80.0).map(|p| (p.name.clone(), p.load())).collect();
    let lvl = if hot.iter().any(|(_, l)| *l > 95.0) { "bad" } else if hot.is_empty() { "ok" } else { "warn" };
    out.push(check("load", lvl, hot.iter().map(|(p, l)| format!("{p} {l:.0} %")).collect(), format!("show interface {}", hot.first().map_or("", |x| x.0.as_str()).replace("Eth", "ethernet"))));
    let errs: Vec<String> = up.iter().filter(|p| p.recent > 0).map(|p| format!("{} {}", p.name, p.recent)).collect();
    out.push(check("errors", if errs.is_empty() { "ok" } else { "warn" }, errs, "show interface counters errors"));
    // MTU des liens entre switchs : jumbo (9216).
    let small: Vec<String> = up
        .iter()
        .filter(|p| links.contains_key(p.name.as_str()) && p.mtu > 0 && p.mtu < 9216)
        .map(|p| format!("{} {}", p.name, p.mtu))
        .collect();
    out.push(check("mtu", if small.is_empty() { "ok" } else { "warn" }, small, "show interface | include MTU"));
    // Réseaux A et B séparés : aucun lien vers un switch de l'autre réseau.
    if side != Side::Other {
        let cross: Vec<String> = links
            .iter()
            .filter(|(_, s)| matches!(s, Some(x) if *x != side && *x != Side::Other))
            .map(|(p, _)| p.to_string())
            .collect();
        out.push(check("redblue", if cross.is_empty() { "ok" } else { "bad" }, sorted(cross), "show lldp neighbors"));
    }
    out
}

/// Le résumé ST 2110 d'un switch (PTP, multicast, QoS, MTU) et ses vérifications.
pub fn view(st: &SwState, side: Side, cfg: Option<&Conf>, peers: &[Peer]) -> Value {
    let checks = checks(st, side, cfg, peers);
    let mtus: BTreeSet<u32> = st.ports.iter().filter(|p| p.up && p.mtu > 0).map(|p| p.mtu).collect();
    let roles: BTreeMap<String, usize> = st.ptp.ports.iter().fold(BTreeMap::new(), |mut m, (_, s)| {
        *m.entry(s.clone()).or_default() += 1;
        m
    });
    json!({
        "side": side,
        "config": cfg.is_some(),
        "ptp": {
            "clock": st.ptp.clock, "domain": cfg.and_then(|c| c.domain.clone()).unwrap_or_else(|| st.ptp.domain.clone()),
            "grandmaster": st.ptp.grandmaster, "offset": st.ptp.offset_ns, "delay": st.ptp.delay_ns,
            "priority1": cfg.and_then(|c| c.priority1.clone()),
            "profiles": cfg.map(|c| c.profiles.iter().cloned().collect::<Vec<_>>()).unwrap_or_default(),
            "roles": roles,
        },
        "mcast": {
            "groups": st.groups.len(),
            "snooping": cfg.map(|c| c.snooping),
            "queriers": cfg.map(|c| c.queriers.iter().map(|(v, ip)| json!({ "vlan": v, "ip": ip })).collect::<Vec<_>>()),
            "igmpV3": cfg.map(|c| c.igmp_v3),
            "pim": cfg.map(|c| c.pim),
            "ssm": cfg.and_then(|c| c.ssm.clone()),
            "nbm": cfg.map(|c| c.nbm),
            "nbmMode": cfg.and_then(|c| c.nbm_mode.clone()),
        },
        "qos": {
            "dscp": cfg.map(|c| c.dscp.iter().copied().collect::<Vec<_>>()),
            "ports": cfg.map(|c| c.qos_ports.len()),
        },
        "mtu": { "jumbo": cfg.and_then(|c| c.jumbo), "ports": mtus.into_iter().collect::<Vec<_>>() },
        "storm": cfg.map(|c| c.storm.len()),
        "checks": checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: &str = "feature ptp\nfeature pim\nptp source 10.0.0.4\nptp domain 127\nptp priority1 128\n\
ip pim ssm range 232.0.0.0/8\nclass-map type qos match-all PTP\n  match dscp 46\n\
vlan 1,110\nvlan 110\n  name MEDIA-A\n  ip igmp snooping querier 10.110.0.1\nvlan 120\n  name MEDIA-B\n\
interface Ethernet1/1\n  switchport access vlan 110\n  mtu 9216\n  service-policy type qos input ST2110-IN\n  ptp\n\n\
interface Ethernet1/49\n  switchport mode trunk\n  mtu 1500\n  storm-control multicast level 1.00\n  ptp\n  ptp sync interval smpte-2059-2 -3\n  ptp announce interval aes67 0\n";

    #[test]
    fn the_config_is_read() {
        let c = conf(CFG);
        assert!(c.ptp && c.pim && c.snooping && !c.nbm);
        assert_eq!((c.domain.as_deref(), c.priority1.as_deref()), (Some("127"), Some("128")));
        assert_eq!(c.queriers.get("110").map(String::as_str), Some("10.110.0.1"));
        assert!(!c.queriers.contains_key("120"));
        assert_eq!(c.profiles.iter().map(String::as_str).collect::<Vec<_>>(), ["aes67", "smpte-2059-2"]);
        assert_eq!(c.ptp_ports.len(), 2);
        assert!(c.dscp.contains(&46) && c.qos_ports.contains("Eth1/1") && !c.qos_ports.contains("Eth1/49"));
        assert!(c.storm.contains("Eth1/49"));
        assert!(!conf("no ip igmp snooping\n").snooping);
    }

    #[test]
    fn checks_from_state_and_config() {
        use crate::nxos::{Group, Neighbor};
        use crate::switches::Port;
        let port = |name: &str, groups: u32, mtu: u32, bps: u64| Port {
            name: name.into(),
            up: true,
            admin_up: true,
            speed: 100_000_000_000,
            in_bps: bps,
            mtu,
            groups,
            ..Port::default()
        };
        let mut st = SwState::default();
        st.ports = vec![port("Eth1/1", 4, 9216, 10_000_000_000), port("Eth1/49", 0, 1500, 97_000_000_000)];
        st.ptp.ports = vec![("Eth1/1".into(), "Master".into()), ("Eth1/49".into(), "Listening".into())];
        st.ptp.offset_ns = Some(640.0);
        st.groups = vec![Group { group: "239.21.1.1".parse().unwrap(), vlan: "Vlan120".into(), source: None, iif: "Eth1/1".into(), ports: vec![] }];
        st.lldp = vec![Neighbor { local: "Eth1/49".into(), name: "SPINE-B.regie.local".into(), ..Neighbor::default() }];
        let peers = [Peer { names: vec!["SPINE-B".into()], side: Side::B }];
        let c = conf(CFG);
        let all = checks(&st, Side::A, Some(&c), &peers);
        let lvl = |id: &str| all.iter().find(|x| x.id == id).map(|x| (x.level, x.items.clone())).unwrap();
        assert_eq!(lvl("ptp-lock").0, "bad");
        assert_eq!(lvl("ptp-offset").0, "warn");
        assert_eq!(lvl("ptp-ports"), ("warn", vec!["Eth1/49 Listening".to_string()]));
        assert_eq!(lvl("igmp-querier"), ("bad", vec!["120".to_string()]));
        assert_eq!(lvl("qos-ports"), ("warn", vec!["Eth1/49".to_string()]));
        assert_eq!(lvl("storm").0, "bad");
        assert_eq!(lvl("load").0, "bad");
        assert_eq!(lvl("mtu"), ("warn", vec!["Eth1/49 1500".to_string()]));
        assert_eq!(lvl("redblue"), ("bad", vec!["Eth1/49".to_string()]));
        // Sans la configuration : seulement l'état.
        assert!(!checks(&st, Side::A, None, &peers).iter().any(|x| x.id == "igmp-querier"));
    }
}
