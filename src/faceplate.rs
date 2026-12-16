//! Les façades des switchs : le catalogue des modèles connus (`catalog/switches.json`), leur
//! reconnaissance d'après ce que le switch dit de lui (`show version`, sysDescr…), et la façade
//! d'un switch : ses ports rangés comme sur l'appareil (blocs, rangées, ordre), ou, pour un modèle
//! inconnu, une façade bâtie d'après la liste de ses ports.
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const CATALOG: &str = include_str!("../catalog/switches.json");

#[derive(Deserialize)]
struct Catalog {
    models: Vec<Model>,
}

/// Un modèle du catalogue.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub part: String,
    /// Les textes qui le reconnaissent (dans le modèle lu, sysDescr…).
    #[serde(rename = "match")]
    pub matches: Vec<String>,
    pub source: String,
    pub ports_source: String,
    pub verified: Verified,
    /// Un pilote existe pour s'y connecter (aujourd'hui : NX-OS).
    #[serde(default)]
    pub driver: bool,
    #[serde(default)]
    pub note: String,
    pub blocks: Vec<BlockDef>,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verified {
    /// Nombre, type et noms des ports vérifiés à la source.
    pub ports: bool,
    /// Rangées et ordre vus sur une image de la façade.
    pub layout: bool,
}

/// Un bloc de ports du catalogue, dans l'ordre de la façade.
#[derive(Deserialize, Clone, Debug)]
pub struct BlockDef {
    #[serde(rename = "type")]
    pub kind: String,
    /// Le nom des interfaces : `{n}` le numéro, `{m}` le membre (à partir de 1), `{m0}` (à partir
    /// de 0) ; `*` au début : n'importe quel type (`Te1/1/1`, `xe-0/2/0`).
    pub name: String,
    pub from: u32,
    pub count: u32,
    pub rows: u32,
    /// col : 1 en haut, 2 en bas, 3 en haut… ; row : la rangée du haut d'abord.
    pub order: String,
    #[serde(default)]
    pub group: Option<u32>,
    #[serde(default)]
    pub uplink: bool,
    /// Un module : montré seulement s'il a des ports.
    #[serde(default)]
    pub optional: bool,
}

pub fn catalog() -> &'static [Model] {
    static C: OnceLock<Vec<Model>> = OnceLock::new();
    C.get_or_init(|| match serde_json::from_str::<Catalog>(CATALOG) {
        Ok(c) => c.models,
        Err(e) => {
            tracing::error!("ERROR catalog/switches.json: {e}");
            Vec::new()
        }
    })
}

/// Le modèle que décrivent ces textes (modèle lu, sysDescr, description LLDP…) : la plus longue
/// correspondance, qui ne soit pas suivie d'une lettre ou d'un chiffre (`93180YC-FX` n'est pas
/// `93180YC-FX3`).
pub fn identify(texts: &[&str]) -> Option<&'static Model> {
    let texts: Vec<String> = texts.iter().map(|t| t.to_ascii_uppercase()).collect();
    let mut best: Option<(&Model, usize)> = None;
    for m in catalog() {
        for k in &m.matches {
            let k = k.to_ascii_uppercase();
            let hit = texts.iter().any(|t| {
                t.match_indices(&k).any(|(i, _)| {
                    !t[i + k.len()..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric())
                })
            });
            if hit && best.is_none_or(|(_, l)| k.len() > l) {
                best = Some((m, k.len()));
            }
        }
    }
    best.map(|b| b.0)
}

/// La façade d'un switch, pour l'interface.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Faceplate {
    /// Le modèle du catalogue (absent : façade bâtie d'après les ports).
    pub model: Option<String>,
    /// Son identifiant dans le catalogue.
    pub id: String,
    pub vendor: String,
    pub part: String,
    /// La fiche du constructeur ; d'où viennent les ports.
    pub source: String,
    pub ports_source: String,
    /// Un pilote existe pour s'y connecter.
    pub driver: bool,
    pub verified: Option<Verified>,
    pub note: String,
    pub units: Vec<Unit>,
}

/// Une façade : un membre de pile, un module.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Unit {
    pub name: String,
    pub blocks: Vec<Block>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub kind: String,
    pub rows: u32,
    pub order: String,
    pub group: u32,
    pub uplink: bool,
    pub slots: Vec<Slot>,
}

/// Une cage : son numéro sur la façade, son interface, ses interfaces éclatées (`Eth1/49/1`…).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Slot {
    pub label: String,
    pub port: Option<String>,
    pub subs: Vec<String>,
}

/// Un nom d'interface comparable : le type en minuscules et abrégé (`Ethernet1/1` = `Eth1/1`,
/// `GigabitEthernet1/0/1` = `Gi1/0/1`), puis le reste.
fn canon(name: &str) -> (String, String) {
    let n = name.trim().to_ascii_lowercase();
    let cut = n
        .find(|c: char| !(c.is_ascii_alphabetic() || c == '-'))
        .unwrap_or(n.len());
    let (kind, rest) = n.split_at(cut);
    let kind = match kind {
        "ethernet" | "eth" => "eth",
        "gigabitethernet" | "gi" => "gi",
        "tengigabitethernet" | "te" => "te",
        "twentyfivegige" | "twe" => "twe",
        "fortygigabitethernet" | "fo" => "fo",
        "hundredgige" | "hu" => "hu",
        "port-channel" | "po" => "po",
        k => k,
    };
    (kind.to_string(), rest.to_string())
}

/// Le nom `tpl` avec ce membre et ce numéro.
fn expand(tpl: &str, m: u32, n: u32) -> String {
    tpl.replace("{m0}", &m.saturating_sub(1).to_string())
        .replace("{m}", &m.to_string())
        .replace("{n}", &n.to_string())
}

/// `port` est-il l'interface `want` (`*` : n'importe quel type) ; ou une interface éclatée de
/// `want` (`sub`).
fn same(want: &str, port: &str, sub: bool) -> bool {
    let (pk, pr) = canon(port);
    let (wk, wr) = match want.strip_prefix('*') {
        Some(r) => (pk.clone(), r.to_ascii_lowercase()),
        None => canon(want),
    };
    if pk != wk {
        return false;
    }
    if sub {
        pr.strip_prefix(&wr).is_some_and(|x| x.starts_with('/'))
    } else {
        pr == wr
    }
}

/// La façade d'un switch : celle du modèle reconnu, ses cages reliées aux interfaces ; les ports
/// qui n'y sont pas, à la fin, comme sur une façade bâtie. Sans modèle reconnu : bâtie d'après les
/// ports (`(nom, débit en b/s)`).
pub fn of(texts: &[&str], ports: &[(String, u64)]) -> Faceplate {
    match identify(texts) {
        Some(m) => from_model(m, ports),
        None => Faceplate {
            units: generic(ports),
            ..Faceplate::default()
        },
    }
}

/// La façade d'un modèle du catalogue.
pub fn from_model(m: &Model, ports: &[(String, u64)]) -> Faceplate {
    let names: Vec<&str> = ports.iter().map(|p| p.0.as_str()).collect();
    let stacked = m.blocks.iter().any(|b| b.name.contains("{m"));
    let unit = |mem: u32| -> Vec<Block> {
        m.blocks
            .iter()
            .map(|b| {
                let slots: Vec<Slot> = (b.from..b.from + b.count)
                    .map(|n| {
                        let want = expand(&b.name, mem, n);
                        let port = names.iter().find(|p| same(&want, p, false));
                        let mut subs: Vec<String> = names
                            .iter()
                            .filter(|p| same(&want, p, true))
                            .map(|p| p.to_string())
                            .collect();
                        let port = match port {
                            Some(p) => Some(p.to_string()),
                            None if subs.len() == 1 => subs.pop(),
                            None => None,
                        };
                        Slot {
                            label: n.to_string(),
                            port,
                            subs,
                        }
                    })
                    .collect();
                Block {
                    kind: b.kind.clone(),
                    rows: b.rows.max(1),
                    order: b.order.clone(),
                    group: b.group.unwrap_or(b.count),
                    uplink: b.uplink,
                    slots,
                }
            })
            .zip(&m.blocks)
            .filter(|(blk, def)| !def.optional || blk.slots.iter().any(|s| s.port.is_some() || !s.subs.is_empty()))
            .map(|(blk, _)| blk)
            .collect()
    };
    let used = |blocks: &[Block]| blocks.iter().any(|b| b.slots.iter().any(|s| s.port.is_some() || !s.subs.is_empty()));
    let mut units: Vec<Unit> = if stacked {
        let found: Vec<Unit> = (1..=16)
            .map(|k| Unit {
                name: k.to_string(),
                blocks: unit(k),
            })
            .filter(|u| used(&u.blocks))
            .collect();
        if found.is_empty() {
            vec![Unit {
                name: "1".into(),
                blocks: unit(1),
            }]
        } else {
            found
        }
    } else {
        vec![Unit {
            name: String::new(),
            blocks: unit(1),
        }]
    };
    // Les ports que le modèle ne place pas.
    let placed: Vec<&String> = units
        .iter()
        .flat_map(|u| &u.blocks)
        .flat_map(|b| &b.slots)
        .flat_map(|s| s.port.iter().chain(&s.subs))
        .collect();
    let rest: Vec<(String, u64)> = ports
        .iter()
        .filter(|p| !placed.contains(&&p.0))
        .cloned()
        .collect();
    units.extend(generic(&rest));
    Faceplate {
        model: Some(m.model.clone()),
        id: m.id.clone(),
        vendor: m.vendor.clone(),
        part: m.part.clone(),
        source: m.source.clone(),
        ports_source: m.ports_source.clone(),
        driver: m.driver,
        verified: Some(m.verified),
        note: m.note.clone(),
        units,
    }
}

/// Le dernier numéro d'un nom (`Eth1/49` → 49) et ce qui le précède (`Eth1/`).
fn split_last(name: &str) -> Option<(&str, u32)> {
    let cut = name.rfind(|c: char| !c.is_ascii_digit())? + 1;
    Some((&name[..cut], name[cut..].parse().ok()?))
}

/// Une façade bâtie d'après les ports : une par module (`Eth1/`, `Eth2/`), les interfaces éclatées
/// (`Eth1/49/1`) dans leur cage, un bloc par débit (jusqu'à 25G, au-delà), deux rangées.
pub fn generic(ports: &[(String, u64)]) -> Vec<Unit> {
    // (module, n°) → (port, éclatées, débit).
    type Cage = (Option<String>, Vec<String>, u64);
    let mut mods: Vec<(String, Vec<(u32, Cage)>)> = Vec::new();
    let mut put = |module: &str, n: u32, port: Option<&str>, sub: Option<&str>, speed: u64| {
        let i = match mods.iter().position(|m| m.0 == module) {
            Some(i) => i,
            None => {
                mods.push((module.to_string(), Vec::new()));
                mods.len() - 1
            }
        };
        let cages = &mut mods[i].1;
        let k = match cages.iter().position(|c| c.0 == n) {
            Some(k) => k,
            None => {
                cages.push((n, (None, Vec::new(), 0)));
                cages.len() - 1
            }
        };
        let c = &mut cages[k].1;
        if let Some(p) = port {
            c.0 = Some(p.to_string());
        }
        if let Some(s) = sub {
            c.1.push(s.to_string());
        }
        c.2 = c.2.max(speed);
    };
    let names: Vec<&str> = ports.iter().map(|p| p.0.as_str()).collect();
    for (name, speed) in ports {
        let Some((head, n)) = split_last(name) else { continue };
        // Une interface éclatée : son parent (`Eth1/49`) a la forme d'un port d'un autre module.
        let parent = head.strip_suffix('/');
        let broken = parent.and_then(split_last).filter(|(ph, _)| {
            names.iter().any(|x| split_last(x).is_some_and(|(h, _)| h == *ph))
                && head.matches('/').count() >= 2
        });
        match broken {
            Some((ph, pn)) if n <= 8 && !names.contains(&parent.unwrap_or("")) => put(ph, pn, None, Some(name), *speed),
            _ => put(head, n, Some(name), None, *speed),
        }
    }
    let mut units = Vec::new();
    for (module, mut cages) in mods {
        cages.sort_by_key(|c| c.0);
        let mut blocks: Vec<Block> = Vec::new();
        let mut last_big: Option<bool> = None;
        for (n, (port, mut subs, speed)) in cages {
            let big = speed >= 40_000_000_000;
            if last_big != Some(big) {
                blocks.push(Block {
                    kind: String::new(),
                    rows: 2,
                    order: "col".into(),
                    group: 0,
                    uplink: big,
                    slots: Vec::new(),
                });
                last_big = Some(big);
            }
            let port = match port {
                Some(p) => Some(p),
                None if subs.len() == 1 => subs.pop(),
                None => None,
            };
            blocks.last_mut().unwrap().slots.push(Slot {
                label: n.to_string(),
                port,
                subs,
            });
        }
        for b in &mut blocks {
            let k = b.slots.len() as u32;
            b.rows = if k > 4 { 2 } else { 1 };
            b.group = if b.uplink { k } else { 12 };
        }
        units.push(Unit {
            name: module.trim_end_matches('/').to_string(),
            blocks,
        });
    }
    units
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(names: &[&str], speed: u64) -> Vec<(String, u64)> {
        names.iter().map(|n| (n.to_string(), speed)).collect()
    }

    fn eth(from: u32, to: u32, speed: u64) -> Vec<(String, u64)> {
        (from..=to).map(|n| (format!("Eth1/{n}"), speed)).collect()
    }

    #[test]
    fn the_catalog_reads() {
        let c = catalog();
        assert!(c.len() >= 15, "{}", c.len());
        for m in c {
            assert!(!m.matches.is_empty() && !m.blocks.is_empty() && m.source.starts_with("https://"), "{}", m.id);
            for b in &m.blocks {
                assert!(b.rows >= 1 && b.count >= 1 && (b.order == "col" || b.order == "row"), "{}", m.id);
            }
        }
        let ids: std::collections::BTreeSet<&str> = c.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), c.len());
    }

    #[test]
    fn models_are_recognised() {
        let id = |t: &[&str]| identify(t).map(|m| m.id.as_str());
        assert_eq!(id(&["Nexus 93180YC-FX3"]), Some("cisco-n9k-c93180yc-fx3"));
        assert_eq!(id(&["Nexus9000 C93180YC-FX Chassis"]), Some("cisco-n9k-c93180yc-fx"));
        assert_eq!(id(&["Nexus 9336C-FX2"]), Some("cisco-n9k-c9336c-fx2"));
        assert_eq!(id(&["Nexus9000 C93240YC-FX2 Chassis"]), Some("cisco-n9k-c93240yc-fx2"));
        assert_eq!(id(&["", "M4250-40G8XF-PoE+ 40x1G PoE+ 960W and 8xSFP+ Managed Switch, 13.0.4.26"]), Some("netgear-m4250-40g8xf-poe-plus"));
        assert_eq!(id(&["GSM4248UX"]), Some("netgear-m4250-40g8xf-poe-plus-plus"));
        assert_eq!(id(&["Aruba JL659A 6300M 48SR5 CL6 PoE 4SFP56 Swch FL.10.13"]), Some("aruba-cx-6300m-jl659a"));
        assert_eq!(id(&["Arista Networks EOS version 4.30 running on an Arista DCS-7050SX3-48YC8"]), Some("arista-dcs-7050sx3-48yc8"));
        assert_eq!(id(&["Cisco IOS XE, C9300-48P"]), Some("cisco-c9300-48p"));
        // Un modèle voisin non catalogué n'en prend pas un autre.
        assert_eq!(id(&["C9300-48PXG"]), None);
        assert_eq!(id(&["Nexus 93180YC-FX3S"]), None);
        assert_eq!(id(&["", "something else"]), None);
    }

    #[test]
    fn a_nexus_maps_its_ports() {
        let mut p = eth(1, 48, 25_000_000_000);
        p.extend(eth(49, 54, 100_000_000_000));
        // Eth1/50 éclaté en 4 × 25G.
        p.retain(|x| x.0 != "Eth1/50");
        p.extend(ports(&["Eth1/50/1", "Eth1/50/2", "Eth1/50/3", "Eth1/50/4"], 25_000_000_000));
        let f = of(&["Nexus 93180YC-FX3"], &p);
        assert_eq!(f.model.as_deref(), Some("Nexus 93180YC-FX3"));
        assert_eq!(f.verified, Some(Verified { ports: true, layout: true }));
        assert_eq!(f.units.len(), 1, "{:?}", f.units.iter().map(|u| &u.name).collect::<Vec<_>>());
        let b = &f.units[0].blocks;
        assert_eq!((b.len(), b[0].slots.len(), b[0].group, b[1].slots.len(), b[1].uplink), (2, 48, 16, 6, true));
        assert_eq!(b[0].slots[0].port.as_deref(), Some("Eth1/1"));
        let s50 = &b[1].slots[1];
        assert_eq!((s50.label.as_str(), s50.port.as_deref(), s50.subs.len()), ("50", None, 4));
    }

    #[test]
    fn a_nexus_on_three_rows() {
        let mut p = eth(1, 48, 25_000_000_000);
        p.extend(eth(49, 60, 100_000_000_000));
        let f = of(&["Nexus 93240YC-FX2"], &p);
        let b = &f.units[0].blocks;
        assert_eq!(f.verified, Some(Verified { ports: true, layout: true }));
        assert_eq!((b.len(), b[0].rows, b[0].order.as_str(), b[0].slots.len(), b[0].group), (2, 3, "col", 48, 24));
        assert_eq!((b[1].rows, b[1].slots.len(), b[1].uplink), (3, 12, true));
        assert_eq!(b[0].slots[2].port.as_deref(), Some("Eth1/3"));
        assert_eq!(b[1].slots[11].port.as_deref(), Some("Eth1/60"));
    }

    #[test]
    fn other_vendors_map_their_names() {
        // Catalyst en pile : deux membres, un module réseau sur le premier.
        let mut p: Vec<(String, u64)> = (1..=48).map(|n| (format!("GigabitEthernet1/0/{n}"), 1_000_000_000)).collect();
        p.extend((1..=48).map(|n| (format!("Gi2/0/{n}"), 1_000_000_000)));
        p.extend((1..=8).map(|n| (format!("TenGigabitEthernet1/1/{n}"), 10_000_000_000)));
        let f = of(&["C9300-48P"], &p);
        assert_eq!(f.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(f.units[0].blocks.len(), 2);
        assert_eq!(f.units[1].blocks.len(), 1, "le module absent n'est pas dessiné");
        assert_eq!(f.units[1].blocks[0].slots[47].port.as_deref(), Some("Gi2/0/48"));
        assert_eq!(f.units[0].blocks[1].slots[7].port.as_deref(), Some("TenGigabitEthernet1/1/8"));
        // Juniper : à partir de 0, le type d'une cage d'uplink change avec le module.
        let mut p: Vec<(String, u64)> = (0..48).map(|n| (format!("ge-0/0/{n}"), 1_000_000_000)).collect();
        p.extend(ports(&["xe-0/1/0", "ge-0/1/1"], 10_000_000_000));
        let f = of(&["EX2300-48T"], &p);
        let b = &f.units[0].blocks;
        assert_eq!((b[0].slots[0].label.as_str(), b[0].slots[0].port.as_deref()), ("0", Some("ge-0/0/0")));
        assert_eq!((b[1].slots[0].port.as_deref(), b[1].slots[1].port.as_deref(), b[1].slots[2].port.as_deref()), (Some("xe-0/1/0"), Some("ge-0/1/1"), None));
        // Arista : les QSFP28 au milieu, leurs interfaces en /1.
        let mut p: Vec<(String, u64)> = (1..=48).map(|n| (format!("Ethernet{n}"), 25_000_000_000)).collect();
        p.extend((49..=56).map(|n| (format!("Ethernet{n}/1"), 100_000_000_000)));
        let f = of(&["DCS-7050SX3-48YC8"], &p);
        let b = &f.units[0].blocks;
        assert_eq!((b[0].slots[23].label.as_str(), b[1].slots[0].port.as_deref(), b[2].slots[0].label.as_str()), ("24", Some("Ethernet49/1"), "25"));
        assert_eq!(f.units.len(), 1);
        // Aruba CX : membre/1/port.
        let p: Vec<(String, u64)> = (1..=52).map(|n| (format!("1/1/{n}"), 1_000_000_000)).collect();
        let f = of(&["JL659A"], &p);
        assert_eq!(f.units[0].blocks[1].slots[3].port.as_deref(), Some("1/1/52"));
    }

    /// Les façades de la maquette (docs/maquettes/capture-reseau.mjs) : une Netgear M4250 et une
    /// Aruba CX 6300M, des marques que la démo ne simule pas. `MAQUETTE_FACES` : le fichier écrit.
    #[test]
    #[ignore]
    fn mockup_faceplates() {
        let Ok(out) = std::env::var("MAQUETTE_FACES") else { return };
        let ng: Vec<(String, u64)> = (1..=48).map(|n| (format!("0/{n}"), if n > 40 { 10_000_000_000 } else { 1_000_000_000 })).collect();
        let ar: Vec<(String, u64)> = (1..=52).map(|n| (format!("1/1/{n}"), if n > 48 { 50_000_000_000 } else { 1_000_000_000 })).collect();
        let v = serde_json::json!({ "netgear": of(&["GSM4248PX"], &ng), "aruba": of(&["JL659A"], &ar) });
        std::fs::write(out, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }

    #[test]
    fn unknown_models_get_a_built_faceplate() {
        let mut p = eth(1, 24, 10_000_000_000);
        p.extend(eth(25, 26, 100_000_000_000));
        p.extend(ports(&["Eth1/27/1", "Eth1/27/2"], 25_000_000_000));
        p.extend(ports(&["Eth2/1", "Eth2/2", "Eth2/3"], 10_000_000_000));
        let f = of(&["Mystery 9000"], &p);
        assert_eq!(f.model, None);
        let names: Vec<&str> = f.units.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["Eth1", "Eth2"]);
        let b = &f.units[0].blocks;
        assert_eq!(b.iter().map(|b| b.slots.len()).collect::<Vec<_>>(), [24, 2, 1]);
        assert_eq!((b[0].rows, b[0].group, b[1].uplink), (2, 12, true));
        assert_eq!((b[2].slots[0].label.as_str(), b[2].slots[0].subs.len()), ("27", 2));
        assert_eq!(f.units[1].blocks[0].rows, 1);
        // Un modèle connu : les ports qu'il ne place pas sont ajoutés comme sur une façade bâtie.
        let mut p = eth(1, 54, 25_000_000_000);
        p.extend(ports(&["Eth2/1"], 10_000_000_000));
        let f = of(&["Nexus 93180YC-FX3"], &p);
        assert_eq!(f.units.len(), 2);
        assert_eq!(f.units[1].name, "Eth2");
    }
}
