//! Le mode démo (`STRATA_NETWORK_DEMO=1`) : une régie simulée — ses équipements, quatre plages
//! (10.0.0.0/24, 10.0.1.0/24, 192.168.10.0/24, 192.168.20.0/24), deux spines, deux leaves et un
//! switch de gestion Nexus qui répondent aux mêmes commandes NX-OS (`| json`) qu'un vrai switch,
//! lues par les mêmes parseurs.
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    net::Ipv4Addr,
    sync::Mutex,
    time::Instant,
};

use crate::{
    inventory::{Addr, Device, Inventory, Mode, Seen},
    multicast::{self, Run},
    ports::OpenPort,
    names::{Found, Src},
    scan::NetInfo,
    switches::{now_ms, Role, Side, SwitchDef},
};

#[derive(Clone, Copy, PartialEq)]
enum St {
    /// En ligne, enregistré.
    On,
    /// Hors ligne depuis deux heures.
    Off,
    /// Déclaré à la main, jamais vu.
    Never,
    /// Vu, jamais enregistré.
    New,
}

/// Une adresse des flux envoyés du Core saisie à la main : (ID, norme, F, A, B).
const MANUAL: (u32, u8, u32, &str, &str) = (1, 30, 4, "239.31.1.200", "239.32.1.200");

/// Les flux envoyés du Core simulé.
const CORE_SENDERS: [&str; 4] = ["PGM", "Clean", "Retour", "Multiview"];

/// Les flux nommés du plan de démonstration.
fn names_of(device: &str) -> BTreeMap<u32, String> {
    let v: &[&str] = match device {
        "Mélangeur" => &["PGM", "PVW", "Clean", "Aux 1", "Aux 2", "Multiviewer", "Retour", "ISO"],
        "CAM 1 Plateau" => &["Plateau large"],
        _ => &[],
    };
    (1..).zip(v.iter().map(|x| x.to_string())).collect()
}

struct D {
    name: &'static str,
    kind: &'static str,
    /// La MAC de son port en 10.0.0 ; 192.168.10 : +1, 192.168.20 : +2, 10.0.1 : +3.
    mac: &'static str,
    host: u8,
    id: u32,
    runs: &'static [(u8, u32)],
    nets: &'static str,
    st: St,
}

const DEVICES: &[D] = &[
    D {
        name: "Strata strata-01",
        kind: "srv",
        mac: "3c:ec:ef:10:22:01",
        host: 10,
        id: 1,
        runs: &[(20, 4), (30, 8), (40, 2)],
        nets: "gpab",
        st: St::On,
    },
    D {
        name: "Spine A",
        kind: "sw",
        mac: "00:3a:9c:21:00:01",
        host: 2,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Spine B",
        kind: "sw",
        mac: "00:3a:9c:21:00:02",
        host: 3,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Leaf A1",
        kind: "sw",
        mac: "00:3a:9c:21:01:01",
        host: 4,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Leaf B1",
        kind: "sw",
        mac: "00:3a:9c:21:01:02",
        host: 5,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Gestion",
        kind: "sw",
        mac: "00:3a:9c:21:02:01",
        host: 1,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Grandmaster PTP",
        kind: "clk",
        mac: "ec:46:70:00:1a:2b",
        host: 6,
        id: 0,
        runs: &[],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "CAM 1 Plateau",
        kind: "cam",
        mac: "08:00:46:a1:01:11",
        host: 31,
        id: 23,
        runs: &[(20, 1), (30, 2), (40, 1)],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "CAM 2 Plateau",
        kind: "cam",
        mac: "08:00:46:a1:01:21",
        host: 32,
        id: 24,
        runs: &[(20, 1), (30, 2), (40, 1)],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "CAM 3 Plateau",
        kind: "cam",
        mac: "08:00:46:a1:01:31",
        host: 33,
        id: 25,
        runs: &[(20, 1), (30, 2), (40, 1)],
        nets: "gab",
        st: St::Off,
    },
    D {
        name: "Mélangeur",
        kind: "mix",
        mac: "00:0f:9b:44:10:02",
        host: 40,
        id: 30,
        runs: &[(20, 8), (30, 16), (40, 2)],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "Console son",
        kind: "aud",
        mac: "00:0b:72:30:aa:10",
        host: 50,
        id: 40,
        runs: &[(30, 64), (31, 4)],
        nets: "gpab",
        st: St::On,
    },
    D {
        name: "Stagebox 1",
        kind: "aud",
        mac: "00:1d:c1:0a:33:21",
        host: 51,
        id: 41,
        runs: &[(30, 8)],
        nets: "ga",
        st: St::On,
    },
    D {
        name: "Multiviewer",
        kind: "mon",
        mac: "00:0b:72:30:bb:02",
        host: 60,
        id: 50,
        runs: &[],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "Intercom",
        kind: "aud",
        mac: "00:21:7e:10:20:30",
        host: 70,
        id: 60,
        runs: &[(30, 16)],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "",
        kind: "q",
        mac: "08:00:46:a1:01:91",
        host: 118,
        id: 0,
        runs: &[],
        nets: "gab",
        st: St::New,
    },
    D {
        name: "",
        kind: "q",
        mac: "7c:2e:0d:11:4e:02",
        host: 121,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::New,
    },
    D {
        name: "",
        kind: "q",
        mac: "00:02:c5:aa:12:aa",
        host: 124,
        id: 0,
        runs: &[],
        nets: "ga",
        st: St::New,
    },
    D {
        name: "Encodeur Lyon",
        kind: "srv",
        mac: "00:1c:ea:20:10:09",
        host: 80,
        id: 70,
        runs: &[(22, 1), (30, 2)],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "Graphics 1",
        kind: "srv",
        mac: "3c:ec:ef:10:22:07",
        host: 11,
        id: 2,
        runs: &[(20, 2), (30, 4)],
        nets: "gab",
        st: St::On,
    },
    D {
        name: "Retour antenne",
        kind: "mon",
        mac: "00:0c:17:40:22:01",
        host: 90,
        id: 80,
        runs: &[],
        nets: "gab",
        st: St::Off,
    },
    D {
        name: "Frame sync",
        kind: "srv",
        mac: "00:02:c5:19:00:44",
        host: 95,
        id: 85,
        runs: &[],
        nets: "g",
        st: St::Off,
    },
    D {
        name: "CAM 4 Plateau",
        kind: "cam",
        mac: "",
        host: 34,
        id: 26,
        runs: &[],
        nets: "gab",
        st: St::Never,
    },
    D {
        name: "Poste réalisateur",
        kind: "pc",
        mac: "18:66:da:31:02:10",
        host: 150,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Poste son",
        kind: "pc",
        mac: "a4:83:e7:10:33:02",
        host: 151,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Stockage MAM",
        kind: "nas",
        mac: "00:11:32:aa:20:01",
        host: 200,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Wi-Fi régie",
        kind: "ap",
        mac: "74:83:c2:10:44:01",
        host: 210,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::On,
    },
    D {
        name: "Imprimante",
        kind: "prt",
        mac: "",
        host: 220,
        id: 0,
        runs: &[],
        nets: "g",
        st: St::Never,
    },
];

/// Enregistrés sans nom saisi : leur nom vient du réseau.
const UNNAMED: [&str; 4] = [
    "Grandmaster PTP",
    "Poste réalisateur",
    "Stockage MAM",
    "Wi-Fi régie",
];

/// Ce que le réseau simulé répond (adresse de gestion, source, nom) : DNS inverse, mDNS, NetBIOS.
/// Le sysName LLDP vient des switchs simulés (`LLDP_NAMES`).
const FOUND: &[(u8, Src, &str)] = &[
    (6, Src::Dns, "gm-ptp.regie.lan"),
    (31, Src::Dns, "cam1-plateau.regie.lan"),
    (118, Src::Mdns, "HDC-3500-4F2A.local"),
    (121, Src::Dns, "videohub-12g.regie.lan"),
    (121, Src::Mdns, "Blackmagic-Videohub.local"),
    (150, Src::Netbios, "REAL-PC01"),
    (151, Src::Mdns, "MacBook-Son.local"),
    (200, Src::Dns, "mam-01.regie.lan"),
];

/// Les sysName LLDP des équipements, vus par le switch de gestion : (adresse, nom).
const LLDP_NAMES: &[(u8, &str)] = &[(210, "AP-REGIE-01"), (124, "570IPG-X19")];

/// Les baux vus par le snooping DHCP du switch de gestion (adresses).
const LEASES: &[u8] = &[121, 124];

/// L'encodeur est vu en 192.168.10 sur l'adresse de CAM 1 : un conflit.
const ENCODER_A: &str = "192.168.10.31";

/// Les réseaux simulés : 10.0.0 (G), 10.0.1 (P), 192.168.10 (A, le réseau multicast A), 192.168.20
/// (B). Ce sont des plages comme les autres pour Network ; la démo s'en sert pour câbler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum N {
    G,
    P,
    A,
    B,
}

impl N {
    const ALL: [N; 4] = [N::G, N::P, N::A, N::B];

    fn key(self) -> char {
        match self {
            N::G => 'g',
            N::P => 'p',
            N::A => 'a',
            N::B => 'b',
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            N::G => "10.0.0",
            N::P => "10.0.1",
            N::A => "192.168.10",
            N::B => "192.168.20",
        }
    }

    /// L'écart de la MAC du port sur ce réseau.
    fn off(self) -> u64 {
        match self {
            N::G => 0,
            N::A => 1,
            N::B => 2,
            N::P => 3,
        }
    }

    fn side(self) -> Side {
        match self {
            N::A => Side::A,
            N::B => Side::B,
            _ => Side::Other,
        }
    }
}

/// Un port d'un équipement simulé : son réseau, son adresse (dernier octet), l'écart de sa MAC.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Port {
    net: N,
    host: u8,
    off: u64,
}

/// Les adresses en plus : (équipement, réseau, dernier octet, écart de MAC). Le mélangeur a un
/// 2e port de gestion ; le stockage, une 2e IP sur le même port.
const EXTRA: &[(&str, N, u8, u64)] = &[("Mélangeur", N::G, 41, 4), ("Stockage MAM", N::G, 201, 0)];

fn mac_plus(mac: &str, k: u64) -> String {
    let v = u64::from_str_radix(&mac.replace(':', ""), 16).unwrap_or(0) + k;
    let h = format!("{v:012x}");
    (0..6)
        .map(|i| &h[i * 2..i * 2 + 2])
        .collect::<Vec<_>>()
        .join(":")
}

fn dotted(mac: &str) -> String {
    let h = mac.replace(':', "");
    format!("{}.{}.{}", &h[0..4], &h[4..8], &h[8..12])
}

impl D {
    /// Ses ports : un par réseau, puis les adresses en plus.
    fn ports(&self) -> Vec<Port> {
        let mut v: Vec<Port> = N::ALL
            .into_iter()
            .filter(|n| self.nets.contains(n.key()))
            .map(|net| Port {
                net,
                host: self.host,
                off: net.off(),
            })
            .collect();
        for &(name, net, host, off) in EXTRA {
            if name == self.name {
                v.push(Port { net, host, off });
            }
        }
        v
    }

    /// Ses ports branchés : une MAC, un port (une 2e IP sur le même port n'en est pas un).
    fn plugs(&self) -> Vec<Port> {
        let mut v: Vec<Port> = Vec::new();
        for p in self.ports() {
            if !v.iter().any(|x| x.off == p.off) {
                v.push(p);
            }
        }
        v
    }

    fn main(&self, net: N) -> Port {
        Port {
            net,
            host: self.host,
            off: net.off(),
        }
    }

    fn mac(&self, p: Port) -> String {
        if self.mac.is_empty() {
            return String::new();
        }
        mac_plus(self.mac, p.off)
    }

    fn ip(&self, p: Port) -> String {
        if self.name == "Encodeur Lyon" && p.net == N::A {
            return ENCODER_A.into();
        }
        format!("{}.{}", p.net.prefix(), p.host)
    }

    /// L'adresse de son port principal sur ce réseau.
    fn ip_on(&self, net: N) -> String {
        self.ip(self.main(net))
    }

    fn online(&self) -> bool {
        matches!(self.st, St::On | St::New)
    }

    /// Son plan, en flux (décrit en suites par partie, comme avant 0.5.0), l'ANC toujours là.
    fn plan(&self) -> (Vec<multicast::Flow>, Vec<multicast::Extra>) {
        let runs: Vec<Run> = self
            .runs
            .iter()
            .map(|&(part, count)| Run::new(part, count))
            .collect();
        let (mcast, extras) = multicast::from_runs(&runs, &names_of(self.name));
        let mut d = Device {
            mcast,
            extras,
            ..Device::default()
        };
        d.anc_always();
        (d.mcast, d.extras)
    }

    fn emitter(&self) -> multicast::Emitter {
        let (flows, extras) = self.plan();
        multicast::Emitter {
            key: self.name.into(),
            name: self.name.into(),
            id: self.id,
            flows,
            extras,
        }
    }

    /// Ses ports ouverts simulés, selon son genre : (port, service, page web).
    fn open_ports(&self) -> &'static [(u16, &'static str, Option<&'static str>)] {
        match self.kind {
            "srv" => &[(22, "SSH", None), (80, "HTTP", Some("http")), (443, "HTTPS", Some("https")), (3211, "NMOS", None)],
            "sw" => &[(22, "SSH", None), (443, "HTTPS", Some("https"))],
            "clk" => &[(22, "SSH", None), (80, "HTTP", Some("http"))],
            "cam" => &[(80, "HTTP", Some("http")), (443, "HTTPS", Some("https")), (554, "RTSP", None), (3211, "NMOS", None)],
            "mix" => &[(22, "SSH", None), (443, "HTTPS", Some("https")), (3211, "NMOS", None), (8080, "HTTP", Some("http")), (9990, "", None)],
            "mon" => &[(23, "Telnet", None), (3211, "NMOS", None)],
            "aud" => &[(80, "HTTP", Some("http")), (3211, "NMOS", None)],
            "nas" => &[(22, "SSH", None), (80, "HTTP", Some("http")), (443, "HTTPS", Some("https")), (5000, "", None)],
            "ap" => &[(22, "SSH", None), (443, "HTTPS", Some("https"))],
            "prt" => &[(80, "HTTP", Some("http")), (443, "HTTPS", Some("https"))],
            _ => &[],
        }
    }
}

/// Un port d'un switch simulé : ce qui y est branché.
#[derive(Clone)]
enum Plug {
    /// Un port d'un équipement (son indice).
    Dev(usize, Port),
    /// Un autre switch : (son nom LLDP, son port, son adresse de gestion).
    Sw(&'static str, String, &'static str),
    None,
}

struct Sw {
    id: &'static str,
    name: &'static str,
    hostname: &'static str,
    host: &'static str,
    net: N,
    role: Role,
    model: &'static str,
    /// Le nombre de ports, ceux de 100G à partir de `big`.
    ports: u32,
    big: u32,
    small_speed: u64,
    plugs: Vec<Plug>,
}

pub struct World {
    start: Instant,
    switches: Vec<Sw>,
    /// Les ports coupés à la main : (switch, port).
    shut: Mutex<HashMap<(String, String), bool>>,
    /// Les groupes vus sur A et B : (adresse, débit, port d'origine de l'émetteur, ses abonnés).
    groups: BTreeMap<N, Vec<Group>>,
}

/// Un groupe simulé : adresse, débit, port de l'émetteur, ses abonnés.
type Group = (Ipv4Addr, u64, usize, Vec<usize>);

fn group_rate(part: u8) -> u64 {
    match part {
        20 => 2_600_000_000,
        22 => 400_000_000,
        30 | 31 => 3_000_000,
        _ => 1_000_000,
    }
}

impl World {
    pub fn new() -> World {
        let idx = |name: &str| DEVICES.iter().position(|d| d.name == name).unwrap();
        let mut switches = Vec::new();
        for (net, side, spine_id, leaf_id) in [
            (N::A, "A", "spine-a", "leaf-a1"),
            (N::B, "B", "spine-b", "leaf-b1"),
        ] {
            let mut leaf = vec![Plug::None; if side == "A" { 54 } else { 60 }];
            let mut k = 0;
            for (i, d) in DEVICES.iter().enumerate() {
                if d.kind == "clk"
                    || d.kind == "sw"
                    || !d.nets.contains(net.key())
                    || d.st == St::Never
                {
                    continue;
                }
                leaf[k] = Plug::Dev(i, d.main(net));
                k += 1;
            }
            let spine_name: &'static str = if side == "A" { "SPINE-A" } else { "SPINE-B" };
            let leaf_name: &'static str = if side == "A" { "LEAF-A1" } else { "LEAF-B1" };
            let spine_ip = if side == "A" { "10.0.0.2" } else { "10.0.0.3" };
            let leaf_ip = if side == "A" { "10.0.0.4" } else { "10.0.0.5" };
            leaf[48] = Plug::Sw(spine_name, "Eth1/1".into(), spine_ip);
            leaf[49] = Plug::Sw(spine_name, "Eth1/2".into(), spine_ip);
            let mut spine = vec![Plug::None; 36];
            spine[0] = Plug::Sw(leaf_name, "Eth1/49".into(), leaf_ip);
            spine[1] = Plug::Sw(leaf_name, "Eth1/50".into(), leaf_ip);
            spine[2] = Plug::Dev(
                idx("Grandmaster PTP"),
                DEVICES[idx("Grandmaster PTP")].main(net),
            );
            switches.push(Sw {
                id: spine_id,
                name: if side == "A" { "Spine A" } else { "Spine B" },
                hostname: spine_name,
                host: spine_ip,
                net,
                role: Role::Spine,
                model: "C9336C-FX2",
                ports: 36,
                big: 1,
                small_speed: 100_000_000_000,
                plugs: spine,
            });
            switches.push(Sw {
                id: leaf_id,
                name: if side == "A" { "Leaf A1" } else { "Leaf B1" },
                hostname: leaf_name,
                host: leaf_ip,
                net,
                role: Role::Leaf,
                // Le Leaf B1 : un 93240YC-FX2, ses 48 ports sur trois rangées.
                model: if side == "A" { "C93180YC-FX3" } else { "C93240YC-FX2" },
                ports: if side == "A" { 54 } else { 60 },
                big: 49,
                small_speed: 25_000_000_000,
                plugs: leaf,
            });
        }
        // La gestion : les ports en 10.0.0 et 10.0.1 de chacun, les mgmt0 des switchs.
        let mut mgmt = vec![Plug::None; 54];
        let mut k = 0;
        for (i, d) in DEVICES.iter().enumerate() {
            if d.st == St::Never || d.name == "Gestion" {
                continue;
            }
            let sw = match d.name {
                "Spine A" => Some(Plug::Sw("SPINE-A", "mgmt0".into(), "10.0.0.2")),
                "Spine B" => Some(Plug::Sw("SPINE-B", "mgmt0".into(), "10.0.0.3")),
                "Leaf A1" => Some(Plug::Sw("LEAF-A1", "mgmt0".into(), "10.0.0.4")),
                "Leaf B1" => Some(Plug::Sw("LEAF-B1", "mgmt0".into(), "10.0.0.5")),
                _ => None,
            };
            if let Some(p) = sw {
                mgmt[k] = p;
                k += 1;
                continue;
            }
            for p in d.plugs() {
                if matches!(p.net, N::G | N::P) {
                    mgmt[k] = Plug::Dev(i, p);
                    k += 1;
                }
            }
        }
        switches.push(Sw {
            id: "gestion",
            name: "Gestion",
            hostname: "MGMT-1",
            host: "10.0.0.1",
            net: N::G,
            role: Role::Access,
            model: "C9348GC-FXP",
            ports: 54,
            big: 49,
            small_speed: 1_000_000_000,
            plugs: mgmt,
        });
        // Les groupes : chaque flux des émetteurs en ligne ; leurs abonnés.
        let conv = multicast::Conv::default();
        let mut groups: BTreeMap<N, Vec<Group>> = BTreeMap::new();
        let sub = |names: &[&str]| -> Vec<usize> { names.iter().map(|n| idx(n)).collect() };
        for net in [N::A, N::B] {
            let mut g = Vec::new();
            for (i, d) in DEVICES.iter().enumerate() {
                if !d.online()
                    || d.id == 0
                    || !d.nets.contains(net.key())
                    || d.name == "Encodeur Lyon"
                {
                    continue;
                }
                for fl in d.emitter().essences() {
                    let Ok(a) = conv.address(d.id, fl.part, fl.f) else {
                        continue;
                    };
                    let ip = if net == N::A { a.a } else { a.b };
                    let fam = multicast::family(fl.part).unwrap_or(0);
                    let subs = match (d.kind, fam, fl.f) {
                        ("cam", 2, _) => sub(&["Strata strata-01", "Mélangeur", "Multiviewer"]),
                        ("cam", 3, _) => sub(&["Strata strata-01", "Console son"]),
                        ("mix", 2, n) if n <= 3 => sub(&["Strata strata-01", "Multiviewer"]),
                        ("mix", 2, _) => sub(&["Strata strata-01"]),
                        ("mix", 3, n) if n <= 64 => sub(&["Console son"]),
                        ("srv", 2, 1) => sub(&["Mélangeur", "Multiviewer"]),
                        ("srv", 2, _) => sub(&["Mélangeur"]),
                        ("aud", 3, n) if n <= 16 => {
                            sub(&["Strata strata-01", "Mélangeur", "Intercom"])
                        }
                        ("aud", 3, _) => sub(&["Mélangeur"]),
                        (_, 4, _) => sub(&["Strata strata-01"]),
                        _ => sub(&["Strata strata-01"]),
                    };
                    // Une adresse du Core saisie à la main.
                    let ip = match MANUAL {
                        (id, part, f, a, b) if d.id == id && fl.part == part && fl.f == f => {
                            if net == N::A { a } else { b }.parse().unwrap()
                        }
                        _ => ip,
                    };
                    g.push((ip, group_rate(fl.part), i, subs));
                }
            }
            // Les deux flux de l'encodeur, hors convention.
            let enc = idx("Encodeur Lyon");
            let (v, s) = if net == N::A {
                ("239.10.2.1", "239.10.2.2")
            } else {
                ("239.11.2.1", "239.11.2.2")
            };
            g.push((
                v.parse().unwrap(),
                group_rate(22),
                enc,
                sub(&["Strata strata-01", "Multiviewer"]),
            ));
            g.push((
                s.parse().unwrap(),
                group_rate(30),
                enc,
                sub(&["Strata strata-01"]),
            ));
            groups.insert(net, g);
        }
        World {
            start: Instant::now(),
            switches,
            shut: Mutex::new(HashMap::new()),
            groups,
        }
    }

    /// Les quatre plages du serveur simulé.
    pub fn nets(&self) -> Vec<NetInfo> {
        let me = &DEVICES[0];
        [
            (N::G, "eno1"),
            (N::P, "eno2"),
            (N::A, "ens1f0"),
            (N::B, "ens1f1"),
        ]
        .into_iter()
        .map(|(net, iface)| NetInfo {
            iface: iface.into(),
            ip: me.ip_on(net).parse().unwrap(),
            prefix: 24,
            mac: me.mac(me.main(net)),
        })
        .collect()
    }

    /// Les switchs à surveiller.
    pub fn defs(&self) -> Vec<SwitchDef> {
        self.switches
            .iter()
            .map(|s| SwitchDef {
                id: s.id.into(),
                name: s.name.into(),
                host: s.host.into(),
                port: 22,
                user: "strata".into(),
                net: s.net.side(),
                role: s.role,
            })
            .collect()
    }

    /// L'inventaire de départ : ce qui a déjà été enregistré.
    pub fn inventory(&self) -> Inventory {
        let now = now_ms();
        let mut inv = Inventory::default();
        inv.learn_ranges(&self.nets().iter().map(NetInfo::range).collect::<Vec<_>>());
        for (i, d) in DEVICES.iter().enumerate() {
            if d.st == St::New {
                continue;
            }
            let seen = match d.st {
                St::On => now,
                St::Off => now - 2 * 3600 * 1000,
                _ => 0,
            };
            let mut addrs: Vec<Addr> = d
                .ports()
                .into_iter()
                .map(|p| {
                    let mac = d.mac(p);
                    // Le port où il est branché (gardé quand il disparaît).
                    let at = self
                        .switches
                        .iter()
                        .find_map(|s| {
                            s.plugs
                                .iter()
                                .position(
                                    |x| matches!(x, Plug::Dev(y, q) if *y == i && q.off == p.off),
                                )
                                .map(|k| format!("{}:Eth1/{}", s.id, k + 1))
                        })
                        .unwrap_or_default();
                    Addr {
                        mac,
                        ip: if d.st == St::Never {
                            String::new()
                        } else {
                            d.ip(p)
                        },
                        want: format!("{}.{}", p.net.prefix(), p.host),
                        seen,
                        at,
                        mode: Mode::Auto,
                        // La gestion en réservations DHCP, les réseaux média réglés dans l'équipement.
                        reserve: matches!(p.net, N::G),
                    }
                })
                .collect();
            if d.name == "Encodeur Lyon" {
                // Une adresse donnée par le DHCP, sans IP fixe.
                addrs[0].mode = Mode::Dhcp;
                addrs[0].want.clear();
                addrs[0].reserve = false;
            }
            inv.devices.push(Device {
                id: format!("demo{i}"),
                name: if UNNAMED.contains(&d.name) {
                    String::new()
                } else {
                    d.name.into()
                },
                kind: d.kind.into(),
                st2110: d.id > 0 || d.nets.len() > 1,
                id2110: d.id,
                manual: d.st == St::Never,
                known: true,
                addrs,
                mcast: d.plan().0,
                extras: d.plan().1,
                first: now - 30 * 24 * 3600 * 1000,
                ..Device::default()
            });
        }
        inv.scanned = now;
        inv
    }

    /// Ce qu'un scan voit.
    pub fn scan(&self) -> Vec<Seen> {
        let mut v = Vec::new();
        for d in DEVICES.iter().filter(|d| d.online()) {
            for p in d.ports() {
                v.push(Seen {
                    ip: d.ip(p).parse().unwrap(),
                    mac: d.mac(p),
                });
            }
        }
        v
    }

    /// Les ports ouverts que trouverait le serveur, par équipement (reconnu à son IP).
    pub fn ports(&self, targets: &[(String, Ipv4Addr)]) -> Vec<(String, Vec<OpenPort>)> {
        targets
            .iter()
            .filter_map(|(id, ip)| {
                let ip_s = ip.to_string();
                let d = DEVICES
                    .iter()
                    .find(|d| d.ports().into_iter().any(|p| d.ip(p) == ip_s))?;
                let open = d
                    .open_ports()
                    .iter()
                    .map(|&(port, service, web)| OpenPort {
                        ip: ip.to_string(),
                        port,
                        service: service.into(),
                        web: web.map(str::to_string),
                    })
                    .collect();
                Some((id.clone(), open))
            })
            .collect()
    }

    /// Les noms que trouveraient le DNS inverse, le mDNS et le NetBIOS (en 10.0.0 seulement).
    pub fn names(&self, targets: &[(Ipv4Addr, Ipv4Addr)]) -> Found {
        let mut out = Found::new();
        for &(_, ip) in targets {
            for src in Src::LOOKUPS {
                let name = (ip.octets()[..3] == [10, 0, 0])
                    .then(|| {
                        FOUND
                            .iter()
                            .find(|(h, s, _)| ip.octets()[3] == *h && *s == src)
                            .map(|(_, _, n)| crate::names::short(n.trim_end_matches(".local")))
                    })
                    .flatten();
                out.push((ip, src, name));
            }
        }
        out
    }

    /// La convention du Core simulé (`/api/hardware/convention`) : celle tenue par Network (celle
    /// par défaut avant son import), les flux envoyés du serveur (ID `core`), l'un avec une adresse
    /// saisie à la main.
    pub fn convention(&self, held: Option<&multicast::Conv>) -> crate::core::CoreConv {
        let c = held.cloned().unwrap_or_default();
        let (flows, _) = DEVICES[0].plan();
        let senders: Vec<Value> = flows
            .iter()
            .map(|fl| {
                let id = format!("out{}", fl.n);
                let slots = [
                    ("video", fl.video, multicast::Slot::Video, true),
                    ("audio1", fl.audio[0], multicast::Slot::Audio1, true),
                    ("audio2", fl.audio[1], multicast::Slot::Audio2, true),
                    ("anc", Some(40), multicast::Slot::Anc, fl.anc),
                ];
                let essences: Vec<Value> = slots
                    .iter()
                    .filter_map(|&(slot, part, k, used)| {
                        let part = part?;
                        let f = multicast::f_of(k, fl.n);
                        let x = c.address(c.core, part, f).ok()?;
                        let manual = (MANUAL.0, MANUAL.1, MANUAL.2) == (c.core, part, f);
                        let (a, b) = if manual {
                            (MANUAL.3.to_string(), MANUAL.4.to_string())
                        } else {
                            (x.a.to_string(), x.b.to_string())
                        };
                        Some(json!({ "id": format!("{id}-{slot}"), "slot": slot, "part": part,
                                     "a": format!("{a}:{}", x.port), "b": format!("{b}:{}", x.port),
                                     "used": used, "manual": manual }))
                    })
                    .collect();
                let name = CORE_SENDERS.get(fl.n as usize - 1).copied().unwrap_or("");
                json!({ "group": id, "name": name, "n": fl.n, "enabled": true, "essences": essences })
            })
            .collect();
        crate::core::CoreConv::of(&json!({
            "convention": c,
            "pattern": c.pattern(),
            "senders": senders,
            "revision": "demo",
        }))
        .unwrap_or_default()
    }

    /// Les flux du Core simulé (`/api/hardware/shared`).
    pub fn shared(&self) -> Value {
        json!({
            "network": {
                "management": {"interface": "eno1", "ip": "10.0.0.10"},
                "media1": {"interface": "ens1f0", "ip": "192.168.10.10"},
                "media2": {"interface": "ens1f1", "ip": "192.168.20.10"},
                "mediaMode": "redundant"
            },
            "flows": [
                {"id": "cam1", "name": "CAM 1", "direction": "input", "essence": "video", "red": "239.21.23.1:20000", "blue": "239.22.23.1:20000"},
                {"id": "cam1-audio", "name": "CAM 1", "label": "son", "direction": "input", "essence": "audio", "red": "239.31.23.1:30000", "blue": "239.32.23.1:30000"},
                {"id": "mix", "name": "Mélangeur PGM", "direction": "input", "essence": "video", "red": "239.21.30.1:20000", "blue": "239.22.30.1:20000"},
                {"id": "pgm", "name": "Programme", "direction": "output", "essence": "video", "red": "239.21.1.1:20000", "blue": "239.22.1.1:20000"},
                {"id": "lyon", "name": "Lyon", "direction": "input", "essence": "video", "codec": "jpegxs", "red": "239.10.2.1:5004", "blue": "239.11.2.1:5004"},
                {"id": "lyon-audio", "name": "Lyon", "label": "son", "direction": "input", "essence": "audio", "red": "239.10.2.2:5004", "blue": "239.11.2.2:5004"}
            ]
        })
    }

    fn secs(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Une commande NX-OS sur un switch simulé.
    pub fn run(&self, id: &str, cmd: &str) -> Result<String, String> {
        let sw = self
            .switches
            .iter()
            .find(|s| s.id == id)
            .ok_or("the switch does not answer")?;
        if cmd.starts_with("configure terminal") {
            let port = cmd
                .split(" ; ")
                .nth(1)
                .and_then(|x| x.strip_prefix("interface ethernet"))
                .ok_or("% Invalid command")?;
            let on = cmd.ends_with("no shutdown");
            self.shut
                .lock()
                .unwrap()
                .insert((id.to_string(), format!("Eth{port}")), !on);
            return Ok(String::new());
        }
        let c = cmd.trim_end_matches(" | json").trim();
        if c == "show running-config" {
            return Ok(self.running_config(sw));
        }
        if let Some(port) = c.strip_prefix("show running-config interface ethernet") {
            let head = format!("interface Ethernet{port}");
            let cfg = self.running_config(sw);
            let mut lines = cfg.lines().skip_while(|l| *l != head);
            let first = lines.next().ok_or_else(|| format!("% Invalid interface: {port}"))?;
            let body: Vec<&str> = lines.take_while(|l| l.starts_with(' ')).collect();
            return Ok(format!(
                "!Command: show running-config interface Ethernet{port}\n!Time: Tue Dec 15 17:20:00 2026\n\nversion 10.4(3) Bios:version 05.47\n\n{first}\n{}\n",
                body.join("\n")
            ));
        }
        let v = match c {
            "show version" => self.version(sw),
            "show interface" => self.interfaces(sw),
            "show interface status" => self.status(sw),
            "show interface counters errors" => self.errors(sw),
            "show ip igmp snooping groups" => self.igmp(sw),
            "show ip mroute" => self.mroute(sw),
            // Sans `feature ptp` (le switch de gestion), NX-OS refuse les commandes `show ptp`.
            c if c.starts_with("show ptp") && sw.net == N::G => {
                return Err("% Invalid command at '^' marker.".into())
            }
            "show ptp brief" => self.ptp_brief(sw),
            // Les champs de NX-OS 10.x (`show ptp clock | json`, `show ptp parent | json`).
            "show ptp clock" => {
                json!({"clock-id": format!("00:3a:9c:ff:fe:21:00:{:02x}", sw.host.rsplit('.').next().and_then(|o| o.parse::<u8>().ok()).unwrap_or(0)), "domain-id": "127", "num-ports": "15",
                "priority1": if sw.role == Role::Spine { "100" } else { "128" }, "priority2": "128", "class": "248", "accuracy": "254",
                "offset-from-master": format!("{}", self.ptp_offset(sw, self.secs()).round()),
                "mean-path-delay-to-master": format!("{}", (if sw.role == Role::Spine { 236.0 } else { 412.0 } + 4.0 * (self.secs() / 90.0).sin()).round()),
                "steps-removed": if sw.role == Role::Spine { "1" } else { "2" }, "device-type": "bc", "encap": "l3", "clock-state": "Locked"})
            }
            "show ptp parent" => {
                json!({"clock-id": if sw.role == Role::Spine { "ec:46:70:ff:fe:00:1a:2b" } else if sw.net == N::A { "00:3a:9c:ff:fe:21:00:02" } else { "00:3a:9c:ff:fe:21:00:03" }, "port-num": "1",
                "gm-id": "ec:46:70:ff:fe:00:1a:2b", "gm-class": "6", "gm-accuracy": "33", "gm-scaled-log-variance": "20061",
                "gm-priority1": "128", "gm-priority2": "128", "obs-parent-offset": "N/A", "obs-parent-clk-phase-chg": "N/A"})
            }
            // Les dernières corrections (une par seconde, les plus récentes d'abord).
            "show ptp corrections" => {
                let now = self.secs().floor();
                let slave = if sw.role == Role::Spine { "Eth1/36" } else { "Eth1/49" };
                let rows: Vec<Value> = (0..10)
                    .map(|k| {
                        let t = now - k as f64;
                        json!({"intf-name": slave, "sup-time": format!("Tue Dec 15 17:{:02}:{:02} 2026 {:06}", (t as u64 / 60) % 60, t as u64 % 60, (t as u64 * 7919) % 1_000_000),
                               "correction-val": format!("{}", self.ptp_offset(sw, t).round()), "mean-path-delay": "412"})
                    })
                    .collect();
                json!({"ptp-header": "PTP past corrections", "TABLE_ptp": {"ROW_ptp": rows}, "ptp-end": "PTP-END"})
            }
            "show ptp time-property" => {
                json!({"current-utc-offset-valid": "1", "current-utc-offset": "37", "leap-59": "0", "leap-61": "0", "time-traceable": "1", "freq-traceable": "1", "ptp-timescale": "1", "time-source": "0x20(GPS)"})
            }
            "show lldp neighbors detail" => self.lldp(sw),
            "show ip dhcp snooping binding" => self.snooping(sw),
            "show mac address-table" => self.macs(sw),
            "show vlan brief" => self.vlan_brief(sw),
            "show interface trunk" => self.trunk(sw),
            "show system resources" => {
                let cpu = 9.0
                    + (sw.ports % 7) as f64
                    + 3.0 * (self.secs() / 11.0 + sw.ports as f64).sin();
                json!({"cpu_state_user": format!("{:.2}", cpu * 0.7), "cpu_state_kernel": format!("{:.2}", cpu * 0.3), "cpu_state_idle": format!("{:.2}", 100.0 - cpu),
                       "memory_usage_total": "32835340", "memory_usage_used": "13462488"})
            }
            "show environment temperature" => json!({"TABLE_tempinfo": {"ROW_tempinfo": [
                {"tempmod": "1", "sensor": "FRONT", "curtemp": "29", "alarmstatus": "Ok"},
                {"tempmod": "1", "sensor": "TAH", "curtemp": format!("{}", 38 + sw.ports % 5), "alarmstatus": "Ok"}]}}),
            _ => return Err(format!("% Invalid command: {c}")),
        };
        Ok(v.to_string())
    }

    /// L'écart au maître simulé (ns) à l'instant `t` (s) : quelques ns, et sur Leaf B1 un écart
    /// passager toutes les 30 min (au-delà de 500 ns puis de 1 µs, une minute et demie), pour
    /// montrer les seuils et les événements de l'onglet PTP.
    fn ptp_offset(&self, sw: &Sw, t: f64) -> f64 {
        let base = -6.0 + 9.0 * (t / 7.0 + sw.ports as f64).sin() + 4.0 * (t * 1.3).sin();
        if sw.id != "leaf-b1" {
            return base;
        }
        let k = (t % 1800.0 - 120.0) / 10.0;
        let bump = [180.0, 520.0, 1420.0, 1260.0, 880.0, 540.0, 260.0, 120.0, 40.0];
        base + if (0.0..9.0).contains(&k) { bump[k as usize] } else { 0.0 }
    }

    fn version(&self, sw: &Sw) -> Value {
        json!({"chassis_id": format!("Nexus9000 {} Chassis", sw.model), "nxos_ver_str": "10.4(3)", "host_name": sw.hostname,
               "proc_board_id": format!("FDO25{}", sw.host.replace('.', "")), "kern_uptm_days": 41, "kern_uptm_hrs": 3, "kern_uptm_mins": 12, "kern_uptm_secs": 5})
    }

    fn port_name(i: usize) -> String {
        format!("Eth1/{}", i + 1)
    }

    fn speed(sw: &Sw, i: usize) -> u64 {
        if i as u32 + 1 >= sw.big {
            100_000_000_000
        } else {
            sw.small_speed
        }
    }

    /// L'état d'un port : (lien, administrateur, entrée, sortie, erreurs).
    fn port(&self, sw: &Sw, i: usize) -> (bool, bool, u64, u64, u64) {
        let admin = !self
            .shut
            .lock()
            .unwrap()
            .get(&(sw.id.to_string(), Self::port_name(i)))
            .copied()
            .unwrap_or(false);
        let t = self.secs();
        let wob = |base: f64, k: f64| (base * (1.0 + 0.04 * (t / 9.0 + k).sin())).max(0.0) as u64;
        let (up, inb, outb, err) = match &sw.plugs[i] {
            Plug::None => (false, 0, 0, 0),
            Plug::Sw(..) => {
                if sw.net == N::G {
                    (true, wob(2.0e6, i as f64), wob(1.0e6, i as f64), 0)
                } else if sw.role == Role::Leaf {
                    (
                        true,
                        wob(if i == 48 { 87.0e9 } else { 52.0e9 }, i as f64),
                        wob(41.0e9, i as f64),
                        0,
                    )
                } else {
                    (
                        true,
                        wob(41.0e9, i as f64),
                        wob(if i == 0 { 87.0e9 } else { 52.0e9 }, i as f64),
                        0,
                    )
                }
            }
            Plug::Dev(d, p) => {
                let dev = &DEVICES[*d];
                let net = &p.net;
                if !dev.online() {
                    (
                        false,
                        0,
                        0,
                        if dev.name == "CAM 3 Plateau" { 12 } else { 0 },
                    )
                } else if matches!(*net, N::G | N::P) {
                    (
                        true,
                        wob(4.0e6 + (dev.host as f64) * 1.0e5, i as f64),
                        wob(2.0e6, i as f64),
                        0,
                    )
                } else {
                    let groups = &self.groups[net];
                    let emitted: u64 = groups.iter().filter(|g| g.2 == *d).map(|g| g.1).sum();
                    let received: u64 =
                        groups.iter().filter(|g| g.3.contains(d)).map(|g| g.1).sum();
                    let err = if dev.name == "Intercom" && *net == N::A {
                        1284 + (t * 5.0) as u64
                    } else {
                        0
                    };
                    (
                        true,
                        wob(emitted as f64 + 2.0e5, i as f64),
                        wob(received as f64 + 1.0e5, i as f64 + 1.0),
                        err,
                    )
                }
            }
        };
        (
            up && admin,
            admin,
            if admin { inb } else { 0 },
            if admin { outb } else { 0 },
            err,
        )
    }

    fn desc(&self, sw: &Sw, i: usize) -> String {
        match &sw.plugs[i] {
            Plug::Dev(d, _) => {
                let n = DEVICES[*d].name;
                if n.is_empty() {
                    String::new()
                } else {
                    crate::inventory::slug(n)
                        .to_ascii_uppercase()
                        .replace('-', "_")
                }
            }
            Plug::Sw(name, port, _) => format!("{name} {port}"),
            Plug::None => String::new(),
        }
    }

    fn interfaces(&self, sw: &Sw) -> Value {
        let mut rows = Vec::new();
        for i in 0..sw.ports as usize {
            let (up, admin, inb, outb, err) = self.port(sw, i);
            rows.push(json!({
                "interface": format!("Ethernet1/{}", i + 1), "state": if up { "up" } else { "down" }, "admin_state": if admin { "up" } else { "down" },
                "desc": self.desc(sw, i), "eth_mtu": "9216", "eth_bw": Self::speed(sw, i) / 1000,
                "eth_inrate1_bits": inb.to_string(), "eth_outrate1_bits": outb.to_string(),
                "eth_crc": err.to_string(), "eth_inerr": err.to_string(), "eth_outerr": "0"
            }));
        }
        rows.push(json!({"interface": "mgmt0", "state": "up", "admin_state": "up", "eth_bw": 1_000_000, "eth_ip_addr": sw.host}));
        json!({"TABLE_interface": {"ROW_interface": rows}})
    }

    fn vlan(sw: &Sw) -> &'static str {
        match sw.net {
            N::A => "110",
            N::B => "120",
            _ => "10",
        }
    }

    fn vlan_name(sw: &Sw) -> &'static str {
        match sw.net {
            N::A => "MEDIA-A",
            N::B => "MEDIA-B",
            _ => "GESTION",
        }
    }

    /// Les ports en trunk : ceux vers un autre switch, sauf sur le réseau de gestion.
    fn is_trunk(sw: &Sw, i: usize) -> bool {
        matches!(sw.plugs[i], Plug::Sw(..)) && sw.net != N::G
    }

    /// Des ports en liste NX-OS : `Ethernet1/1-4,Ethernet1/6`.
    fn if_ranges(ports: &[usize]) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut k = 0;
        while k < ports.len() {
            let mut j = k;
            while j + 1 < ports.len() && ports[j + 1] == ports[j] + 1 {
                j += 1;
            }
            out.push(if j > k {
                format!("Ethernet1/{}-{}", ports[k] + 1, ports[j] + 1)
            } else {
                format!("Ethernet1/{}", ports[k] + 1)
            });
            k = j + 1;
        }
        out.join(",")
    }

    fn vlan_brief(&self, sw: &Sw) -> Value {
        let n = sw.ports as usize;
        let access: Vec<usize> = (0..n).filter(|&i| !Self::is_trunk(sw, i)).collect();
        let trunks: Vec<usize> = (0..n).filter(|&i| Self::is_trunk(sw, i)).collect();
        let mut media = trunks.clone();
        media.extend(&access);
        media.sort();
        let row = |id: u32, name: &str, ports: &[usize]| {
            json!({"vlanshowbr-vlanid": id, "vlanshowbr-vlanid-utf": id, "vlanshowbr-vlanname": name, "vlanshowbr-vlanstate": "active",
                   "vlanshowbr-shutstate": "noshutdown", "vlanshowplist-ifidx": Self::if_ranges(ports)})
        };
        let id: u32 = Self::vlan(sw).parse().unwrap_or(1);
        let mut rows = vec![row(1, "default", &trunks), row(id, Self::vlan_name(sw), &media)];
        if sw.net != N::G {
            rows.push(row(999, "UNUSED", &[]));
        }
        json!({"TABLE_vlanbriefxbrief": {"ROW_vlanbriefxbrief": rows}})
    }

    fn trunk(&self, sw: &Sw) -> Value {
        let trunks: Vec<usize> = (0..sw.ports as usize).filter(|&i| Self::is_trunk(sw, i)).collect();
        if trunks.is_empty() {
            return json!({});
        }
        let name = |i: usize| format!("Ethernet1/{}", i + 1);
        let ifs: Vec<Value> = trunks
            .iter()
            .map(|&i| json!({"interface": name(i), "native": "1", "status": "trunking", "portchannel": "--"}))
            .collect();
        let allowed: Vec<Value> = trunks
            .iter()
            .map(|&i| json!({"interface": name(i), "allowedvlans": format!("1,{}", Self::vlan(sw))}))
            .collect();
        json!({"TABLE_interface": {"ROW_interface": ifs}, "TABLE_allowed_vlans": {"ROW_allowed_vlans": allowed}})
    }

    /// `show running-config` d'un switch simulé (du texte, avec des secrets à masquer).
    fn running_config(&self, sw: &Sw) -> String {
        let vlan = Self::vlan(sw);
        let mut c = format!(
            "!Command: show running-config\n!Running configuration last done at: Mon Dec 14 09:12:44 2026\n!Time: Tue Dec 15 17:20:00 2026\n\n\
             version 10.4(3) Bios:version 05.47\nhostname {}\nvdc {} id 1\n  limit-resource vlan minimum 16 maximum 4094\n  limit-resource vrf minimum 2 maximum 4096\n\n",
            sw.hostname, sw.hostname
        );
        for f in ["ssh", "lldp", "ptp", "interface-vlan"] {
            if f != "ptp" || sw.net != N::G {
                c.push_str(&format!("feature {f}\n"));
            }
        }
        if sw.net != N::G {
            c.push_str("feature pim\n");
        } else {
            c.push_str("feature dhcp\n");
        }
        c.push_str("\nusername admin password 5 $5$NBPLDJ$Qm1kZk9xV2hQdXlKcG1hN0xvZWl2UkZ2  role network-admin\n");
        c.push_str("username strata password 5 $5$HJGKFP$c3RyYXRhLW5ldHdvcmstcmVhZG9ubHk  role network-operator\n");
        c.push_str("ip domain-lookup\nip domain-name regie.local\nip name-server 10.0.0.1 use-vrf management\n");
        c.push_str("snmp-server user admin network-admin auth md5 0x7b1d6f0c0a8e44b2d3c1f09e5a6b7c8d priv 0x2e9f4a1b7c3d5e6f8091a2b3c4d5e6f7 localizedkey\n");
        c.push_str("snmp-server community strata-ro group network-operator\n\n");
        if sw.net != N::G {
            c.push_str(&format!(
                "ptp source {}\nptp domain 127\nptp priority1 {}\nptp priority2 128\n\n",
                sw.host,
                if sw.role == Role::Spine { 100 } else { 128 }
            ));
        }
        if sw.net != N::G {
            c.push_str("ip pim ssm range 232.0.0.0/8\nip igmp snooping\n\n");
        }
        if sw.net != N::G {
            c.push_str("class-map type qos match-all PTP\n  match dscp 46\nclass-map type qos match-all MEDIA\n  match dscp 34\npolicy-map type qos ST2110-IN\n  class PTP\n    set qos-group 7\n  class MEDIA\n    set qos-group 5\n  class class-default\n    set qos-group 0\n\n");
        }
        c.push_str(&format!("vlan 1,{vlan}\nvlan {vlan}\n  name {}\n", Self::vlan_name(sw)));
        // Le réseau B de la démo n'a pas de querier sur son leaf (une vérification à faire).
        if sw.net == N::A || (sw.net == N::B && sw.role == Role::Spine) {
            c.push_str(&format!("  ip igmp snooping querier 10.{vlan}.0.1\n"));
        }
        if sw.net != N::G {
            c.push_str("vlan 999\n  name UNUSED\n");
        }
        c.push_str("\nvrf context management\n  ip route 0.0.0.0/0 10.0.0.254\n\n");
        for i in 0..sw.ports as usize {
            let (_, admin, ..) = self.port(sw, i);
            c.push_str(&format!("interface Ethernet1/{}\n", i + 1));
            let d = self.desc(sw, i);
            if !d.is_empty() {
                c.push_str(&format!("  description {d}\n"));
            }
            if Self::is_trunk(sw, i) {
                c.push_str(&format!("  switchport mode trunk\n  switchport trunk allowed vlan 1,{vlan}\n"));
            } else {
                c.push_str(&format!("  switchport access vlan {vlan}\n"));
            }
            c.push_str("  mtu 9216\n");
            match &sw.plugs[i] {
                Plug::Dev(..) => c.push_str("  spanning-tree port type edge\n"),
                Plug::Sw(..) if sw.net != N::G => c.push_str("  spanning-tree port type network\n"),
                _ => {}
            }
            if sw.net != N::G && !matches!(sw.plugs[i], Plug::None) {
                c.push_str("  service-policy type qos input ST2110-IN\n  ptp\n");
                if Self::is_trunk(sw, i) {
                    c.push_str("  ptp announce interval smpte-2059-2 0\n  ptp sync interval smpte-2059-2 -3\n  ptp delay-request minimum interval smpte-2059-2 -3\n");
                }
                // Un storm-control multicast oublié sur un port du réseau B (une vérification).
                if sw.net == N::B && sw.role == Role::Leaf && i == 4 {
                    c.push_str("  storm-control multicast level 5.00\n");
                }
            }
            c.push_str(if admin { "  no shutdown\n\n" } else { "  shutdown\n\n" });
        }
        c.push_str(&format!(
            "interface mgmt0\n  vrf member management\n  ip address {}/24\n\nline console\nline vty\n  exec-timeout 30\nboot nxos bootflash:/nxos64-cs.10.4.3.F.bin\n",
            sw.host
        ));
        c
    }

    fn status(&self, sw: &Sw) -> Value {
        let rows: Vec<Value> = (0..sw.ports as usize)
            .map(|i| {
                let (up, admin, ..) = self.port(sw, i);
                let vlan = if matches!(sw.plugs[i], Plug::Sw(..)) && sw.net != N::G { "trunk" } else { Self::vlan(sw) };
                json!({"interface": format!("Ethernet1/{}", i + 1), "name": self.desc(sw, i), "state": if !admin { "disabled" } else if up { "connected" } else { "notconnect" },
                       "vlan": vlan, "speed": if Self::speed(sw, i) >= 100_000_000_000 { "100G" } else { "25G" }})
            })
            .collect();
        json!({"TABLE_interface": {"ROW_interface": rows}})
    }

    fn errors(&self, sw: &Sw) -> Value {
        let rows: Vec<Value> = (0..sw.ports as usize)
            .map(|i| json!({"interface": format!("Ethernet1/{}", i + 1), "eth_fcs_err": self.port(sw, i).4, "eth_xmit_err": 0, "eth_rcv_err": 0, "eth_align_err": 0}))
            .collect();
        json!({"TABLE_interface": {"ROW_interface": rows}})
    }

    /// Le port d'un équipement sur ce switch.
    fn port_of(sw: &Sw, d: usize) -> Option<usize> {
        sw.plugs
            .iter()
            .position(|p| matches!(p, Plug::Dev(x, _) if *x == d))
    }

    /// Les groupes que ce switch voit : (adresse, port d'entrée, ports abonnés, source).
    fn seen(&self, sw: &Sw) -> Vec<(Ipv4Addr, String, Vec<String>, String)> {
        let Some(groups) = self.groups.get(&sw.net) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (ip, _, from, subs) in groups {
            let src = DEVICES[*from].ip_on(sw.net);
            match sw.role {
                Role::Leaf => {
                    let Some(p) = Self::port_of(sw, *from) else {
                        continue;
                    };
                    let ports: Vec<String> = subs
                        .iter()
                        .filter_map(|s| Self::port_of(sw, *s))
                        .filter(|x| *x != p)
                        .map(Self::port_name)
                        .collect();
                    out.push((*ip, Self::port_name(p), ports, src));
                }
                // Le spine voit tout par le leaf ; aucun abonné de son côté.
                _ => out.push((*ip, "Eth1/1".into(), Vec::new(), src)),
            }
        }
        out
    }

    fn igmp(&self, sw: &Sw) -> Value {
        let rows: Vec<Value> = self
            .seen(sw)
            .into_iter()
            .filter(|g| !g.2.is_empty())
            .map(|(ip, _, ports, src)| {
                let v3 = ip.octets()[1] < 20;
                json!({"groupaddr": ip.to_string(), "type": "D", "version": if v3 { "v3" } else { "v2" },
                       "TABLE_source": {"ROW_source": {"srcaddr": if v3 { src } else { "*".into() },
                         "TABLE_port": {"ROW_port": ports.iter().map(|p| json!({"port": p})).collect::<Vec<_>>()}}}})
            })
            .collect();
        if rows.is_empty() {
            return json!({});
        }
        json!({"TABLE_vlan": {"ROW_vlan": {"vlanid": Self::vlan(sw).parse::<u32>().unwrap_or(1), "TABLE_group": {"ROW_group": rows}}}})
    }

    fn mroute(&self, sw: &Sw) -> Value {
        let rows: Vec<Value> = self
            .seen(sw)
            .into_iter()
            .map(|(ip, iif, ports, src)| {
                json!({"source-addr": format!("{src}/32"), "group-addr": format!("{ip}/32"), "route-iif": iif.replace("Eth", "Ethernet"),
                       "TABLE_oif": {"ROW_oif": ports.iter().map(|p| json!({"oif-name": p.replace("Eth", "Ethernet")})).collect::<Vec<_>>()}})
            })
            .collect();
        json!({"TABLE_vrf": {"ROW_vrf": {"vrf-name": "default", "TABLE_one_route": {"ROW_one_route": rows}}}})
    }

    /// `show ptp brief | json` comme NX-OS 9.3 et 10.x : `ptp-ifindex` (« Eth1/1 ») et l'état en
    /// minuscules ; les ports d'informatique (postes, stockage, imprimantes) sans PTP, un port PTP
    /// désactivé.
    fn ptp_brief(&self, sw: &Sw) -> Value {
        let rows: Vec<Value> = (0..sw.ports as usize)
            .filter(|i| !matches!(sw.plugs[*i], Plug::None) && self.port(sw, *i).0)
            .filter(|i| !matches!(sw.plugs[*i], Plug::Dev(d, _) if ["pc", "nas", "prt"].contains(&DEVICES[d].kind)))
            .map(|i| {
                let st = match (&sw.plugs[i], sw.role) {
                    (Plug::Sw(..), Role::Leaf) if i == 48 => "slave",
                    (Plug::Sw(..), Role::Leaf) => "passive",
                    (Plug::Dev(d, _), Role::Spine) if DEVICES[*d].kind == "clk" => "slave",
                    (Plug::Dev(..), Role::Leaf) if i == 6 => "disabled",
                    _ => "master",
                };
                json!({"ptp-ifindex": format!("Eth1/{}", i + 1), "state": st})
            })
            .collect();
        json!({"gptp-flag": "0", "TABLE_ptp": {"ROW_ptp": rows}, "ptp-end": "PTP-END"})
    }

    fn lldp(&self, sw: &Sw) -> Value {
        let mut rows = Vec::new();
        for (i, p) in sw.plugs.iter().enumerate() {
            match p {
                Plug::Sw(name, port, mgmt) => {
                    // Le châssis : la MAC de gestion de ce switch.
                    let chassis = DEVICES
                        .iter()
                        .find(|d| d.kind == "sw" && d.ip_on(N::G) == *mgmt)
                        .map(|d| dotted(d.mac))
                        .unwrap_or_default();
                    rows.push(json!({"chassis_id": chassis, "port_id": port.replace("Eth", "Ethernet"), "l_port_id": Self::port_name(i),
                    "sys_name": name, "sys_desc": "Cisco Nexus Operating System (NX-OS) Software 10.4(3)", "mgmt_addr": mgmt}))
                }
                Plug::Dev(d, n) if sw.net == N::G && n.net == N::G && DEVICES[*d].online() && LLDP_NAMES.iter().any(|(h, _)| *h == DEVICES[*d].host) => {
                    let dev = &DEVICES[*d];
                    let name = LLDP_NAMES.iter().find(|(h, _)| *h == dev.host).map(|x| x.1).unwrap_or_default();
                    rows.push(json!({"chassis_id": dotted(&dev.mac(*n)), "port_id": "eth0", "l_port_id": Self::port_name(i),
                        "sys_name": name, "sys_desc": "", "mgmt_addr": dev.ip_on(N::G)}));
                }
                Plug::Dev(d, n) if DEVICES[*d].kind == "clk" => rows.push(json!({"chassis_id": dotted(&DEVICES[*d].mac(*n)), "port_id": dotted(&DEVICES[*d].mac(*n)),
                    "l_port_id": Self::port_name(i), "sys_name": "lantime-gm", "sys_desc": "Meinberg LANTIME M1000S", "mgmt_addr": DEVICES[*d].ip_on(N::G)})),
                _ => {}
            }
        }
        json!({"TABLE_nbor_detail": {"ROW_nbor_detail": rows}})
    }

    fn snooping(&self, sw: &Sw) -> Value {
        if sw.net != N::G {
            return json!({});
        }
        let rows: Vec<Value> = DEVICES
            .iter()
            .filter(|d| LEASES.contains(&d.host) && d.online())
            .map(|d| {
                let port = Self::port_of(sw, DEVICES.iter().position(|x| std::ptr::eq(x, d)).unwrap_or(0)).map(Self::port_name).unwrap_or_default();
                json!({"mac-addr": d.mac(d.main(N::G)), "ip-addr": d.ip_on(N::G), "lease-sec": "86000", "type": "dhcp-snoop",
                       "vlan-id": Self::vlan(sw), "interface": port.replace("Eth", "Ethernet")})
            })
            .collect();
        json!({"TABLE_binding": {"ROW_binding": rows}})
    }

    fn macs(&self, sw: &Sw) -> Value {
        let mut rows = Vec::new();
        let row = |mac: &str, port: String| json!({"disp_mac_addr": dotted(mac), "disp_type": "dynamic", "disp_vlan": Self::vlan(sw), "disp_port": port.replace("Eth", "Ethernet")});
        for (i, p) in sw.plugs.iter().enumerate() {
            match p {
                Plug::Dev(d, n) if DEVICES[*d].online() && self.port(sw, i).0 => {
                    rows.push(row(&DEVICES[*d].mac(*n), Self::port_name(i)))
                }
                Plug::Sw(name, _, _) if sw.net == N::G => {
                    if let Some(x) = DEVICES.iter().find(|d| {
                        d.kind == "sw"
                            && crate::inventory::slug(d.name).replace('-', "")
                                == name.to_ascii_lowercase().replace('-', "")
                    }) {
                        rows.push(row(x.mac, Self::port_name(i)));
                    }
                }
                Plug::Sw(..) => {
                    // Par le lien montant : tout ce qui est derrière l'autre switch.
                    let other = self
                        .switches
                        .iter()
                        .find(|o| o.net == sw.net && o.role != sw.role);
                    if let Some(o) = other {
                        for q in &o.plugs {
                            if let Plug::Dev(d, n) = q {
                                if DEVICES[*d].online() {
                                    rows.push(row(&DEVICES[*d].mac(*n), Self::port_name(i)));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        json!({"TABLE_mac_address": {"ROW_mac_address": rows}})
    }
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switches::{assemble, json_of, SwState};

    #[test]
    fn simulated_switches_read_like_real_ones() {
        let w = World::new();
        let mut out = HashMap::new();
        for c in crate::nxos::COMMANDS {
            out.insert(
                c,
                json_of(&w.run("leaf-a1", &format!("{c} | json")).unwrap()).unwrap(),
            );
        }
        let st = assemble(&out, &SwState::default(), 1000);
        assert_eq!(st.version.model, "Nexus 93180YC-FX3");
        assert_eq!(st.ports.len(), 54);
        assert_eq!(st.ports[0].desc, "STRATA_STRATA_01");
        assert!(st.ports[0].up && st.ports[0].ptp == "Master");
        assert_eq!(st.ports[48].ptp, "Slave");
        assert_eq!((st.ptp.status.as_str(), st.ptp.gm_class.as_str()), ("on", "6"));
        // Le switch de gestion n'a pas PTP : refusé, dit, pas illisible.
        let mut mg_out = HashMap::new();
        for c in crate::nxos::COMMANDS {
            let r = w.run("gestion", &format!("{c} | json"));
            mg_out.insert(c, r.map(|t| json_of(&t).unwrap_or(Value::String(t))).unwrap_or_else(Value::String));
        }
        let mg = assemble(&mg_out, &SwState::default(), 1000);
        assert_eq!(mg.ptp.status, "off");
        assert!(mg.ports.iter().all(|p| p.ptp.is_empty()));
        assert!(mg.unread["show ptp brief"].starts_with("% Invalid command"));
        assert!(st
            .groups
            .iter()
            .any(|g| g.group == "239.10.2.1".parse::<Ipv4Addr>().unwrap()
                && g.source == Some(ENCODER_A.parse().unwrap())));
        assert!(st.groups.len() > 100);
        assert_eq!(st.lldp.len(), 2);
        // Les VLAN : 110 en accès, les liens vers les spines en trunk.
        assert_eq!(st.vlans.iter().map(|v| v.id).collect::<Vec<_>>(), [1, 110, 999]);
        let media = &st.vlans[1];
        assert!(media.untagged.contains(&"Eth1/1".to_string()) && !media.untagged.contains(&"Eth1/49".to_string()));
        assert!(media.tagged.contains(&"Eth1/49".to_string()));
        assert_eq!(st.vlans[0].untagged, media.tagged);
        let cfg = crate::nxos::mask_secrets(&w.run("leaf-a1", "show running-config").unwrap());
        assert!(cfg.contains("hostname ") && cfg.contains("interface Ethernet1/49\n  description "));
        assert!(!cfg.contains("$5$") && !cfg.contains("0x7b1d") && !cfg.contains("strata-ro"));
        // La configuration d'un port, comme `show running-config interface`.
        let port = crate::nxos::port_cfg(&w.run("leaf-a1", "show running-config interface ethernet1/49").unwrap());
        assert_eq!((port.mode.as_str(), port.allowed.as_str(), port.mtu), ("trunk", "1,110", Some(9216)));
        assert!(port.ptp && port.policies == ["qos input ST2110-IN"] && !port.shutdown);
        assert!(w.run("leaf-a1", "show running-config interface ethernet1/99").is_err());
        w.run(
            "leaf-a1",
            "configure terminal ; interface ethernet1/2 ; shutdown",
        )
        .unwrap();
        out.insert(
            "show interface",
            json_of(&w.run("leaf-a1", "show interface | json").unwrap()).unwrap(),
        );
        let st = assemble(&out, &st, 11_000);
        assert_eq!(st.ports[1].state, "off");
        assert_eq!(w.inventory().devices.len(), DEVICES.len() - 3);
        // En 10.0.0 : chaque équipement en ligne, plus les deux adresses en plus.
        assert_eq!(
            w.scan()
                .iter()
                .filter(|s| s.ip.octets()[..3] == [10, 0, 0])
                .count(),
            DEVICES.iter().filter(|d| d.online()).count() + 2
        );
        assert_eq!(w.nets().len(), 4);
        let inv = w.inventory();
        assert_eq!(inv.ranges.len(), 4);
        let mix = inv.devices.iter().find(|d| d.name == "Mélangeur").unwrap();
        let ips: Vec<&str> = mix.addrs.iter().map(|a| a.ip.as_str()).collect();
        assert_eq!(
            ips,
            ["10.0.0.40", "192.168.10.40", "192.168.20.40", "10.0.0.41"]
        );
        assert_eq!(mix.addrs[3].at, "gestion:Eth1/12");
    }

    #[test]
    fn simulated_names_and_leases() {
        let w = World::new();
        let mut inv = w.inventory();
        let seen = w.scan();
        inv.observe(&seen, now_ms());
        let targets: Vec<_> = seen.iter().map(|s| (s.ip, s.ip)).collect();
        inv.apply_names(&w.names(&targets));
        let mut lldp = Vec::new();
        for sw in ["spine-a", "gestion"] {
            let v = json_of(&w.run(sw, "show lldp neighbors detail | json").unwrap()).unwrap();
            lldp.extend(crate::nxos::lldp(&v));
        }
        inv.lldp_names(&lldp);
        let by_ip = |ip: &str| inv.devices.iter().find(|d| d.first_ip() == ip).unwrap();
        assert_eq!(by_ip("10.0.0.6").label(), "lantime-gm");
        assert_eq!(by_ip("10.0.0.6").found[&Src::Dns], "gm-ptp");
        assert_eq!(by_ip("10.0.0.118").label(), "HDC-3500-4F2A");
        assert_eq!(by_ip("10.0.0.150").label(), "REAL-PC01");
        assert_eq!(by_ip("10.0.0.210").label(), "AP-REGIE-01");
        assert_eq!(by_ip("10.0.0.31").label(), "CAM 1 Plateau");
        let v = json_of(
            &w.run("gestion", "show ip dhcp snooping binding | json")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(crate::nxos::dhcp_bindings(&v).len(), 2);
    }
}
