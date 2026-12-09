//! La convention d'adressage multicast ST 2110 de Strata, et le contrôle d'un plan.
//!
//! Adresse `239.{E}{R}.{ID}.{F}`, port = partie ST 2110 × 1000 :
//! - E : la famille de l'essence (2 vidéo : 2110-20, -22 ; 3 audio : -30, -31 ; 4 données : -40,
//!   -41, -43) ;
//! - R : le réseau (1 : A, 2 : B) ;
//! - ID : l'équipement émetteur (1 à 254), le même sur A et B ;
//! - F : le numéro du flux pour cette essence (1 à 254), qui repart à 1 pour chaque essence.
//!
//! Au-delà de 254 flux d'une essence, le 3e octet passe à ID + (n − 1) div 254 et le 4e à
//! (n − 1) mod 254 + 1 : chaque ID ainsi pris est réservé à l'équipement.
//!
//! Les numéros d'une essence peuvent avoir des trous : des flux ajoutés « liés » prennent les
//! mêmes numéros dans toutes leurs essences, une essence en retard saute les siens.
use serde::Serialize;
use std::{collections::BTreeMap, net::Ipv4Addr};

/// Les parties ST 2110 connues, dans l'ordre.
pub const PARTS: [u8; 7] = [20, 22, 30, 31, 40, 41, 43];

/// Les 2e octets permis : famille × 10 + réseau.
pub const SECOND: [u8; 6] = [21, 22, 31, 32, 41, 42];

/// La famille (E) d'une partie ST 2110.
pub fn family(part: u8) -> Option<u8> {
    match part {
        20 | 22 => Some(2),
        30 | 31 => Some(3),
        40 | 41 | 43 => Some(4),
        _ => None,
    }
}

/// Le port UDP d'une partie (pair : partie × 1000).
pub fn port(part: u8) -> u16 {
    part as u16 * 1000
}

/// La partie par défaut d'une famille (une adresse vue ne dit pas -20 ou -22).
pub fn default_part(family: u8) -> Option<u8> {
    match family {
        2 => Some(20),
        3 => Some(30),
        4 => Some(40),
        _ => None,
    }
}

/// Les adresses d'un flux, sur les deux réseaux.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FlowAddr {
    pub a: Ipv4Addr,
    pub b: Ipv4Addr,
    pub port: u16,
    /// Le 3e octet (l'ID de l'équipement, ou un ID réservé au-delà de 254 flux).
    pub id: u8,
    /// Le 4e octet.
    pub f: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConvError {
    /// Une partie ST 2110 inconnue.
    Part(u8),
    /// Un numéro de flux nul.
    Flow,
    /// Le 3e octet sort de 1 à 254 (l'ID donné, ou l'ID pris au-delà de 254 flux).
    Id(u32),
}

impl std::fmt::Display for ConvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConvError::Part(p) => write!(f, "unknown ST 2110 part {p}"),
            ConvError::Flow => write!(f, "flow numbers start at 1"),
            ConvError::Id(id) => write!(f, "ID {id} out of 1-254"),
        }
    }
}

/// Les adresses du flux n° `flow` (à partir de 1) de la partie `part` de l'équipement `id`.
pub fn address(id: u32, part: u8, flow: u32) -> Result<FlowAddr, ConvError> {
    let e = family(part).ok_or(ConvError::Part(part))?;
    if flow == 0 {
        return Err(ConvError::Flow);
    }
    if !(1..=254).contains(&id) {
        return Err(ConvError::Id(id));
    }
    let id_eff = id + (flow - 1) / 254;
    let f = (flow - 1) % 254 + 1;
    if !(1..=254).contains(&id_eff) {
        return Err(ConvError::Id(id_eff));
    }
    let (id_eff, f) = (id_eff as u8, f as u8);
    Ok(FlowAddr {
        a: Ipv4Addr::new(239, e * 10 + 1, id_eff, f),
        b: Ipv4Addr::new(239, e * 10 + 2, id_eff, f),
        port: port(part),
        id: id_eff,
        f,
    })
}

/// Les ID pris par un équipement d'ID `id` qui a au plus `max_flows` flux dans une essence.
pub fn reserved(id: u32, max_flows: u32) -> std::ops::RangeInclusive<u32> {
    id..=id + max_flows.saturating_sub(1) / 254
}

/// Une adresse lue selon la convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Parsed {
    /// La famille : 2, 3 ou 4.
    pub family: u8,
    /// Le réseau : 1 (A) ou 2 (B).
    pub net: u8,
    pub id: u8,
    pub f: u8,
}

/// Pourquoi une adresse n'est pas dans la convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    /// Pas en 239.0.0.0/8.
    Scope,
    /// Le 2e octet n'est pas 21, 22, 31, 32, 41 ou 42.
    Second,
    /// Le 3e ou le 4e octet hors de 1 à 254.
    Range,
}

/// Lit une adresse selon la convention.
pub fn parse(ip: Ipv4Addr) -> Result<Parsed, Off> {
    let [a, b, c, d] = ip.octets();
    if a != 239 {
        return Err(Off::Scope);
    }
    if !SECOND.contains(&b) {
        return Err(Off::Second);
    }
    if !(1..=254).contains(&c) || !(1..=254).contains(&d) {
        return Err(Off::Range);
    }
    Ok(Parsed {
        family: b / 10,
        net: b % 10,
        id: c,
        f: d,
    })
}

/// Les défauts d'un flux donné par ses deux adresses et son port (un flux du Core, un flux vu).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Issue {
    /// Une adresse hors convention.
    Convention,
    /// A n'est pas sur le réseau 1 ou B pas sur le réseau 2.
    Network,
    /// A et B diffèrent autrement que par R.
    Pair,
    /// Le port n'est pas partie × 1000 (ou pas pair).
    Port,
    /// L'essence ne correspond pas à la famille de l'adresse.
    Essence,
}

/// Contrôle un flux : `a`, `b` (facultative : un flux sans réseau B), `port` et sa partie.
pub fn check(a: Ipv4Addr, b: Option<Ipv4Addr>, port_no: u16, part: u8) -> Vec<Issue> {
    let mut v = Vec::new();
    let pa = parse(a);
    let pb = b.map(parse);
    if pa.is_err() || matches!(pb, Some(Err(_))) {
        v.push(Issue::Convention);
    }
    if let Ok(pa) = pa {
        if pa.net != 1 {
            v.push(Issue::Network);
        }
        if family(part).is_some_and(|e| e != pa.family) {
            v.push(Issue::Essence);
        }
        if let Some(Ok(pb)) = pb {
            if pb.net != 2 && pa.net == 1 {
                v.push(Issue::Network);
            }
            if (pb.family, pb.id, pb.f) != (pa.family, pa.id, pa.f) {
                v.push(Issue::Pair);
            }
        }
    }
    if !port_no.is_multiple_of(2) || family(part).is_none_or(|_| port_no != port(part)) {
        v.push(Issue::Port);
    }
    v
}

/// Une suite de flux d'une même partie ST 2110 chez un émetteur.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Run {
    pub part: u8,
    pub count: u32,
    /// Les numéros laissés vides dans son essence juste avant elle (un trou).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gap: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Run {
    pub fn new(part: u8, count: u32) -> Run {
        Run {
            part,
            count,
            gap: 0,
        }
    }
}

/// Un émetteur du plan : un équipement, son ID, ses flux. Les flux sont numérotés par essence
/// (vidéo, audio, données) : 64 flux 2110-30 puis 4 flux 2110-31 sont les flux audio 1 à 68.
/// Une ligne du plan est un numéro F (ses flux vidéo, audio et données) ; elle peut avoir un nom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Emitter {
    pub key: String,
    pub name: String,
    pub id: u32,
    pub runs: Vec<Run>,
    /// Le nom de chaque ligne (n° F) nommée.
    pub names: BTreeMap<u32, String>,
}

/// Un flux du plan : sa partie, son n° dans son essence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Flow {
    pub part: u8,
    pub n: u32,
}

impl Emitter {
    /// Ses flux, dans l'ordre des suites.
    pub fn flows(&self) -> Vec<Flow> {
        let mut next: BTreeMap<u8, u32> = BTreeMap::new();
        let mut v = Vec::new();
        for r in &self.runs {
            let Some(e) = family(r.part) else { continue };
            let k = next.entry(e).or_insert(0);
            *k += r.gap;
            for _ in 0..r.count {
                *k += 1;
                v.push(Flow {
                    part: r.part,
                    n: *k,
                });
            }
        }
        v
    }

    /// Le dernier n° de chaque essence (trous compris).
    pub fn per_family(&self) -> BTreeMap<u8, u32> {
        last_per_family(&self.runs)
    }

    /// Le dernier n° d'une essence (0 : aucun flux).
    pub fn last(&self, family_of: u8) -> u32 {
        self.per_family().get(&family_of).copied().unwrap_or(0)
    }

    /// Les ID qu'il prend.
    pub fn reserved(&self) -> std::ops::RangeInclusive<u32> {
        reserved(
            self.id,
            self.per_family().values().copied().max().unwrap_or(0),
        )
    }

    /// Le premier n° de flux ajoutés à ces parties : le même pour toutes, après le dernier flux de
    /// chacune (liés) ; une seule partie : à la suite de son essence.
    pub fn first_free(&self, parts: &[u8]) -> u32 {
        parts
            .iter()
            .filter_map(|p| family(*p))
            .map(|e| self.last(e))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Le nombre de flux.
    pub fn count(&self) -> u32 {
        self.runs.iter().map(|r| r.count).sum()
    }

    /// Le n° du prochain flux d'une partie (dans son essence).
    pub fn next(&self, part: u8) -> u32 {
        family(part).map_or(1, |e| self.per_family().get(&e).copied().unwrap_or(0) + 1)
    }
}

/// Le dernier n° de chaque essence (trous compris).
pub fn last_per_family(runs: &[Run]) -> BTreeMap<u8, u32> {
    let mut m = BTreeMap::new();
    for r in runs {
        if let Some(e) = family(r.part) {
            *m.entry(e).or_insert(0) += r.gap + r.count;
        }
    }
    m
}

/// Ajoute `count` flux d'une partie à des suites : la dernière suite de son essence grandit si
/// elle est de la même partie, sinon une nouvelle suite.
pub fn add(runs: &mut Vec<Run>, part: u8, count: u32) {
    let e = family(part);
    match runs.iter_mut().rev().find(|r| family(r.part) == e) {
        Some(r) if r.part == part => r.count += count,
        _ => runs.push(Run::new(part, count)),
    }
}

/// Ajoute `count` flux d'une partie à partir du n° `from` : les numéros d'avant encore libres
/// dans son essence restent vides (un trou) ; `from` déjà pris : à la suite.
pub fn add_at(runs: &mut Vec<Run>, part: u8, from: u32, count: u32) {
    let Some(e) = family(part) else { return };
    let last = last_per_family(runs).get(&e).copied().unwrap_or(0);
    let gap = from.saturating_sub(last + 1);
    if gap == 0 {
        add(runs, part, count);
    } else {
        runs.push(Run { part, count, gap });
    }
}

/// Des suites remises d'aplomb : une suite vide passe son trou à la suivante de son essence (les
/// numéros des suivants ne bougent pas), puis disparaît.
fn tidy(runs: &mut Vec<Run>) {
    let mut carry: BTreeMap<u8, u32> = BTreeMap::new();
    for r in runs.iter_mut() {
        let Some(e) = family(r.part) else { continue };
        let c = carry.remove(&e).unwrap_or(0);
        if r.count == 0 {
            carry.insert(e, c + r.gap);
            r.gap = 0;
        } else {
            r.gap += c;
        }
    }
    runs.retain(|r| r.count > 0);
}

/// Les lignes (n° F) nommées qui n'ont plus de flux perdent leur nom.
pub fn prune_names(names: &mut BTreeMap<u32, String>, runs: &[Run]) {
    let e = Emitter {
        runs: runs.to_vec(),
        ..Emitter::default()
    };
    let used: std::collections::BTreeSet<u32> = e.flows().iter().map(|f| f.n).collect();
    names.retain(|n, _| used.contains(n));
}

/// Les suites avec ce nombre de flux pour chaque partie donnée (les autres ne changent pas) :
/// en plus, ajoutés au bout ; en moins, retirés des dernières suites de la partie.
pub fn set_counts(runs: &[Run], counts: &BTreeMap<u8, u32>) -> Vec<Run> {
    let mut out = runs.to_vec();
    for (&part, &want) in counts {
        let have: u32 = out.iter().filter(|r| r.part == part).map(|r| r.count).sum();
        if want > have {
            add(&mut out, part, want - have);
        } else {
            let mut cut = have - want;
            for r in out.iter_mut().rev().filter(|r| r.part == part) {
                let k = cut.min(r.count);
                r.count -= k;
                cut -= k;
            }
        }
    }
    tidy(&mut out);
    out
}

/// Retire les flux d'une essence à partir du n° `from` (compris).
pub fn cut(runs: &mut Vec<Run>, family_of: u8, from: u32) {
    let mut last = 0;
    for r in runs.iter_mut() {
        if family(r.part) != Some(family_of) {
            continue;
        }
        let start = last + r.gap + 1;
        last += r.gap + r.count;
        r.count = from.saturating_sub(start).min(r.count);
    }
    runs.retain(|r| r.count > 0);
}

/// Un défaut du plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Problem {
    /// Une adresse donnée à deux flux.
    Duplicate {
        addr: Ipv4Addr,
        a: String,
        b: String,
    },
    /// Deux émetteurs dont les ID se recouvrent.
    Overlap { id: u32, a: String, b: String },
    /// Un flux dont l'adresse sort de la convention (ID au-delà de 254).
    Range {
        key: String,
        part: u8,
        flow: u32,
        id: u32,
    },
}

/// Contrôle un plan : chaque adresse calculée, les doublons, les ID qui se recouvrent.
pub fn validate(emitters: &[Emitter]) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut owner: BTreeMap<u32, &str> = BTreeMap::new();
    for e in emitters {
        for id in e.reserved() {
            match owner.get(&id) {
                Some(o) if *o != e.key => out.push(Problem::Overlap {
                    id,
                    a: o.to_string(),
                    b: e.key.clone(),
                }),
                _ => {
                    owner.insert(id, &e.key);
                }
            }
        }
    }
    let mut seen: BTreeMap<Ipv4Addr, &str> = BTreeMap::new();
    for e in emitters {
        for fl in e.flows() {
            match address(e.id, fl.part, fl.n) {
                Ok(x) => {
                    for addr in [x.a, x.b] {
                        match seen.get(&addr) {
                            Some(o) => out.push(Problem::Duplicate {
                                addr,
                                a: o.to_string(),
                                b: e.key.clone(),
                            }),
                            None => {
                                seen.insert(addr, &e.key);
                            }
                        }
                    }
                }
                Err(ConvError::Id(id)) => {
                    out.push(Problem::Range {
                        key: e.key.clone(),
                        part: fl.part,
                        flow: fl.n,
                        id,
                    });
                    break;
                }
                Err(_) => {}
            }
        }
    }
    out
}

/// Le flux du plan qui porte cette adresse (A ou B) : l'émetteur et le flux.
pub fn find(emitters: &[Emitter], ip: Ipv4Addr) -> Option<(&Emitter, Flow)> {
    let p = parse(ip).ok()?;
    for e in emitters {
        if !e.reserved().contains(&(p.id as u32)) {
            continue;
        }
        let n = (p.id as u32 - e.id) * 254 + p.f as u32;
        if let Some(fl) = e
            .flows()
            .into_iter()
            .find(|f| family(f.part) == Some(p.family) && f.n == n)
        {
            return Some((e, fl));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn examples() {
        let x = address(23, 20, 1).unwrap();
        assert_eq!(
            (x.a, x.b, x.port),
            (ip("239.21.23.1"), ip("239.22.23.1"), 20000)
        );
        let x = address(23, 30, 2).unwrap();
        assert_eq!(
            (x.a, x.b, x.port),
            (ip("239.31.23.2"), ip("239.32.23.2"), 30000)
        );
        let x = address(23, 40, 1).unwrap();
        assert_eq!(
            (x.a, x.b, x.port),
            (ip("239.41.23.1"), ip("239.42.23.1"), 40000)
        );
        let x = address(30, 30, 300).unwrap();
        assert_eq!(
            (x.a, x.b, x.port),
            (ip("239.31.31.46"), ip("239.32.31.46"), 30000)
        );
        assert_eq!(x.id, 31);
    }

    #[test]
    fn ports() {
        let p: Vec<u16> = PARTS.iter().map(|&p| port(p)).collect();
        assert_eq!(p, [20000, 22000, 30000, 31000, 40000, 41000, 43000]);
        assert_eq!(address(5, 22, 1).unwrap().a, ip("239.21.5.1"));
        assert_eq!(address(5, 31, 1).unwrap().port, 31000);
        assert_eq!(address(5, 43, 3).unwrap().b, ip("239.42.5.3"));
    }

    #[test]
    fn beyond_254_flows() {
        assert_eq!(address(30, 30, 254).unwrap().a, ip("239.31.30.254"));
        assert_eq!(address(30, 30, 255).unwrap().a, ip("239.31.31.1"));
        assert_eq!(address(30, 30, 508).unwrap().a, ip("239.31.31.254"));
        assert_eq!(address(30, 30, 509).unwrap().a, ip("239.31.32.1"));
        assert_eq!(reserved(30, 300), 30..=31);
        assert_eq!(reserved(30, 254), 30..=30);
        assert_eq!(reserved(30, 0), 30..=30);
        // L'ID pris au-delà de 254 sort de la plage : refusé.
        assert_eq!(address(254, 30, 255), Err(ConvError::Id(255)));
        assert_eq!(address(0, 30, 1), Err(ConvError::Id(0)));
        assert_eq!(address(255, 30, 1), Err(ConvError::Id(255)));
        assert_eq!(address(1, 21, 1), Err(ConvError::Part(21)));
        assert_eq!(address(1, 20, 0), Err(ConvError::Flow));
    }

    #[test]
    fn parsing() {
        assert_eq!(
            parse(ip("239.31.23.2")),
            Ok(Parsed {
                family: 3,
                net: 1,
                id: 23,
                f: 2
            })
        );
        assert_eq!(
            parse(ip("239.42.7.254")),
            Ok(Parsed {
                family: 4,
                net: 2,
                id: 7,
                f: 254
            })
        );
        assert_eq!(parse(ip("239.10.2.1")), Err(Off::Second));
        assert_eq!(parse(ip("239.23.2.1")), Err(Off::Second));
        assert_eq!(parse(ip("239.21.0.1")), Err(Off::Range));
        assert_eq!(parse(ip("239.21.1.255")), Err(Off::Range));
        assert_eq!(parse(ip("239.21.255.1")), Err(Off::Range));
        assert_eq!(parse(ip("232.21.1.1")), Err(Off::Scope));
    }

    #[test]
    fn checks() {
        assert!(check(ip("239.21.23.1"), Some(ip("239.22.23.1")), 20000, 20).is_empty());
        assert!(check(ip("239.21.23.1"), None, 22000, 22).is_empty());
        assert_eq!(
            check(ip("239.10.2.1"), Some(ip("239.11.2.1")), 5004, 22),
            vec![Issue::Convention, Issue::Port]
        );
        assert_eq!(
            check(ip("239.21.23.1"), Some(ip("239.22.23.2")), 20000, 20),
            vec![Issue::Pair]
        );
        assert_eq!(
            check(ip("239.21.23.1"), Some(ip("239.32.23.1")), 20000, 20),
            vec![Issue::Pair]
        );
        assert_eq!(
            check(ip("239.22.23.1"), Some(ip("239.21.23.1")), 20000, 20),
            vec![Issue::Network]
        );
        assert_eq!(
            check(ip("239.31.23.1"), Some(ip("239.32.23.1")), 20000, 20),
            vec![Issue::Essence]
        );
        assert_eq!(
            check(ip("239.31.23.1"), Some(ip("239.32.23.1")), 30001, 30),
            vec![Issue::Port]
        );
    }

    fn em(key: &str, id: u32, runs: &[(u8, u32)]) -> Emitter {
        Emitter {
            key: key.into(),
            name: key.into(),
            id,
            runs: runs
                .iter()
                .map(|&(part, count)| Run::new(part, count))
                .collect(),
            ..Emitter::default()
        }
    }

    #[test]
    fn plan() {
        let ok = vec![
            em("cam1", 23, &[(20, 1), (30, 2), (40, 1)]),
            em("mix", 30, &[(20, 6), (30, 300), (40, 2)]),
            em("son", 40, &[(30, 64), (31, 4)]),
        ];
        assert!(validate(&ok).is_empty());
        assert_eq!(ok[1].reserved(), 30..=31);
        assert_eq!(ok[1].count(), 308);
        // 2110-30 puis 2110-31 : une seule numérotation audio, pas de doublon.
        let son = &ok[2];
        let f = son.flows();
        assert_eq!(
            (f[63], f[64]),
            (Flow { part: 30, n: 64 }, Flow { part: 31, n: 65 })
        );
        assert_eq!(address(40, 31, 65).unwrap().a, ip("239.31.40.65"));
        assert_eq!(son.next(31), 69);
        assert_eq!(son.next(20), 1);
        // L'ID 31 est réservé au mélangeur (300 flux audio) : un autre équipement en 31, refusé.
        let p = validate(&[em("mix", 30, &[(30, 300)]), em("cam", 31, &[(20, 1)])]);
        assert_eq!(
            p,
            vec![Problem::Overlap {
                id: 31,
                a: "mix".into(),
                b: "cam".into()
            }]
        );
        // Deux équipements au même ID : leurs adresses se doublent.
        let p = validate(&[em("a", 7, &[(20, 1)]), em("b", 7, &[(20, 1)])]);
        assert!(p.contains(&Problem::Duplicate {
            addr: ip("239.21.7.1"),
            a: "a".into(),
            b: "b".into()
        }));
        assert!(p.contains(&Problem::Overlap {
            id: 7,
            a: "a".into(),
            b: "b".into()
        }));
        let p = validate(&[em("x", 254, &[(30, 255)])]);
        assert!(p.contains(&Problem::Range {
            key: "x".into(),
            part: 30,
            flow: 255,
            id: 255
        }));
    }

    #[test]
    fn runs() {
        let mut r = vec![];
        add(&mut r, 30, 64);
        add(&mut r, 20, 2);
        add(&mut r, 31, 4);
        add(&mut r, 31, 1);
        add(&mut r, 30, 2);
        assert_eq!(
            r,
            vec![
                Run::new(30, 64),
                Run::new(20, 2),
                Run::new(31, 5),
                Run::new(30, 2)
            ]
        );
        cut(&mut r, 3, 66);
        assert_eq!(r, vec![Run::new(30, 64), Run::new(20, 2), Run::new(31, 1)]);
        cut(&mut r, 3, 1);
        assert_eq!(r, vec![Run::new(20, 2)]);
    }

    #[test]
    fn finding() {
        let plan = vec![
            em("cam1", 23, &[(20, 1), (30, 2)]),
            em("mix", 30, &[(30, 300)]),
            em("son", 40, &[(30, 2), (31, 2)]),
        ];
        let (e, fl) = find(&plan, ip("239.32.23.2")).unwrap();
        assert_eq!((e.key.as_str(), fl), ("cam1", Flow { part: 30, n: 2 }));
        let (e, fl) = find(&plan, ip("239.31.31.46")).unwrap();
        assert_eq!((e.key.as_str(), fl), ("mix", Flow { part: 30, n: 300 }));
        let (_, fl) = find(&plan, ip("239.31.40.4")).unwrap();
        assert_eq!(fl, Flow { part: 31, n: 4 });
        assert!(find(&plan, ip("239.31.23.3")).is_none());
        assert!(find(&plan, ip("239.41.23.1")).is_none());
        assert!(find(&plan, ip("239.10.2.1")).is_none());
    }

    #[test]
    fn counts_per_part() {
        let runs = vec![Run::new(30, 64), Run::new(31, 4), Run::new(30, 2)];
        let c = |v: &[(u8, u32)]| v.iter().copied().collect::<BTreeMap<u8, u32>>();
        // En moins : les dernières suites d'abord ; en plus : au bout ; les autres parties restent.
        assert_eq!(
            set_counts(&runs, &c(&[(30, 60)])),
            vec![Run::new(30, 60), Run::new(31, 4)]
        );
        assert_eq!(
            set_counts(&runs, &c(&[(31, 0), (20, 2)])),
            vec![Run::new(30, 64), Run::new(30, 2), Run::new(20, 2)]
        );
        assert_eq!(set_counts(&runs, &c(&[(30, 66), (31, 4)])), runs);
    }

    #[test]
    fn holes() {
        // Vidéo 1, audio 1 à 3 ; puis vidéo et audio liés à partir de 4 : la vidéo saute 2 et 3.
        let mut r = vec![Run::new(20, 1), Run::new(30, 3)];
        let mut e = em("cam", 23, &[]);
        e.runs = r.clone();
        assert_eq!(e.first_free(&[20, 30]), 4);
        assert_eq!(e.first_free(&[20]), 2);
        assert_eq!(e.first_free(&[40]), 1);
        add_at(&mut r, 20, 4, 2);
        add_at(&mut r, 30, 4, 2);
        assert_eq!(
            r,
            vec![
                Run::new(20, 1),
                Run::new(30, 5),
                Run {
                    part: 20,
                    count: 2,
                    gap: 2
                }
            ]
        );
        e.runs = r.clone();
        let v: Vec<u32> = e
            .flows()
            .iter()
            .filter(|f| f.part == 20)
            .map(|f| f.n)
            .collect();
        assert_eq!(v, [1, 4, 5]);
        assert_eq!((e.count(), e.last(2), e.next(20), e.next(30)), (8, 5, 6, 6));
        assert!(validate(std::slice::from_ref(&e)).is_empty());
        assert_eq!(
            find(&[e.clone()], ip("239.21.23.4")).unwrap().1,
            Flow { part: 20, n: 4 }
        );
        assert!(find(&[e.clone()], ip("239.21.23.2")).is_none());
        // Les trous comptent pour les ID réservés : 250 audio puis la vidéo liée au-delà.
        let mut big = vec![Run::new(30, 250), Run::new(20, 1)];
        add_at(&mut big, 20, 251, 10);
        let b = Emitter {
            id: 23,
            runs: big.clone(),
            ..Emitter::default()
        };
        assert_eq!(b.reserved(), 23..=24);
        assert_eq!(address(23, 20, 260).unwrap().a, ip("239.21.24.6"));
        // Moins de flux : les flux retirés libèrent leurs numéros (comme avant), les trous restent :
        // une suite vide passe son trou à la suivante de son essence.
        let mut r3 = vec![Run::new(20, 1)];
        add_at(&mut r3, 20, 4, 1);
        add(&mut r3, 22, 1);
        assert_eq!(
            r3,
            vec![
                Run::new(20, 1),
                Run {
                    part: 20,
                    count: 1,
                    gap: 2
                },
                Run::new(22, 1)
            ]
        );
        let less = set_counts(&r3, &[(20, 0)].into_iter().collect());
        assert_eq!(
            less,
            vec![Run {
                part: 22,
                count: 1,
                gap: 2
            }]
        );
        let x = Emitter {
            runs: less,
            ..Emitter::default()
        };
        assert_eq!(x.flows(), vec![Flow { part: 22, n: 3 }]);
        // Retirer à partir d'un n° : les suites d'après (et leur trou) partent.
        let mut c = r.clone();
        cut(&mut c, 2, 5);
        assert_eq!(
            c,
            vec![
                Run::new(20, 1),
                Run::new(30, 5),
                Run {
                    part: 20,
                    count: 1,
                    gap: 2
                }
            ]
        );
        cut(&mut c, 2, 2);
        assert_eq!(c, vec![Run::new(20, 1), Run::new(30, 5)]);
        // Les noms des lignes sans flux partent.
        let mut names: BTreeMap<u32, String> =
            [(1, "a".to_string()), (5, "b".into()), (9, "c".into())]
                .into_iter()
                .collect();
        prune_names(&mut names, &c);
        assert_eq!(names.keys().copied().collect::<Vec<_>>(), [1, 5]);
        // Un trou s'écrit, une suite sans trou s'écrit comme avant.
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"[{"part":20,"count":1},{"part":30,"count":5},{"part":20,"count":2,"gap":2}]"#
        );
    }
}
