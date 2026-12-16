//! L'onglet PTP d'un switch (lecture seule) : le grandmaster, l'horloge du switch, le parent,
//! l'écart au maître et le délai dans le temps (une heure, gardée par la relève), l'état de chaque
//! port et depuis quand, les événements PTP, les réseaux A et B comparés et des contrôles.
//!
//! Lu de `show ptp clock`, `parent`, `brief`, `corrections` et `time-property` (NX-OS 9.3 et 10.x).
//! Seuils de l'écart : 500 ns à surveiller, 1 µs un problème (`switches::ptp_level`).
use serde::Serialize;
use serde_json::{json, Value};

use crate::switches::{ptp_level, Side, SwState};

/// Un autre switch du réseau média, pour comparer A et B.
pub struct Peer<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub side: Side,
    pub st: Option<&'a SwState>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Check {
    pub id: &'static str,
    pub level: &'static str,
    pub args: Vec<String>,
    pub cmd: &'static str,
}

fn check(id: &'static str, level: &'static str, args: Vec<String>, cmd: &'static str) -> Check {
    Check { id, level, args, cmd }
}

/// La classe d'horloge d'un grandmaster (IEEE 1588, SMPTE ST 2059-2) : ok, warn ou bad.
pub fn class_level(c: &str) -> &'static str {
    match c.trim().parse::<u32>() {
        Ok(6 | 13 | 14) => "ok",
        Ok(7 | 52 | 58 | 187 | 193) => "warn",
        Ok(248 | 255) => "bad",
        _ => "warn",
    }
}

/// Le pire écart (en valeur absolue) des points depuis `since`.
fn worst(st: &SwState, since: u64) -> Option<f64> {
    st.ptp_hist
        .iter()
        .filter(|p| p.0 >= since)
        .flat_map(|p| [p.3, p.4])
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
}

/// Les contrôles PTP d'un switch.
pub fn checks(st: &SwState, peers: &[Peer], now: u64) -> Vec<Check> {
    let p = &st.ptp;
    let mut out = Vec::new();
    if let Some(w) = worst(st, now.saturating_sub(15 * 60_000)) {
        out.push(check("ptp-offset", ptp_level(w), vec![format!("max {w:.0} ns · 15 min")], "show ptp corrections"));
    }
    if !p.gm_class.is_empty() {
        out.push(check("ptp-gm", class_level(&p.gm_class), vec![p.gm_class.clone()], "show ptp parent"));
    }
    if !p.time_source.is_empty() {
        let l = p.time_source.to_ascii_lowercase();
        let lvl = if l.contains("gps") || l.contains("gnss") || l.contains("0x20") || l.contains("atomic") || l.contains("0x10") {
            "ok"
        } else {
            "warn"
        };
        out.push(check("ptp-source", lvl, vec![p.time_source.clone()], "show ptp time-property"));
    }
    // A et B : le même grandmaster (ou la même classe) partout sur un réseau, la même classe sur les deux.
    let media: Vec<(&Side, &SwState)> = peers.iter().filter_map(|x| x.st.map(|s| (&x.side, s))).filter(|(s, st)| **s != Side::Other && !st.ptp.grandmaster.is_empty()).collect();
    if media.len() > 1 {
        let mut odd = Vec::new();
        for side in [Side::A, Side::B] {
            let gms: std::collections::BTreeSet<&str> = media.iter().filter(|(s, _)| **s == side).map(|(_, st)| st.ptp.grandmaster.as_str()).collect();
            if gms.len() > 1 {
                odd.push(format!("{} : {} GM", if side == Side::A { "A" } else { "B" }, gms.len()));
            }
        }
        let classes: std::collections::BTreeSet<&str> = media.iter().map(|(_, st)| st.ptp.gm_class.as_str()).collect();
        if classes.len() > 1 {
            odd.push(format!("classes {}", classes.into_iter().collect::<Vec<_>>().join(", ")));
        }
        out.push(check("ptp-ab", if odd.is_empty() { "ok" } else { "warn" }, odd, "show ptp parent"));
    }
    let up = |name: &str| st.ports.iter().find(|x| x.name == name);
    let odd: Vec<String> = p
        .ports
        .iter()
        .filter(|(n, s)| {
            let port = up(n);
            port.is_some_and(|x| x.up) && (matches!(s.as_str(), "Listening" | "Uncalibrated" | "Pre-master" | "Faulty") || (s == "Disabled" && port.is_some_and(|x| x.groups > 0)))
        })
        .map(|(n, s)| format!("{n} {s}"))
        .collect();
    out.push(check("ptp-ports", if odd.is_empty() { "ok" } else { "warn" }, odd, "show ptp brief"));
    if !p.domain.is_empty() {
        out.push(check("ptp-domain", if p.domain == "127" { "ok" } else { "warn" }, vec![p.domain.clone()], "show ptp clock"));
    }
    out
}

/// La vue de l'onglet PTP.
pub fn view(st: &SwState, side: Side, peers: &[Peer], now: u64) -> Value {
    let p = &st.ptp;
    let slave = p.ports.iter().find(|(_, s)| s == "Slave").map(|(n, _)| n.clone()).unwrap_or_default();
    let ports: Vec<Value> = p
        .ports
        .iter()
        .filter(|(n, _)| st.ports.iter().any(|x| &x.name == n && x.up))
        .map(|(n, s)| json!({ "name": n, "state": s, "since": st.ptp_since.get(n) }))
        .collect();
    let events: Vec<&crate::switches::Event> = st.log.iter().filter(|e| matches!(e.kind.as_str(), "gm" | "ptp" | "ptpoffset" | "ptpclock")).take(50).collect();
    let peer_rows: Vec<Value> = peers
        .iter()
        .filter(|x| x.side != Side::Other)
        .map(|x| {
            let s = x.st.map(|s| &s.ptp);
            json!({ "id": x.id, "name": x.name, "side": x.side, "gm": s.map(|s| s.grandmaster.clone()).unwrap_or_default(),
                    "cls": s.map(|s| s.gm_class.clone()).unwrap_or_default(), "steps": s.and_then(|s| s.steps),
                    "offset": s.and_then(|s| s.offset_ns), "state": s.map(|s| s.state.clone()).unwrap_or_default() })
        })
        .collect();
    json!({
        "status": p.status, "side": side,
        "clock": { "kind": p.clock, "state": p.state, "domain": p.domain, "id": p.clock_id, "priority1": p.priority1, "priority2": p.priority2, "steps": p.steps },
        "parent": { "id": p.parent, "port": slave },
        "gm": { "id": p.grandmaster, "cls": p.gm_class, "accuracy": p.gm_accuracy, "priority1": p.gm_priority1, "priority2": p.gm_priority2,
                "source": p.time_source, "traceable": p.time_traceable },
        "offset": p.offset_ns, "delay": p.delay_ns,
        "hist": st.ptp_hist,
        "ports": ports,
        "events": events,
        "peers": peer_rows,
        "checks": checks(st, peers, now),
        "thresholds": [crate::switches::PTP_WARN_NS, crate::switches::PTP_BAD_NS],
        "at": now,
    })
}
