//! La convention d'adressage multicast ST 2110 de Strata, le plan par flux et son contrôle.
//!
//! Adresse `{préfixe}.{E}{R}.{ID}.{F}` (par défaut `239.{E}{R}.{ID}.{F}`), un port par norme
//! (par défaut partie ST 2110 × 1000) :
//! - E : l'essence (2 vidéo : 2110-20, -22 ; 3 audio : -30, -31 ; 4 données : -40, -41, -43) ;
//! - R : le réseau (1 : A, 2 : B) ;
//! - ID : l'équipement émetteur (1 à 254), le même sur A et B ;
//! - F : le numéro dans l'essence (1 à 254).
//!
//! Un émetteur a des flux, comme dans le Core : le flux n° n a une vidéo (F = n), Audio 1
//! (F = 2n − 1), Audio 2 (F = 2n) et l'ANC s'il est activé (2110-40, F = n). Les données 2110-41
//! et -43 gardent leur port mais restent hors des flux (des essences à part, leur F à elles).
//!
//! Une essence peut avoir son adresse A, B ou son port saisis à la main (`Manual`) : ils passent
//! avant la convention, partout (contrôles, écarts, CSV).
//!
//! Au-delà de F 254, le 3e octet passe à ID + (F − 1) div 254 et le 4e à (F − 1) mod 254 + 1 :
//! chaque ID ainsi pris est réservé à l'équipement.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::Ipv4Addr};

/// Les parties ST 2110 connues, dans l'ordre.
pub const PARTS: [u8; 7] = [20, 22, 30, 31, 40, 41, 43];

/// La famille (E par défaut) d'une partie ST 2110.
pub fn family(part: u8) -> Option<u8> {
    match part {
        20 | 22 => Some(2),
        30 | 31 => Some(3),
        40 | 41 | 43 => Some(4),
        _ => None,
    }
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

// ---------- La convention ----------

/// Le chiffre E de chaque essence.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Digits {
    pub video: u8,
    pub audio: u8,
    pub data: u8,
}

/// Le chiffre R de chaque réseau.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Nets {
    pub a: u8,
    pub b: u8,
}

/// La convention d'adressage, tenue par le Core (Flux › 2110 › Convention) :
/// `{prefix}.{E}{R}.{ID}.{F}`, un port par norme, la plage des ID des équipements, l'ID du Core.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Conv {
    pub prefix: u8,
    pub e: Digits,
    pub r: Nets,
    pub ports: BTreeMap<u8, u16>,
    pub ids: [u32; 2],
    /// L'ID des flux envoyés du Core (réservé à l'émetteur du serveur).
    pub core: u32,
}

impl Default for Digits {
    fn default() -> Digits {
        Digits {
            video: 2,
            audio: 3,
            data: 4,
        }
    }
}

impl Default for Nets {
    fn default() -> Nets {
        Nets { a: 1, b: 2 }
    }
}

impl Default for Conv {
    fn default() -> Conv {
        Conv {
            prefix: 239,
            e: Digits::default(),
            r: Nets::default(),
            ports: PARTS.iter().map(|&p| (p, p as u16 * 1000)).collect(),
            ids: [1, 254],
            core: 1,
        }
    }
}

impl Conv {
    /// Le chiffre E d'une famille (2, 3, 4).
    fn digit(&self, family: u8) -> u8 {
        match family {
            2 => self.e.video,
            3 => self.e.audio,
            _ => self.e.data,
        }
    }

    /// Le 2e octet d'une famille sur un réseau (1 : A, 2 : B).
    pub fn second(&self, family: u8, net: u8) -> u8 {
        self.digit(family) * 10 + if net == 2 { self.r.b } else { self.r.a }
    }

    /// Le port UDP d'une partie.
    pub fn port(&self, part: u8) -> u16 {
        self.ports
            .get(&part)
            .copied()
            .unwrap_or(part as u16 * 1000)
    }

    /// Les adresses de l'essence n° `f` (à partir de 1) de la partie `part` de l'équipement `id`.
    pub fn address(&self, id: u32, part: u8, f: u32) -> Result<FlowAddr, ConvError> {
        let e = family(part).ok_or(ConvError::Part(part))?;
        if f == 0 {
            return Err(ConvError::Flow);
        }
        let ok = |x: u32| (1..=254).contains(&x);
        if !ok(id) {
            return Err(ConvError::Id(id));
        }
        let id_eff = id + (f - 1) / 254;
        if !ok(id_eff) {
            return Err(ConvError::Id(id_eff));
        }
        let (id_eff, f) = (id_eff as u8, ((f - 1) % 254 + 1) as u8);
        Ok(FlowAddr {
            a: Ipv4Addr::new(self.prefix, self.second(e, 1), id_eff, f),
            b: Ipv4Addr::new(self.prefix, self.second(e, 2), id_eff, f),
            port: self.port(part),
            id: id_eff,
            f,
        })
    }

    /// Les adresses d'une essence du plan : celles de la convention, sauf ce qui est saisi à la
    /// main.
    pub fn at(&self, id: u32, x: &Ess) -> Result<FlowAddr, ConvError> {
        let mut a = self.address(id, x.part, x.f)?;
        let m = x.manual;
        a.a = m.a.unwrap_or(a.a);
        a.b = m.b.unwrap_or(a.b);
        a.port = m.port.unwrap_or(a.port);
        Ok(a)
    }

    /// Ce qui ne va pas (vide : rien) : les mêmes règles que le Core, qui ignore une convention
    /// fausse, et que la page des réglages.
    pub fn issues(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !(224..=239).contains(&self.prefix) {
            out.push("the prefix goes from 224 to 239");
        }
        let es = [self.e.video, self.e.audio, self.e.data].map(u32::from);
        if es.iter().any(|e| !(1..=9).contains(e)) {
            out.push("E goes from 1 to 9");
        } else if es[0] == es[1] || es[0] == es[2] || es[1] == es[2] {
            out.push("two essences have the same E");
        }
        let rs = [self.r.a, self.r.b].map(u32::from);
        if rs.iter().any(|r| *r > 9) {
            out.push("R goes from 0 to 9");
        } else if rs[0] == rs[1] {
            out.push("A and B have the same R");
        }
        if es.iter().any(|e| rs.iter().any(|r| e * 10 + r > 255)) {
            out.push("the second byte goes past 255");
        }
        let ports: Vec<u16> = PARTS.iter().map(|p| self.port(*p)).collect();
        if ports.iter().any(|p| *p < 1024) {
            out.push("a port goes from 1024 to 65535");
        } else if ports.iter().any(|p| p % 2 == 1) {
            out.push("a port is odd (RTP: even)");
        } else if ports
            .iter()
            .enumerate()
            .any(|(i, p)| ports[..i].contains(p))
        {
            out.push("two standards have the same port");
        }
        if !(1 <= self.ids[0] && self.ids[0] <= self.ids[1] && self.ids[1] <= 254) {
            out.push("the device IDs go from 1 to 254");
        } else if !(self.ids[0]..=self.ids[1]).contains(&self.core) {
            out.push("the Core ID is out of the device IDs");
        }
        out
    }

    /// Les adresses d'un émetteur qui changent en passant de `self` à `to` (A, B ou port d'une
    /// essence ; ce qui est saisi à la main ne change pas).
    pub fn moved(&self, to: &Conv, e: &Emitter) -> usize {
        e.essences()
            .iter()
            .filter(|x| self.at(e.id, x).ok() != to.at(e.id, x).ok())
            .count()
    }

    /// Le motif lisible : « 239.{E}{R}.{ID}.{F} ».
    pub fn pattern(&self) -> String {
        format!("{}.{{E}}{{R}}.{{ID}}.{{F}}", self.prefix)
    }

    /// Les ID qu'on peut donner aux équipements (la plage de la convention, dans 1 à 254).
    pub fn id_range(&self) -> std::ops::RangeInclusive<u32> {
        self.ids[0].max(1)..=self.ids[1].min(254)
    }

    /// Lit une adresse selon la convention.
    pub fn parse(&self, ip: Ipv4Addr) -> Result<Parsed, Off> {
        let [a, b, c, d] = ip.octets();
        if a != self.prefix {
            return Err(Off::Scope);
        }
        let (family, net) = [2, 3, 4]
            .into_iter()
            .flat_map(|f| [(f, 1), (f, 2)])
            .find(|&(f, n)| self.second(f, n) == b)
            .ok_or(Off::Second)?;
        if !(1..=254).contains(&c) || !(1..=254).contains(&d) {
            return Err(Off::Range);
        }
        Ok(Parsed {
            family,
            net,
            id: c,
            f: d,
        })
    }

    /// Contrôle un flux : `a`, `b` (facultative : un flux sans réseau B), `port` et sa partie.
    pub fn check(&self, a: Ipv4Addr, b: Option<Ipv4Addr>, port_no: u16, part: u8) -> Vec<Issue> {
        let mut v = Vec::new();
        let pa = self.parse(a);
        let pb = b.map(|x| self.parse(x));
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
        if family(part).is_none_or(|_| port_no != self.port(part)) {
            v.push(Issue::Port);
        }
        v
    }
}

/// Les adresses d'une essence, sur les deux réseaux.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FlowAddr {
    pub a: Ipv4Addr,
    pub b: Ipv4Addr,
    pub port: u16,
    /// Le 3e octet (l'ID de l'équipement, ou un ID réservé au-delà de F 254).
    pub id: u8,
    /// Le 4e octet.
    pub f: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConvError {
    /// Une partie ST 2110 inconnue.
    Part(u8),
    /// Un numéro nul.
    Flow,
    /// Le 3e octet sort de la plage des ID (l'ID donné, ou l'ID pris au-delà de F 254).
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

/// Les ID pris par un équipement d'ID `id` dont le plus grand F est `max_f`.
pub fn reserved(id: u32, max_f: u32) -> std::ops::RangeInclusive<u32> {
    id..=id + max_f.saturating_sub(1) / 254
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
    /// Pas sous le préfixe.
    Scope,
    /// Le 2e octet n'est pas un {E}{R} de la convention.
    Second,
    /// Le 3e ou le 4e octet hors de 1 à 254.
    Range,
}

/// Les défauts d'un flux donné par ses deux adresses et son port (un flux du Core, un flux vu).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Issue {
    /// Une adresse hors convention.
    Convention,
    /// A n'est pas sur le réseau A ou B pas sur le réseau B.
    Network,
    /// A et B diffèrent autrement que par R.
    Pair,
    /// Le port n'est pas celui de la norme.
    Port,
    /// L'essence ne correspond pas à la famille de l'adresse.
    Essence,
}

// ---------- Le plan par flux ----------

/// Ce qui est saisi à la main pour une essence (absent : selon la convention).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Manual {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<Ipv4Addr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl Manual {
    pub fn is_empty(&self) -> bool {
        *self == Manual::default()
    }
}

/// Un flux d'un émetteur : une vidéo, Audio 1, Audio 2 (leur norme ; aucune : absente) et l'ANC.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Flow {
    pub n: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// 20 ou 22.
    pub video: Option<u8>,
    /// Audio 1 et Audio 2 : 30 ou 31.
    pub audio: [Option<u8>; 2],
    /// L'ANC (2110-40).
    pub anc: bool,
    /// Les adresses et ports saisis à la main, par essence.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub manual: BTreeMap<Slot, Manual>,
}

impl Flow {
    /// Un flux complet : vidéo, deux audios, l'ANC s'il est demandé.
    pub fn full(n: u32, name: &str, video: u8, audio: u8, anc: bool) -> Flow {
        Flow {
            n,
            name: name.to_string(),
            video: Some(video),
            audio: [Some(audio), Some(audio)],
            anc,
            manual: BTreeMap::new(),
        }
    }

    /// Ses essences : la norme de la vidéo et des deux audios (0 : sans), l'ANC. Au moins une ;
    /// les saisies à la main des essences retirées sont oubliées.
    pub fn set_essences(&mut self, video: u8, audio: u8, anc: bool) -> Result<(), String> {
        if !matches!(video, 0 | 20 | 22) {
            return Err(format!("no video in ST 2110-{video}"));
        }
        if !matches!(audio, 0 | 30 | 31) {
            return Err(format!("no audio in ST 2110-{audio}"));
        }
        if video == 0 && audio == 0 && !anc {
            return Err("a flow needs at least one essence".into());
        }
        let some = |x: u8| (x != 0).then_some(x);
        self.video = some(video);
        self.audio = [some(audio), some(audio)];
        self.anc = anc;
        let gone = |s: &Slot| match s {
            Slot::Video => video == 0,
            Slot::Audio1 | Slot::Audio2 => audio == 0,
            Slot::Anc => !anc,
            Slot::Extra => false,
        };
        self.manual.retain(|s, _| !gone(s));
        Ok(())
    }
}

/// Une essence de données hors flux (2110-41, -43) : sa partie, son F.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extra {
    pub part: u8,
    pub n: u32,
}

/// La place d'une essence dans son flux.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Slot {
    Video,
    Audio1,
    Audio2,
    Anc,
    /// Hors flux (2110-41, -43).
    Extra,
}

/// Le F d'une essence du flux n° `n`.
pub fn f_of(slot: Slot, n: u32) -> u32 {
    match slot {
        Slot::Audio1 => 2 * n - 1,
        Slot::Audio2 => 2 * n,
        _ => n,
    }
}

/// Une essence du plan : son flux (0 : hors flux), sa place, sa partie, son F, ce qui est saisi
/// à la main.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Ess {
    pub flow: u32,
    pub slot: Slot,
    pub part: u8,
    pub f: u32,
    pub manual: Manual,
}

/// Un émetteur du plan : un équipement, son ID, ses flux, ses données hors flux.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Emitter {
    pub key: String,
    pub name: String,
    pub id: u32,
    pub flows: Vec<Flow>,
    pub extras: Vec<Extra>,
}

impl Emitter {
    /// Ses essences : flux par flux (vidéo, Audio 1, Audio 2, ANC), puis les données hors flux.
    pub fn essences(&self) -> Vec<Ess> {
        let mut v = Vec::new();
        let mut flows: Vec<&Flow> = self.flows.iter().collect();
        flows.sort_by_key(|f| f.n);
        for fl in flows {
            let mut push = |slot, part: Option<u8>| {
                if let Some(part) = part {
                    v.push(Ess {
                        flow: fl.n,
                        slot,
                        part,
                        f: f_of(slot, fl.n),
                        manual: fl.manual.get(&slot).copied().unwrap_or_default(),
                    });
                }
            };
            push(Slot::Video, fl.video);
            push(Slot::Audio1, fl.audio[0]);
            push(Slot::Audio2, fl.audio[1]);
            push(Slot::Anc, fl.anc.then_some(40));
        }
        for x in &self.extras {
            v.push(Ess {
                flow: 0,
                slot: Slot::Extra,
                part: x.part,
                f: x.n,
                manual: Manual::default(),
            });
        }
        v
    }

    /// Le plus grand F, toutes essences.
    pub fn max_f(&self) -> u32 {
        self.essences().iter().map(|e| e.f).max().unwrap_or(0)
    }

    /// Le plus grand F d'une famille (0 : aucun).
    pub fn last(&self, family_of: u8) -> u32 {
        self.essences()
            .iter()
            .filter(|e| family(e.part) == Some(family_of))
            .map(|e| e.f)
            .max()
            .unwrap_or(0)
    }

    /// Les ID qu'il prend.
    pub fn reserved(&self) -> std::ops::RangeInclusive<u32> {
        reserved(self.id, self.max_f())
    }

    /// Le nombre de flux (et de données hors flux).
    pub fn count(&self) -> u32 {
        (self.flows.len() + self.extras.len()) as u32
    }

    /// Un n° de flux pris : par un flux, ou (son ANC) par une donnée hors flux.
    pub fn taken(&self, n: u32) -> bool {
        self.flows.iter().any(|f| f.n == n) || self.extras.iter().any(|x| x.n == n)
    }

    /// Les `count` premiers numéros de flux libres (ceux des flux supprimés d'abord).
    pub fn free_ns(&self, count: u32) -> Vec<u32> {
        let mut v = Vec::new();
        let mut n = 1;
        while (v.len() as u32) < count {
            if !self.taken(n) {
                v.push(n);
            }
            n += 1;
        }
        v
    }
}

/// Reprend les suites par partie d'avant 0.5.0 : chaque essence garde son F (donc son adresse).
/// La vidéo n° n va au flux n, l'audio n° n au flux ⌈n/2⌉ (Audio 1 si n impair), l'ANC n° n au
/// flux n ; 2110-41 et -43 restent hors flux. Le nom d'une ligne n va au flux n.
pub fn from_runs(runs: &[Run], names: &BTreeMap<u32, String>) -> (Vec<Flow>, Vec<Extra>) {
    let mut flows: BTreeMap<u32, Flow> = BTreeMap::new();
    let mut extras = Vec::new();
    let mut next: BTreeMap<u8, u32> = BTreeMap::new();
    for r in runs {
        let Some(e) = family(r.part) else { continue };
        let k = next.entry(e).or_insert(0);
        *k += r.gap;
        for _ in 0..r.count {
            *k += 1;
            let n = *k;
            let m = match (e, r.part) {
                (2, _) | (4, 40) => n,
                (3, _) => n.div_ceil(2),
                (_, p) => {
                    extras.push(Extra { part: p, n });
                    continue;
                }
            };
            let fl = flows.entry(m).or_insert_with(|| Flow {
                n: m,
                ..Flow::default()
            });
            match e {
                2 => fl.video = Some(r.part),
                3 => fl.audio[((n - 1) % 2) as usize] = Some(r.part),
                _ => fl.anc = true,
            }
        }
    }
    for (n, f) in flows.iter_mut() {
        if let Some(x) = names.get(n) {
            f.name = x.clone();
        }
    }
    (flows.into_values().collect(), extras)
}

/// Une suite de flux d'une même partie ST 2110 (le plan d'avant 0.5.0, lu pour être repris).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub part: u8,
    pub count: u32,
    /// Les numéros laissés vides dans son essence juste avant elle (un trou).
    #[serde(default)]
    pub gap: u32,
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

/// Un défaut du plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Problem {
    /// Une adresse donnée à deux essences.
    Duplicate {
        addr: Ipv4Addr,
        a: String,
        b: String,
    },
    /// Deux émetteurs dont les ID se recouvrent.
    Overlap { id: u32, a: String, b: String },
    /// Une essence dont l'adresse sort de la convention (ID hors de la plage).
    Range {
        key: String,
        part: u8,
        flow: u32,
        id: u32,
    },
}

/// Contrôle un plan : chaque adresse calculée, les doublons, les ID qui se recouvrent.
pub fn validate(c: &Conv, emitters: &[Emitter]) -> Vec<Problem> {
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
        for x in e.essences() {
            match c.at(e.id, &x) {
                Ok(a) => {
                    for addr in [a.a, a.b] {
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
                        part: x.part,
                        flow: x.f,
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

/// L'essence du plan qui porte cette adresse (A ou B) : l'émetteur et l'essence (une adresse
/// saisie à la main comprise ; celle de la convention qu'elle remplace n'en est plus).
pub fn find<'a>(c: &Conv, emitters: &'a [Emitter], ip: Ipv4Addr) -> Option<(&'a Emitter, Ess)> {
    emitters.iter().find_map(|e| {
        e.essences()
            .into_iter()
            .find(|x| c.at(e.id, x).is_ok_and(|a| a.a == ip || a.b == ip))
            .map(|x| (e, x))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    fn conv() -> Conv {
        Conv::default()
    }

    #[test]
    fn examples() {
        let c = conv();
        let x = c.address(23, 20, 1).unwrap();
        assert_eq!(
            (x.a, x.b, x.port),
            (ip("239.21.23.1"), ip("239.22.23.1"), 20000)
        );
        let x = c.address(23, 30, 2).unwrap();
        assert_eq!(
            (x.a, x.b, x.port),
            (ip("239.31.23.2"), ip("239.32.23.2"), 30000)
        );
        let x = c.address(30, 30, 300).unwrap();
        assert_eq!((x.a, x.id), (ip("239.31.31.46"), 31));
        let p: Vec<u16> = PARTS.iter().map(|&p| c.port(p)).collect();
        assert_eq!(p, [20000, 22000, 30000, 31000, 40000, 41000, 43000]);
    }

    #[test]
    fn beyond_254() {
        let c = conv();
        assert_eq!(c.address(30, 30, 254).unwrap().a, ip("239.31.30.254"));
        assert_eq!(c.address(30, 30, 255).unwrap().a, ip("239.31.31.1"));
        assert_eq!(c.address(30, 30, 509).unwrap().a, ip("239.31.32.1"));
        assert_eq!(reserved(30, 300), 30..=31);
        assert_eq!(reserved(30, 0), 30..=30);
        assert_eq!(c.address(254, 30, 255), Err(ConvError::Id(255)));
        assert_eq!(c.address(0, 30, 1), Err(ConvError::Id(0)));
        assert_eq!(c.address(1, 21, 1), Err(ConvError::Part(21)));
        assert_eq!(c.address(1, 20, 0), Err(ConvError::Flow));
    }

    #[test]
    fn another_convention() {
        let c = Conv {
            prefix: 238,
            e: Digits {
                video: 5,
                audio: 6,
                data: 7,
            },
            r: Nets { a: 3, b: 4 },
            ports: [(20, 5004)].into_iter().collect(),
            ids: [10, 20],
            core: 10,
        };
        let x = c.address(12, 20, 1).unwrap();
        assert_eq!((x.a, x.b, x.port), (ip("238.53.12.1"), ip("238.54.12.1"), 5004));
        assert_eq!(c.port(30), 30000);
        assert_eq!(c.id_range(), 10..=20);
        assert_eq!(c.pattern(), "238.{E}{R}.{ID}.{F}");
        assert_eq!(c.address(255, 20, 1), Err(ConvError::Id(255)));
        assert_eq!(
            c.parse(ip("238.64.12.3")),
            Ok(Parsed {
                family: 3,
                net: 2,
                id: 12,
                f: 3
            })
        );
        assert_eq!(c.parse(ip("239.21.12.3")), Err(Off::Scope));
        assert_eq!(c.parse(ip("238.21.12.3")), Err(Off::Second));
    }

    #[test]
    fn parsing_and_checks() {
        let c = conv();
        assert_eq!(
            c.parse(ip("239.42.7.254")),
            Ok(Parsed {
                family: 4,
                net: 2,
                id: 7,
                f: 254
            })
        );
        assert_eq!(c.parse(ip("239.10.2.1")), Err(Off::Second));
        assert_eq!(c.parse(ip("239.21.0.1")), Err(Off::Range));
        assert_eq!(c.parse(ip("232.21.1.1")), Err(Off::Scope));
        assert!(c
            .check(ip("239.21.23.1"), Some(ip("239.22.23.1")), 20000, 20)
            .is_empty());
        assert_eq!(
            c.check(ip("239.10.2.1"), Some(ip("239.11.2.1")), 5004, 22),
            vec![Issue::Convention, Issue::Port]
        );
        assert_eq!(
            c.check(ip("239.21.23.1"), Some(ip("239.22.23.2")), 20000, 20),
            vec![Issue::Pair]
        );
        assert_eq!(
            c.check(ip("239.22.23.1"), Some(ip("239.21.23.1")), 20000, 20),
            vec![Issue::Network]
        );
        assert_eq!(
            c.check(ip("239.31.23.1"), Some(ip("239.32.23.1")), 20000, 20),
            vec![Issue::Essence]
        );
        assert_eq!(
            c.check(ip("239.31.23.1"), Some(ip("239.32.23.1")), 30001, 30),
            vec![Issue::Port]
        );
    }

    fn em(key: &str, id: u32, flows: Vec<Flow>) -> Emitter {
        Emitter {
            key: key.into(),
            name: key.into(),
            id,
            flows,
            extras: vec![],
        }
    }

    #[test]
    fn a_convention_is_checked() {
        assert!(conv().issues().is_empty());
        let mut c = conv();
        c.prefix = 240;
        c.e.audio = 2;
        c.r.b = 1;
        c.ports.insert(30, 30001);
        c.core = 0;
        assert_eq!(
            c.issues(),
            vec![
                "the prefix goes from 224 to 239",
                "two essences have the same E",
                "A and B have the same R",
                "a port is odd (RTP: even)",
                "the Core ID is out of the device IDs"
            ]
        );
        let mut c = conv();
        c.e.data = 26;
        c.ports.insert(41, 40000);
        assert_eq!(
            c.issues(),
            vec![
                "E goes from 1 to 9",
                "the second byte goes past 255",
                "two standards have the same port"
            ]
        );
    }

    #[test]
    fn addresses_that_move() {
        let c = conv();
        let mut f = Flow::full(1, "PGM", 20, 30, true);
        f.manual.insert(
            Slot::Video,
            Manual {
                a: Some(ip("239.200.1.1")),
                b: Some(ip("239.200.2.1")),
                port: Some(5004),
            },
        );
        let e = em("cam", 30, vec![f]);
        let mut to = conv();
        to.ports.insert(30, 32000);
        // Audio 1 et 2 changent de port ; la vidéo saisie à la main et l'ANC restent.
        assert_eq!(c.moved(&to, &e), 2);
        to.prefix = 238;
        assert_eq!(c.moved(&to, &e), 3);
        assert_eq!(c.moved(&c, &e), 0);
    }

    #[test]
    fn a_flow_and_its_essences() {
        let c = conv();
        let e = em(
            "mix",
            30,
            vec![
                Flow::full(1, "PGM", 20, 30, true),
                Flow::full(2, "PVW", 22, 31, false),
            ],
        );
        let addrs: Vec<(Slot, Ipv4Addr, u16)> = e
            .essences()
            .iter()
            .map(|x| {
                let a = c.address(e.id, x.part, x.f).unwrap();
                (x.slot, a.a, a.port)
            })
            .collect();
        assert_eq!(
            addrs,
            vec![
                (Slot::Video, ip("239.21.30.1"), 20000),
                (Slot::Audio1, ip("239.31.30.1"), 30000),
                (Slot::Audio2, ip("239.31.30.2"), 30000),
                (Slot::Anc, ip("239.41.30.1"), 40000),
                (Slot::Video, ip("239.21.30.2"), 22000),
                (Slot::Audio1, ip("239.31.30.3"), 31000),
                (Slot::Audio2, ip("239.31.30.4"), 31000),
            ]
        );
        assert!(validate(&c, std::slice::from_ref(&e)).is_empty());
        let (_, x) = find(&c, std::slice::from_ref(&e), ip("239.32.30.4")).unwrap();
        assert_eq!((x.flow, x.slot), (2, Slot::Audio2));
        assert!(find(&c, std::slice::from_ref(&e), ip("239.41.30.2")).is_none());
        // 127 flux : Audio 2 du flux 127 est F 254 ; le flux 128 prend l'ID suivant.
        let big = em("big", 30, (1..=128).map(|n| Flow::full(n, "", 20, 30, false)).collect());
        assert_eq!(big.reserved(), 30..=31);
        assert_eq!(c.address(30, 30, f_of(Slot::Audio1, 128)).unwrap().a, ip("239.31.31.1"));
    }

    #[test]
    fn free_numbers() {
        let mut e = em(
            "x",
            1,
            vec![Flow::full(1, "", 20, 30, false), Flow::full(3, "", 20, 30, false)],
        );
        assert_eq!(e.free_ns(3), [2, 4, 5]);
        // Une donnée hors flux en F 4 : le flux 4 garderait l'ANC en F 4, il est sauté.
        e.extras.push(Extra { part: 41, n: 4 });
        assert_eq!(e.free_ns(2), [2, 5]);
        assert_eq!(e.count(), 3);
    }

    #[test]
    fn overlaps_and_duplicates() {
        let c = conv();
        let mix = em("mix", 30, (1..=150).map(|n| Flow::full(n, "", 20, 30, false)).collect());
        let p = validate(&c, &[mix, em("cam", 31, vec![Flow::full(1, "", 20, 30, false)])]);
        assert_eq!(
            p[0],
            Problem::Overlap {
                id: 31,
                a: "mix".into(),
                b: "cam".into()
            }
        );
        // Les audios 255 et 256 du mélangeur sont ceux de CAM.
        assert!(p.contains(&Problem::Duplicate {
            addr: ip("239.31.31.1"),
            a: "mix".into(),
            b: "cam".into()
        }));
        let one = || vec![Flow::full(1, "", 20, 30, false)];
        let p = validate(&c, &[em("a", 7, one()), em("b", 7, one())]);
        assert!(p.contains(&Problem::Duplicate {
            addr: ip("239.21.7.1"),
            a: "a".into(),
            b: "b".into()
        }));
    }

    /// Les adresses d'un plan d'avant (suites par partie) et du même plan repris par flux.
    fn old_addrs(c: &Conv, id: u32, runs: &[Run]) -> Vec<(u8, Ipv4Addr)> {
        let mut next: BTreeMap<u8, u32> = BTreeMap::new();
        let mut v = Vec::new();
        for r in runs {
            let k = next.entry(family(r.part).unwrap()).or_insert(0);
            *k += r.gap;
            for _ in 0..r.count {
                *k += 1;
                v.push((r.part, c.address(id, r.part, *k).unwrap().a));
            }
        }
        v.sort();
        v
    }

    #[test]
    fn old_plans_keep_their_addresses() {
        let c = conv();
        let cases: Vec<Vec<Run>> = vec![
            vec![Run::new(20, 1), Run::new(30, 2), Run::new(40, 1)],
            vec![Run::new(20, 6), Run::new(30, 300), Run::new(40, 2)],
            vec![Run::new(30, 64), Run::new(31, 4)],
            vec![Run::new(22, 1), Run::new(30, 1)],
            vec![Run::new(20, 4), Run::new(30, 8), Run::new(40, 2), Run::new(43, 1)],
            vec![
                Run::new(20, 1),
                Run::new(30, 5),
                Run {
                    part: 20,
                    count: 2,
                    gap: 2,
                },
            ],
        ];
        for runs in cases {
            let names: BTreeMap<u32, String> = [(1, "PGM".to_string())].into_iter().collect();
            let (flows, extras) = from_runs(&runs, &names);
            let e = Emitter {
                id: 30,
                flows,
                extras,
                ..Emitter::default()
            };
            let mut now: Vec<(u8, Ipv4Addr)> = e
                .essences()
                .iter()
                .map(|x| (x.part, c.address(30, x.part, x.f).unwrap().a))
                .collect();
            now.sort();
            assert_eq!(now, old_addrs(&c, 30, &runs), "{runs:?}");
            assert_eq!(e.flows[0].name, "PGM");
        }
        // L'audio seul : des flux sans vidéo ; un audio impair : Audio 1 seul.
        let (f, x) = from_runs(&[Run::new(30, 3), Run::new(43, 1)], &BTreeMap::new());
        assert_eq!(
            f,
            vec![
                Flow {
                    n: 1,
                    audio: [Some(30), Some(30)],
                    ..Flow::default()
                },
                Flow {
                    n: 2,
                    audio: [Some(30), None],
                    ..Flow::default()
                }
            ]
        );
        assert_eq!(x, vec![Extra { part: 43, n: 1 }]);
    }
}
