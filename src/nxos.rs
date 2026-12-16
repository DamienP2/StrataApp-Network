//! Les sorties JSON de NX-OS (`<commande> | json`), lues.
//!
//! NX-OS range ses lignes en `TABLE_x` / `ROW_x` ; une table d'une seule ligne est un objet, pas
//! un tableau, et les nombres arrivent souvent en texte. Les noms des champs changent un peu d'une
//! version à l'autre : chaque champ est cherché sous ses noms connus.
use serde::Serialize;
use serde_json::Value;
use std::net::Ipv4Addr;

/// Les commandes relevées à chaque passage.
pub const COMMANDS: [&str; 18] = [
    "show version",
    "show interface",
    "show interface status",
    "show interface counters errors",
    "show ip igmp snooping groups",
    "show ip mroute",
    "show ptp brief",
    "show ptp clock",
    "show ptp parent",
    "show ptp corrections",
    "show ptp time-property",
    "show lldp neighbors detail",
    "show mac address-table",
    "show system resources",
    "show environment temperature",
    // Refusée sans `feature dhcp` : rien, et aucune adresse n'est dite DHCP.
    "show ip dhcp snooping binding",
    "show vlan brief",
    "show interface trunk",
];

/// Les lignes d'une table : `v[table][row]`, objet ou tableau.
pub fn rows<'a>(v: &'a Value, table: &str, row: &str) -> Vec<&'a Value> {
    match &v[table][row] {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![&v[table][row]],
        _ => Vec::new(),
    }
}

/// Toutes les lignes `ROW_*` d'une sortie, à toute profondeur (les tables imbriquées par VRF, VLAN…).
pub fn all_rows(v: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if k.starts_with("ROW_") {
                        match x {
                            Value::Array(a) => out.extend(a.iter()),
                            Value::Object(_) => out.push(x),
                            _ => {}
                        }
                    }
                    walk(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    walk(v, &mut out);
    out
}

/// Un texte, sous le premier nom présent.
pub fn s(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        match &v[*k] {
            Value::String(x) => return x.trim().to_string(),
            Value::Number(n) => return n.to_string(),
            _ => {}
        }
    }
    String::new()
}

/// Un nombre (donné en nombre ou en texte, éventuellement suivi d'une unité), sous le premier nom présent.
pub fn n(v: &Value, keys: &[&str]) -> Option<f64> {
    for k in keys {
        match &v[*k] {
            Value::Number(x) => return x.as_f64(),
            Value::String(x) => {
                let t: String = x
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                    .collect();
                if let Ok(f) = t.parse() {
                    return Some(f);
                }
            }
            _ => {}
        }
    }
    None
}

/// Le premier texte trouvé sous l'un de ces noms, à toute profondeur.
pub fn deep(v: &Value, keys: &[&str]) -> String {
    match v {
        Value::Object(m) => {
            let x = s(v, keys);
            if !x.is_empty() {
                return x;
            }
            m.values()
                .map(|x| deep(x, keys))
                .find(|x| !x.is_empty())
                .unwrap_or_default()
        }
        Value::Array(a) => a
            .iter()
            .map(|x| deep(x, keys))
            .find(|x| !x.is_empty())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Le nom court d'une interface : `Ethernet1/7` → `Eth1/7`, `port-channel10` → `Po10`.
pub fn short_if(name: &str) -> String {
    let t = name.trim();
    let lower = t.to_ascii_lowercase();
    for (long, short) in [
        ("ethernet", "Eth"),
        ("port-channel", "Po"),
        ("eth", "Eth"),
        ("po", "Po"),
        ("mgmt", "mgmt"),
        ("vlan", "Vlan"),
    ] {
        if let Some(rest) = lower.strip_prefix(long) {
            if rest.starts_with(|c: char| c.is_ascii_digit()) {
                return format!("{short}{}", &t[long.len()..]);
            }
        }
    }
    t.to_string()
}

/// Une adresse MAC en minuscules, deux-points : `0800.46a1.0111` → `08:00:46:a1:01:11`.
pub fn mac(s: &str) -> Option<String> {
    let hex: String = s
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();
    if hex.len() != 12
        || s.chars()
            .any(|c| !(c.is_ascii_hexdigit() || ".:-".contains(c)))
    {
        return None;
    }
    Some(
        (0..6)
            .map(|i| &hex[i * 2..i * 2 + 2])
            .collect::<Vec<_>>()
            .join(":"),
    )
}

fn ip(s: &str) -> Option<Ipv4Addr> {
    s.split('/').next()?.trim().parse().ok()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Version {
    pub hostname: String,
    /// « Nexus 93180YC-FX3 ».
    pub model: String,
    pub os: String,
    pub serial: String,
    /// La durée depuis le démarrage, en secondes.
    pub uptime: u64,
}

/// `show version`.
pub fn version(v: &Value) -> Version {
    let chassis = s(v, &["chassis_id"]);
    let model = chassis
        .split_whitespace()
        .find(|w| {
            w.starts_with("C9")
                || w.starts_with("N9K-C")
                || w.starts_with("N3K-C")
                || w.starts_with("C3")
        })
        .map(|w| {
            format!(
                "Nexus {}",
                w.trim_start_matches("N9K-")
                    .trim_start_matches("N3K-")
                    .trim_start_matches('C')
            )
        })
        .unwrap_or_else(|| {
            chassis
                .trim_end_matches(" Chassis")
                .trim_end_matches(" chassis")
                .to_string()
        });
    let d = n(v, &["kern_uptm_days"]).unwrap_or(0.0) as u64;
    let h = n(v, &["kern_uptm_hrs"]).unwrap_or(0.0) as u64;
    let m = n(v, &["kern_uptm_mins"]).unwrap_or(0.0) as u64;
    let sec = n(v, &["kern_uptm_secs"]).unwrap_or(0.0) as u64;
    Version {
        hostname: s(v, &["host_name", "hostname"]),
        model,
        os: s(v, &["nxos_ver_str", "sys_ver_str", "kickstart_ver_str"]),
        serial: s(v, &["proc_board_id"]),
        uptime: ((d * 24 + h) * 60 + m) * 60 + sec,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Iface {
    /// Le nom court (`Eth1/7`).
    pub name: String,
    pub up: bool,
    pub admin_up: bool,
    pub desc: String,
    /// Le débit du lien, en bit/s (0 : inconnu).
    pub speed: u64,
    pub mtu: u32,
    pub in_bps: u64,
    pub out_bps: u64,
    /// Les erreurs (entrée, sortie, CRC), cumulées.
    pub errors: u64,
    pub crc: u64,
}

/// `show interface`.
pub fn interfaces(v: &Value) -> Vec<Iface> {
    rows(v, "TABLE_interface", "ROW_interface")
        .into_iter()
        .map(|r| {
            let state = s(r, &["state", "svi_line_proto"]).to_ascii_lowercase();
            let admin = s(r, &["admin_state", "svi_admin_state"]).to_ascii_lowercase();
            // eth_bw : en kbit/s ; sinon « 25 Gb/s ».
            let speed = n(r, &["eth_bw"])
                .map(|k| (k * 1000.0) as u64)
                .filter(|x| *x > 0)
                .unwrap_or_else(|| speed_text(&s(r, &["eth_speed"])));
            let ierr = n(r, &["eth_inerr"]).unwrap_or(0.0) as u64;
            let oerr = n(r, &["eth_outerr"]).unwrap_or(0.0) as u64;
            let crc = n(r, &["eth_crc"]).unwrap_or(0.0) as u64;
            Iface {
                name: short_if(&s(r, &["interface"])),
                up: state == "up",
                admin_up: admin.is_empty() || admin == "up",
                desc: s(r, &["desc"]),
                speed,
                mtu: n(r, &["eth_mtu", "svi_mtu"]).unwrap_or(0.0) as u32,
                in_bps: n(r, &["eth_inrate1_bits", "eth_inrate_bits"]).unwrap_or(0.0) as u64,
                out_bps: n(r, &["eth_outrate1_bits", "eth_outrate_bits"]).unwrap_or(0.0) as u64,
                errors: ierr + oerr,
                crc,
            }
        })
        .collect()
}

/// « 25 Gb/s », « 25G », « 1000 Mb/s », « auto » → bit/s.
pub fn speed_text(t: &str) -> u64 {
    let t = t.trim().to_ascii_lowercase().replace(' ', "");
    let num: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let Ok(x) = num.parse::<f64>() else { return 0 };
    let rest = &t[num.len()..];
    let mul = if rest.starts_with('g') {
        1e9
    } else if rest.starts_with('m') {
        1e6
    } else if rest.starts_with('k') {
        1e3
    } else if rest.is_empty() {
        1e6
    } else {
        1.0
    };
    (x * mul) as u64
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    pub name: String,
    pub vlan: String,
    pub state: String,
    pub kind: String,
    pub duplex: String,
}

/// `show interface status` : le VLAN et le module de chaque port.
pub fn status(v: &Value) -> Vec<Status> {
    rows(v, "TABLE_interface", "ROW_interface")
        .into_iter()
        .map(|r| Status {
            name: short_if(&s(r, &["interface"])),
            vlan: s(r, &["vlan"]),
            state: s(r, &["state"]),
            kind: s(r, &["type"]),
            duplex: s(r, &["duplex"]),
        })
        .collect()
}

/// Un VLAN de `show vlan brief` : son n°, son nom, son état, ses ports.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct VlanDef {
    pub id: u32,
    pub name: String,
    /// active, suspend, shutdown…
    pub state: String,
    pub ports: Vec<String>,
}

/// `show vlan brief`.
pub fn vlans(v: &Value) -> Vec<VlanDef> {
    let mut r = rows(v, "TABLE_vlanbriefxbrief", "ROW_vlanbriefxbrief");
    if r.is_empty() {
        r = all_rows(v);
    }
    r.into_iter()
        .filter_map(|r| {
            let id = n(r, &["vlanshowbr-vlanid", "vlanshowbr-vlanid-utf", "vlan-id", "vlanid"])? as u32;
            let shut = s(r, &["vlanshowbr-shutstate"]) == "shutdown";
            Some(VlanDef {
                id,
                name: s(r, &["vlanshowbr-vlanname", "vlan-name", "name"]),
                state: if shut {
                    "shutdown".into()
                } else {
                    s(r, &["vlanshowbr-vlanstate", "state"])
                },
                ports: if_list(&s(r, &["vlanshowplist-ifidx", "ifidx"])),
            })
        })
        .filter(|x| (1..=4094).contains(&x.id))
        .collect()
}

/// Une liste d'interfaces de NX-OS (`Ethernet1/1-4,Ethernet1/6, port-channel10`) en noms
/// courts, un par port.
pub fn if_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for x in text.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        let name = short_if(x);
        // Une plage sur le dernier numéro : Eth1/1-4.
        if let Some((head, last)) = name.rsplit_once('-') {
            let cut = head.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
            if let (Ok(a), Ok(b)) = (head[cut..].parse::<u32>(), last.parse::<u32>()) {
                if a <= b && b - a < 1024 {
                    out.extend((a..=b).map(|k| format!("{}{k}", &head[..cut])));
                    continue;
                }
            }
        }
        out.push(name);
    }
    out
}

/// Un VLAN dans une liste de NX-OS (`1,10-20,4094` ; `none` : aucun ; `all` : tous).
pub fn in_list(list: &str, id: u32) -> bool {
    let l = list.trim().to_ascii_lowercase();
    if l == "all" {
        return true;
    }
    l.split(',').map(str::trim).any(|x| match x.split_once('-') {
        Some((a, b)) => match (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
            (Ok(a), Ok(b)) => (a..=b).contains(&id),
            _ => false,
        },
        None => x.parse::<u32>() == Ok(id),
    })
}

/// Un port en trunk : son VLAN natif, les VLAN permis.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Trunk {
    pub name: String,
    pub native: u32,
    pub allowed: String,
}

/// `show interface trunk`.
pub fn trunks(v: &Value) -> Vec<Trunk> {
    let mut out: Vec<Trunk> = rows(v, "TABLE_interface", "ROW_interface")
        .into_iter()
        .map(|r| Trunk {
            name: short_if(&s(r, &["interface", "if_name"])),
            native: n(r, &["native", "native_vlan"]).unwrap_or(1.0) as u32,
            allowed: String::new(),
        })
        .filter(|t| !t.name.is_empty())
        .collect();
    for r in rows(v, "TABLE_allowed_vlans", "ROW_allowed_vlans") {
        let name = short_if(&s(r, &["interface", "if_name"]));
        let allowed = s(r, &["allowedvlans", "allowed_vlans", "vlans_allowed"]);
        match out.iter_mut().find(|t| t.name == name) {
            Some(t) => t.allowed = allowed,
            None if !name.is_empty() => out.push(Trunk {
                name,
                native: 1,
                allowed,
            }),
            None => {}
        }
    }
    out
}

/// La configuration d'un port (`show running-config interface …`), ce qui y est écrit ; le reste
/// est la valeur par défaut de NX-OS.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortCfg {
    pub desc: String,
    pub shutdown: bool,
    /// access, trunk, routed (`no switchport`) ; vide : par défaut (accès).
    pub mode: String,
    pub access_vlan: Option<u32>,
    pub native_vlan: Option<u32>,
    /// Les VLAN permis sur un trunk (`add` réunis) ; vide : tous.
    pub allowed: String,
    pub mtu: Option<u32>,
    pub speed: String,
    pub duplex: String,
    pub fec: String,
    /// L'agrégat (`channel-group N mode M`).
    pub channel: Option<u32>,
    pub channel_mode: String,
    /// Les politiques : « qos input NOM »…
    pub policies: Vec<String>,
    pub ptp: bool,
    /// Les réglages PTP du port (`ptp announce interval 0`…).
    pub ptp_opts: Vec<String>,
    pub ip: Vec<String>,
    pub vrf: String,
    pub pim: bool,
    /// Les réglages spanning-tree (`port type edge`…).
    pub stp: Vec<String>,
    /// LLDP coupé dans un sens : transmit, receive.
    pub lldp_off: Vec<String>,
}

/// Lit le bloc `interface …` d'une configuration.
pub fn port_cfg(text: &str) -> PortCfg {
    let mut c = PortCfg::default();
    let mut inside = false;
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            inside = line.trim_start().starts_with("interface ");
            continue;
        }
        if !inside {
            continue;
        }
        let l = line.trim();
        let w: Vec<&str> = l.split_whitespace().collect();
        let rest = |k: usize| w.get(k..).map(|x| x.join(" ")).unwrap_or_default();
        let num = |k: usize| w.get(k).and_then(|x| x.parse::<u32>().ok());
        match w.as_slice() {
            ["description", ..] => c.desc = l["description".len()..].trim().to_string(),
            ["shutdown"] => c.shutdown = true,
            ["no", "shutdown"] => c.shutdown = false,
            ["no", "switchport"] => c.mode = "routed".into(),
            ["switchport", "mode", m, ..] => c.mode = m.to_string(),
            ["switchport", "access", "vlan", ..] => c.access_vlan = num(3),
            ["switchport", "trunk", "native", "vlan", ..] => c.native_vlan = num(4),
            ["switchport", "trunk", "allowed", "vlan", "add", ..] => {
                if !c.allowed.is_empty() {
                    c.allowed.push(',');
                }
                c.allowed.push_str(&rest(5));
            }
            ["switchport", "trunk", "allowed", "vlan", ..] => c.allowed = rest(4),
            ["mtu", ..] => c.mtu = num(1),
            ["speed", x, ..] => c.speed = x.to_string(),
            ["duplex", x, ..] => c.duplex = x.to_string(),
            ["fec", x, ..] => c.fec = x.to_string(),
            ["channel-group", ..] => {
                c.channel = num(1);
                if w.get(2) == Some(&"mode") {
                    c.channel_mode = rest(3);
                }
            }
            ["service-policy", ..] => {
                // service-policy [type qos|queuing] input|output NOM
                let t = if w.get(1) == Some(&"type") { w.get(2).copied() } else { None };
                let k = if t.is_some() { 3 } else { 1 };
                c.policies.push([t.unwrap_or("qos"), &rest(k)].join(" "));
            }
            ["ptp"] => c.ptp = true,
            ["ptp", ..] => {
                c.ptp = true;
                c.ptp_opts.push(rest(1));
            }
            ["ip", "address", ..] | ["ipv6", "address", ..] => c.ip.push(rest(2)),
            ["vrf", "member", ..] => c.vrf = rest(2),
            ["ip", "pim", "sparse-mode"] => c.pim = true,
            ["spanning-tree", ..] => c.stp.push(rest(1)),
            ["no", "lldp", x] => c.lldp_off.push(x.to_string()),
            _ => {}
        }
    }
    c
}

/// Une configuration lue sans ses secrets : le mot après `password`, `secret`, `key`,
/// `community` (après son type, un chiffre), les empreintes (`$5$…`) et les clés en hexadécimal
/// (`0x…`) deviennent `******` ; les descriptions restent telles quelles.
pub fn mask_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        if line.trim_start().starts_with("description ") {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        out.push_str(&line[..indent]);
        let mut words: Vec<String> = Vec::new();
        let mut hide = false;
        for w in line.split_whitespace() {
            let lw = w.to_ascii_lowercase();
            if hide && w.len() == 1 && w.chars().all(|c| c.is_ascii_digit()) {
                words.push(w.to_string());
                continue;
            }
            let secret = hide
                || w.starts_with('$')
                || (lw.starts_with("0x") && w.len() > 10);
            words.push(if secret { "******".into() } else { w.to_string() });
            hide = matches!(lw.as_str(), "password" | "secret" | "key" | "community")
                && !secret;
        }
        out.push_str(&words.join(" "));
        out.push('\n');
    }
    out
}

/// `show interface counters errors` : les erreurs cumulées de chaque port.
pub fn errors(v: &Value) -> Vec<(String, u64)> {
    rows(v, "TABLE_interface", "ROW_interface")
        .into_iter()
        .map(|r| {
            let sum: f64 = [
                "eth_fcs_err",
                "eth_xmit_err",
                "eth_rcv_err",
                "eth_align_err",
                "eth_undersize",
            ]
            .iter()
            .filter_map(|k| n(r, &[k]))
            .sum();
            (short_if(&s(r, &["interface"])), sum as u64)
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    pub group: Ipv4Addr,
    pub vlan: String,
    /// La source (IGMPv3 ou route (S,G)), si elle est connue.
    pub source: Option<Ipv4Addr>,
    /// Le port d'où vient le flux (route multicast).
    pub iif: String,
    /// Les ports abonnés.
    pub ports: Vec<String>,
}

const GROUP_KEYS: [&str; 6] = [
    "groupaddr",
    "group_addr",
    "group-addr",
    "group",
    "grp_addr",
    "mcast-group",
];
const SOURCE_KEYS: [&str; 6] = [
    "srcaddr",
    "source_addr",
    "source-addr",
    "source",
    "src_addr",
    "sourceaddr",
];
const PORT_KEYS: [&str; 8] = [
    "port",
    "ports",
    "if_name",
    "ifname",
    "port_name",
    "oif-name",
    "oif_name",
    "interface",
];
const VLAN_KEYS: [&str; 4] = ["vlanid", "vlan_id", "vlan", "bd"];

/// `show ip igmp snooping groups` (et `show ip mroute`) : les groupes, leurs ports. Les deux
/// sorties changent de forme d'une version à l'autre : tout objet qui porte une adresse de groupe
/// est un groupe ; ses ports, ceux qu'il contient.
pub fn groups(v: &Value) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    fn ports_in(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if PORT_KEYS.contains(&k.as_str()) {
                        if let Value::String(t) = x {
                            for p in t.split([',', ' ']).map(str::trim).filter(|p| !p.is_empty()) {
                                let p = short_if(p);
                                if (p.starts_with("Eth") || p.starts_with("Po"))
                                    && !out.contains(&p)
                                {
                                    out.push(p);
                                }
                            }
                        }
                    }
                    ports_in(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| ports_in(x, out)),
            _ => {}
        }
    }
    fn walk(v: &Value, vlan: &str, out: &mut Vec<Group>) {
        match v {
            Value::Object(m) => {
                let vl = s(v, &VLAN_KEYS);
                let vlan = if vl.is_empty() { vlan.to_string() } else { vl };
                if let Some(g) = ip(&s(v, &GROUP_KEYS)).filter(|g| g.is_multicast()) {
                    let source = ip(&s(v, &SOURCE_KEYS))
                        .filter(|x| !x.is_unspecified() && !x.is_multicast());
                    // Une source plus bas (IGMPv3) : la première.
                    let source = source.or_else(|| {
                        ip(&deep(v, &SOURCE_KEYS))
                            .filter(|x| !x.is_unspecified() && !x.is_multicast())
                    });
                    let mut ports = Vec::new();
                    ports_in(v, &mut ports);
                    let iif = short_if(&deep(v, &["route-iif", "iif", "incoming_if", "rpf-iif"]));
                    ports.retain(|p| *p != iif);
                    if let Some(x) = out.iter_mut().find(|x| x.group == g && x.vlan == vlan) {
                        for p in ports {
                            if !x.ports.contains(&p) {
                                x.ports.push(p);
                            }
                        }
                        x.source = x.source.or(source);
                        if x.iif.is_empty() {
                            x.iif = iif;
                        }
                    } else {
                        out.push(Group {
                            group: g,
                            vlan,
                            source,
                            iif,
                            ports,
                        });
                    }
                    return;
                }
                for x in m.values() {
                    walk(x, &vlan, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, vlan, out)),
            _ => {}
        }
    }
    walk(v, "", &mut out);
    out
}

/// Les routes multicast (`show ip mroute`), réunies par groupe : la source et le port d'entrée.
pub fn merge_routes(groups: &mut Vec<Group>, routes: Vec<Group>) {
    for r in routes {
        match groups.iter_mut().find(|g| g.group == r.group) {
            Some(g) => {
                g.source = g.source.or(r.source);
                if g.iif.is_empty() {
                    g.iif = r.iif;
                }
            }
            None => groups.push(r),
        }
    }
}

/// L'horloge PTP du switch : `show ptp clock`, `show ptp parent`, les ports de `show ptp brief`.
/// Les noms des champs sont ceux de NX-OS 9.3 et 10.x (`domain-id`, `mean-path-delay-to-master`,
/// `gm-id`, `gm-class`…), avec quelques variantes plus anciennes.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ptp {
    /// « on » (PTP répond), « off » (commande refusée : `feature ptp` absente), « unread » (une
    /// réponse illisible), « » (pas encore lu).
    pub status: String,
    /// « Boundary », « Transparent »…
    pub clock: String,
    pub domain: String,
    pub clock_id: String,
    /// L'état de l'horloge, s'il est dit (`clock-state`, NX-OS 10.x).
    pub state: String,
    pub priority1: String,
    pub priority2: String,
    /// Le nombre de sauts jusqu'au grandmaster.
    pub steps: Option<u32>,
    /// Le parent (l'horloge d'où vient le temps).
    pub parent: String,
    pub grandmaster: String,
    pub gm_class: String,
    pub gm_accuracy: String,
    pub gm_priority1: String,
    pub gm_priority2: String,
    /// La source du temps du grandmaster (`show ptp time-property` : « 0x20(GPS) »…).
    pub time_source: String,
    pub time_traceable: Option<bool>,
    /// L'écart au maître (ns), si un port est esclave.
    pub offset_ns: Option<f64>,
    pub delay_ns: Option<f64>,
    /// L'état de chaque port : (port, « Master », « Slave », « Passive », « Disabled »…).
    pub ports: Vec<(String, String)>,
}

/// Les noms d'interface de `show ptp brief` selon les versions : `ptp-ifindex` sur NX-OS 9.3 et
/// 10.x (malgré son nom, « Eth1/1 »).
const PTP_IF: &[&str] = &[
    "ptp-ifindex",
    "ptp_ifindex",
    "intf-name",
    "interface_name",
    "ptp-ifname",
    "ifname",
    "interface",
    "port",
];
const PTP_STATE: &[&str] = &["state", "port-state", "port_state", "ptp-state"];

/// `show ptp brief` : l'état de chaque port PTP, et le nombre de lignes illisibles. NX-OS donne
/// des lignes (`ROW_ptp: [{ptp-ifindex, state}]`) ou, sur certaines versions, des colonnes
/// (`ROW_ptp: {ptp-ifindex: [...], state: [...]}`).
pub fn ptp_brief(v: &Value) -> (Vec<(String, String)>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    for r in all_rows(v) {
        let col = |keys: &[&str]| keys.iter().find_map(|k| r[*k].as_array());
        if let (Some(ifs), Some(sts)) = (col(PTP_IF), col(PTP_STATE)) {
            for (i, st) in ifs.iter().zip(sts) {
                match (i.as_str(), st.as_str()) {
                    (Some(i), Some(st)) if !i.trim().is_empty() && !st.trim().is_empty() => {
                        out.push((short_if(i), port_state(st)))
                    }
                    _ => bad += 1,
                }
            }
            bad += ifs.len().abs_diff(sts.len());
            continue;
        }
        let p = short_if(&s(r, PTP_IF));
        let st = s(r, PTP_STATE);
        if p.is_empty() || st.is_empty() {
            bad += 1;
        } else {
            out.push((p, port_state(&st)));
        }
    }
    (out, bad)
}

/// `show ptp brief` en texte (une version qui ne sait pas le dire en JSON) : les lignes
/// « Eth1/1   Master ».
pub fn ptp_brief_text(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (p, st) = (w.next()?, w.next()?);
            let p = short_if(p);
            (p.starts_with("Eth") && w.next().is_none() && st.chars().all(|c| c.is_ascii_alphabetic() || c == '-' || c == '_'))
                .then(|| (p, port_state(st)))
        })
        .collect()
}

/// `show ptp brief` : l'état de chaque port PTP.
#[cfg(test)]
pub fn ptp_ports(v: &Value) -> Vec<(String, String)> {
    ptp_brief(v).0
}

/// Un état de port PTP écrit d'une seule façon : « master » → « Master », « pre_master » →
/// « Pre-master ».
pub fn port_state(t: &str) -> String {
    title(&t.trim().replace(['_', ' '], "-"))
}

fn title(t: &str) -> String {
    let l = t.to_ascii_lowercase();
    let mut c = l.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

/// Un message de NX-OS qui dit que PTP n'est pas là (`feature ptp` absente : les commandes
/// `show ptp` n'existent pas).
pub fn ptp_refused(text: &str) -> bool {
    let l = text.to_ascii_lowercase();
    l.contains("invalid command") || l.contains("not enabled") || l.contains("feature ptp")
}

/// `show ptp clock`, `show ptp parent` et `show ptp time-property`, avec les ports de
/// `show ptp brief`.
pub fn ptp(clock: &Value, parent: &Value, time: &Value, ports: Vec<(String, String)>) -> Ptp {
    let ctype = s(clock, &["device-type", "clock-type", "clock_type", "type"]);
    let clock_kind = match ctype.to_ascii_lowercase().as_str() {
        "" | "bc" => "Boundary".to_string(),
        "tc" | "e2e-tc" | "p2p-tc" => "Transparent".to_string(),
        "oc" => "Ordinary".to_string(),
        x => title(x.split_whitespace().next().unwrap_or("Boundary")),
    };
    let num = |v: &Value, keys: &[&str]| {
        s(v, keys)
            .split_whitespace()
            .next()
            .and_then(|x| x.parse::<f64>().ok())
    };
    Ptp {
        status: if clock.is_object() || parent.is_object() {
            "on".into()
        } else {
            String::new()
        },
        clock: clock_kind,
        domain: s(clock, &["domain-id", "domain", "clock-domain", "clock_domain"]),
        clock_id: s(clock, &["clock-id", "clock_id", "local-clock-id"]),
        state: title(&s(clock, &["clock-state", "clock_state"])),
        priority1: s(clock, &["priority1"]),
        priority2: s(clock, &["priority2"]),
        steps: num(clock, &["steps-removed", "steps_removed"]).map(|x| x as u32),
        parent: s(parent, &["clock-id", "parent-clock-id", "parent-id"]),
        grandmaster: s(
            parent,
            &["gm-id", "gm-clock-id", "gm_clock_id", "grandmaster-clock-id", "gm-identity"],
        ),
        gm_class: s(parent, &["gm-class", "gm-clock-quality-class"]),
        gm_accuracy: s(parent, &["gm-accuracy", "gm-clock-quality-accuracy"]),
        gm_priority1: s(parent, &["gm-priority1"]),
        gm_priority2: s(parent, &["gm-priority2"]),
        time_source: s(time, &["time-source", "time_source"]),
        time_traceable: match s(time, &["time-traceable", "time_traceable"]).as_str() {
            "1" | "true" | "TRUE" => Some(true),
            "0" | "false" | "FALSE" => Some(false),
            _ => None,
        },
        offset_ns: num(clock, &["offset-from-master", "offset_from_master", "offset"]),
        delay_ns: num(
            clock,
            &["mean-path-delay-to-master", "mean-path-delay", "mean_path_delay", "mean-delay"],
        ),
        ports,
    }
}

/// Une correction de l'horloge (`show ptp corrections`) : le port esclave, l'heure du switch
/// (`sup-time`, sert à reconnaître les nouvelles), l'écart corrigé et le délai moyen (ns).
#[derive(Clone, Debug, PartialEq)]
pub struct Correction {
    pub port: String,
    pub time: String,
    pub offset: f64,
    pub delay: Option<f64>,
}

/// `show ptp corrections` : les dernières corrections (`TABLE_ptp` / `ROW_ptp` : `intf-name`,
/// `sup-time`, `correction-val`, `mean-path-delay`).
pub fn corrections(v: &Value) -> Vec<Correction> {
    all_rows(v)
        .into_iter()
        .filter_map(|r| {
            Some(Correction {
                port: short_if(&s(r, &["intf-name", "ptp-ifindex", "interface"])),
                time: s(r, &["sup-time", "sup_time"]),
                offset: n(r, &["correction-val", "correction_val"])?,
                delay: n(r, &["mean-path-delay", "mean_path_delay"]),
            })
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Neighbor {
    /// Le port de ce switch.
    pub local: String,
    pub name: String,
    pub port: String,
    pub chassis: String,
    pub mgmt: Option<Ipv4Addr>,
    pub desc: String,
}

/// `show lldp neighbors detail`.
pub fn lldp(v: &Value) -> Vec<Neighbor> {
    all_rows(v)
        .into_iter()
        .filter_map(|r| {
            let local = short_if(&s(r, &["l_port_id", "local_port_id", "local_port"]));
            if local.is_empty() {
                return None;
            }
            Some(Neighbor {
                local,
                name: s(r, &["sys_name", "system_name"]),
                port: short_if(&s(r, &["port_id", "remote_port_id"])),
                chassis: s(r, &["chassis_id"]),
                mgmt: ip(&s(
                    r,
                    &["mgmt_addr", "mgmt_addr_ipv4", "management_address"],
                )),
                desc: s(r, &["sys_desc", "system_description"]),
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MacEntry {
    pub mac: String,
    pub vlan: String,
    pub port: String,
}

/// `show mac address-table`.
pub fn macs(v: &Value) -> Vec<MacEntry> {
    all_rows(v)
        .into_iter()
        .filter_map(|r| {
            let m = mac(&s(r, &["disp_mac_addr", "mac_addr", "mac"]))?;
            let port = short_if(&s(r, &["disp_port", "port", "disp_ports"]));
            (!port.is_empty()).then(|| MacEntry {
                mac: m,
                vlan: s(r, &["disp_vlan", "vlan"]),
                port,
            })
        })
        .collect()
}

/// Un bail vu par le DHCP snooping.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Binding {
    pub mac: String,
    pub ip: Ipv4Addr,
    pub vlan: String,
    pub port: String,
}

/// `show ip dhcp snooping binding` : les baux donnés par un serveur DHCP (type `dhcp-snoop`) ;
/// les entrées statiques (`ip source binding`) ne sont pas du DHCP.
pub fn dhcp_bindings(v: &Value) -> Vec<Binding> {
    all_rows(v)
        .into_iter()
        .filter_map(|r| {
            let kind = s(r, &["type", "binding-type", "binding_type"]).to_ascii_lowercase();
            let lease = s(
                r,
                &[
                    "lease-sec",
                    "lease_sec",
                    "lease-secs",
                    "lease_secs",
                    "lease",
                ],
            );
            let dhcp = if kind.is_empty() {
                lease.parse::<u64>().is_ok_and(|l| l > 0)
            } else {
                kind.contains("dhcp")
            };
            if !dhcp {
                return None;
            }
            Some(Binding {
                mac: mac(&s(r, &["mac-addr", "mac_addr", "macaddr", "mac"]))?,
                ip: ip(&s(r, &["ip-addr", "ip_addr", "ipaddr", "ip"]))?,
                vlan: s(r, &["vlan-id", "vlan_id", "vlan"]),
                port: short_if(&s(r, &["interface", "if-name", "if_name", "intf"])),
            })
        })
        .collect()
}

/// `show system resources` : le CPU utilisé (%), la mémoire utilisée (%).
pub fn resources(v: &Value) -> (Option<f64>, Option<f64>) {
    let idle = n(v, &["cpu_state_idle"]);
    let cpu = idle.map(|i| (100.0 - i).clamp(0.0, 100.0)).or_else(|| {
        let u = n(v, &["cpu_state_user"])?;
        Some(u + n(v, &["cpu_state_kernel"]).unwrap_or(0.0))
    });
    let mem = match (n(v, &["memory_usage_used"]), n(v, &["memory_usage_total"])) {
        (Some(u), Some(t)) if t > 0.0 => Some(u / t * 100.0),
        _ => None,
    };
    (cpu, mem)
}

/// `show environment temperature` : la plus haute des sondes (°C).
pub fn temperature(v: &Value) -> Option<f64> {
    all_rows(v)
        .into_iter()
        .filter_map(|r| n(r, &["curtemp", "temperature"]))
        .fold(None, |m, t| Some(m.map_or(t, |x: f64| x.max(t))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(name: &str) -> Value {
        let text = match name {
            "version" => include_str!("../tests/fixtures/show_version.json"),
            "interface" => include_str!("../tests/fixtures/show_interface.json"),
            "status" => include_str!("../tests/fixtures/show_interface_status.json"),
            "errors" => include_str!("../tests/fixtures/show_interface_counters_errors.json"),
            "igmp" => include_str!("../tests/fixtures/show_ip_igmp_snooping_groups.json"),
            "mroute" => include_str!("../tests/fixtures/show_ip_mroute.json"),
            "ptp_brief" => include_str!("../tests/fixtures/show_ptp_brief.json"),
            "ptp_corrections" => include_str!("../tests/fixtures/show_ptp_corrections.json"),
            "ptp_time" => include_str!("../tests/fixtures/show_ptp_time_property.json"),
            "ptp_brief_columns" => include_str!("../tests/fixtures/show_ptp_brief_columns.json"),
            "ptp_brief_one" => include_str!("../tests/fixtures/show_ptp_brief_one.json"),
            "ptp_clock_old" => include_str!("../tests/fixtures/show_ptp_clock_old.json"),
            "ptp_parent_old" => include_str!("../tests/fixtures/show_ptp_parent_old.json"),
            "ptp_clock" => include_str!("../tests/fixtures/show_ptp_clock.json"),
            "ptp_parent" => include_str!("../tests/fixtures/show_ptp_parent.json"),
            "lldp" => include_str!("../tests/fixtures/show_lldp_neighbors_detail.json"),
            "mac" => include_str!("../tests/fixtures/show_mac_address_table.json"),
            "resources" => include_str!("../tests/fixtures/show_system_resources.json"),
            "temperature" => include_str!("../tests/fixtures/show_environment_temperature.json"),
            "snooping" => include_str!("../tests/fixtures/show_ip_dhcp_snooping_binding.json"),
            "vlan" => include_str!("../tests/fixtures/show_vlan_brief.json"),
            "trunk" => include_str!("../tests/fixtures/show_interface_trunk.json"),
            _ => unreachable!(),
        };
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn vlans_and_trunks() {
        let v = vlans(&fx("vlan"));
        let ids: Vec<(u32, &str, &str)> = v.iter().map(|x| (x.id, x.name.as_str(), x.state.as_str())).collect();
        assert_eq!(
            ids,
            [(1, "default", "active"), (110, "MEDIA-A", "active"), (130, "PTP", "suspend"), (999, "VLAN0999", "shutdown")]
        );
        assert_eq!(v[1].ports, ["Eth1/1", "Eth1/9", "Eth1/49"]);
        assert_eq!(v[3].ports, ["Eth1/30", "Eth1/31", "Eth1/32"]);
        assert!(v[2].ports.is_empty());
        let t = trunks(&fx("trunk"));
        assert_eq!(
            t,
            [Trunk {
                name: "Eth1/49".into(),
                native: 1,
                allowed: "1,110,130".into()
            }]
        );
        assert!(in_list("1,110-120", 115) && in_list("all", 7) && !in_list("none", 1) && !in_list("1,110", 11));
        assert_eq!(if_list("Ethernet1/1-3, port-channel10"), ["Eth1/1", "Eth1/2", "Eth1/3", "Po10"]);
        assert!(vlans(&Value::Null).is_empty() && trunks(&Value::Null).is_empty());
    }

    #[test]
    fn a_port_config() {
        let text = [
            "!Command: show running-config interface Ethernet1/49",
            "!Time: x",
            "",
            "version 10.4(3)",
            "",
            "interface Ethernet1/49",
            "  description SPINE-A Eth1/1",
            "  switchport mode trunk",
            "  switchport trunk native vlan 5",
            "  switchport trunk allowed vlan 1,110",
            "  switchport trunk allowed vlan add 130-131",
            "  mtu 9216",
            "  speed 100000",
            "  channel-group 10 mode active",
            "  service-policy type qos input ST2110-IN",
            "  service-policy output OUT",
            "  ptp",
            "  ptp announce interval 0",
            "  spanning-tree port type network",
            "  no lldp transmit",
            "  shutdown",
        ]
        .join("\n");
        let c = port_cfg(&text);
        assert_eq!(c.desc, "SPINE-A Eth1/1");
        assert_eq!((c.mode.as_str(), c.native_vlan, c.allowed.as_str()), ("trunk", Some(5), "1,110,130-131"));
        assert_eq!((c.mtu, c.speed.as_str(), c.channel, c.channel_mode.as_str()), (Some(9216), "100000", Some(10), "active"));
        assert_eq!(c.policies, ["qos input ST2110-IN", "qos output OUT"]);
        assert!(c.ptp && c.shutdown);
        assert_eq!((c.ptp_opts.as_slice(), c.stp.as_slice(), c.lldp_off.as_slice()), (&["announce interval 0".to_string()][..], &["port type network".to_string()][..], &["transmit".to_string()][..]));
        let r = port_cfg("interface Ethernet1/2\n  no switchport\n  ip address 10.1.1.1/30\n  ip pim sparse-mode\n  vrf member media\n");
        assert_eq!((r.mode.as_str(), r.ip.as_slice(), r.pim, r.vrf.as_str()), ("routed", &["10.1.1.1/30".to_string()][..], true, "media"));
        assert_eq!(port_cfg(""), PortCfg::default());
    }

    #[test]
    fn secrets_masked() {
        let c = "username admin password 5 $5$AB$xyz  role network-admin\n\
                 snmp-server user admin network-admin auth md5 0x7b1d6f0c0a8e44b2 priv 0x2e9f4a1b7c3d5e6f localizedkey\n\
                 snmp-server community strata-ro group network-operator\n  key-chain x\n  description KEY RACK\n";
        let m = mask_secrets(c);
        assert_eq!(
            m,
            "username admin password 5 ****** role network-admin\n\
             snmp-server user admin network-admin auth md5 ****** priv ****** localizedkey\n\
             snmp-server community ****** group network-operator\n  key-chain x\n  description KEY RACK\n"
        );
    }

    #[test]
    fn helpers() {
        assert_eq!(short_if("Ethernet1/7"), "Eth1/7");
        assert_eq!(short_if("Eth1/49"), "Eth1/49");
        assert_eq!(short_if("port-channel10"), "Po10");
        assert_eq!(short_if("mgmt0"), "mgmt0");
        assert_eq!(mac("0800.46a1.0111").as_deref(), Some("08:00:46:a1:01:11"));
        assert_eq!(
            mac("08-00-46-A1-01-11").as_deref(),
            Some("08:00:46:a1:01:11")
        );
        assert_eq!(mac("nope"), None);
        assert_eq!(speed_text("25 Gb/s"), 25_000_000_000);
        assert_eq!(speed_text("100G"), 100_000_000_000);
        assert_eq!(speed_text("1000 Mb/s"), 1_000_000_000);
        assert_eq!(speed_text("auto"), 0);
        let one = serde_json::json!({"TABLE_x": {"ROW_x": {"a": 1}}});
        assert_eq!(rows(&one, "TABLE_x", "ROW_x").len(), 1);
    }

    #[test]
    fn show_version() {
        let v = version(&fx("version"));
        assert_eq!(v.hostname, "LEAF-A1");
        assert_eq!(v.model, "Nexus 93180YC-FX3");
        assert_eq!(v.os, "10.4(3)");
        assert_eq!(v.serial, "FDO2541A0BC");
        assert_eq!(v.uptime, ((41 * 24 + 3) * 60 + 12) * 60 + 5);
    }

    #[test]
    fn show_interface() {
        let l = interfaces(&fx("interface"));
        assert_eq!(l.len(), 5);
        let e1 = &l[0];
        assert_eq!(
            (e1.name.as_str(), e1.up, e1.admin_up, e1.speed),
            ("Eth1/1", true, true, 25_000_000_000)
        );
        assert_eq!(
            (e1.in_bps, e1.out_bps, e1.mtu),
            (9_214_682_112, 14_801_233_920, 9216)
        );
        assert_eq!(e1.desc, "STRATA-01");
        let e4 = &l[1];
        assert_eq!(
            (e4.name.as_str(), e4.up, e4.errors, e4.crc),
            ("Eth1/9", true, 1284, 1284)
        );
        let down = &l[2];
        assert_eq!((down.up, down.admin_up), (false, false));
        assert_eq!(l[3].speed, 100_000_000_000);
        assert_eq!(l[4].name, "mgmt0");
        let st = status(&fx("status"));
        assert_eq!(
            (st[0].name.as_str(), st[0].vlan.as_str()),
            ("Eth1/1", "110")
        );
        assert_eq!(st[2].vlan, "trunk");
        let err = errors(&fx("errors"));
        assert_eq!(
            err,
            vec![
                ("Eth1/1".into(), 0),
                ("Eth1/9".into(), 1284),
                ("Eth1/4".into(), 12)
            ]
        );
    }

    #[test]
    fn show_igmp_and_mroute() {
        let mut g = groups(&fx("igmp"));
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].group, "239.21.23.1".parse::<Ipv4Addr>().unwrap());
        assert_eq!(g[0].vlan, "110");
        assert_eq!(g[0].ports, vec!["Eth1/1", "Eth1/5", "Eth1/8"]);
        assert_eq!(g[2].group, "239.10.2.1".parse::<Ipv4Addr>().unwrap());
        assert_eq!(g[2].source, Some("192.168.10.80".parse().unwrap()));
        let r = groups(&fx("mroute"));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].source, Some("192.168.10.31".parse().unwrap()));
        assert_eq!(r[0].iif, "Eth1/2");
        assert_eq!(r[0].ports, vec!["Eth1/1", "Eth1/5"]);
        merge_routes(&mut g, r);
        assert_eq!(g.len(), 4);
        assert_eq!(g[0].iif, "Eth1/2");
        assert_eq!(g[0].source, Some("192.168.10.31".parse().unwrap()));
    }

    /// Les formats réels de NX-OS 9.3 et 10.x (NX-API CLI Reference) : `ptp-ifindex`, l'état en
    /// minuscules, `domain-id`, `mean-path-delay-to-master`, `gm-id`.
    #[test]
    fn show_ptp() {
        let p = ptp(
            &fx("ptp_clock"),
            &fx("ptp_parent"),
            &fx("ptp_time"),
            ptp_ports(&fx("ptp_brief")),
        );
        assert_eq!((p.time_source.as_str(), p.time_traceable, p.gm_priority2.as_str()), ("0x20(GPS)", Some(true), "128"));
        let c = corrections(&fx("ptp_corrections"));
        assert_eq!(c.len(), 3);
        assert_eq!((c[2].port.as_str(), c[2].offset, c[2].delay), ("Eth1/49", -640.0, Some(414.0)));
        assert_eq!(c[0].time, "Tue Dec 15 17:20:41 2026 702517");
        assert!(corrections(&serde_json::json!({"ptp-end": "PTP-END"})).is_empty());
        assert_eq!((p.status.as_str(), p.clock.as_str(), p.domain.as_str()), ("on", "Boundary", "127"));
        assert_eq!(p.grandmaster, "ec:46:70:ff:fe:00:1a:2b");
        assert_eq!((p.gm_class.as_str(), p.parent.as_str(), p.steps), ("6", "00:3a:9c:ff:fe:21:00:01", Some(2)));
        assert_eq!((p.offset_ns, p.delay_ns, p.state.as_str()), (Some(-8.0), Some(412.0), "Locked"));
        assert_eq!(
            p.ports,
            vec![
                ("Eth1/1".into(), "Master".into()),
                ("Eth1/2".into(), "Master".into()),
                ("Eth1/3".into(), "Disabled".into()),
                ("Eth1/49".into(), "Slave".into())
            ]
        );
    }

    #[test]
    fn ptp_brief_in_every_shape() {
        // En colonnes (certaines versions), une seule ligne (un objet), en texte.
        assert_eq!(
            ptp_brief(&fx("ptp_brief_columns")),
            (
                vec![
                    ("Eth1/41".into(), "Slave".into()),
                    ("Eth1/42".into(), "Passive".into()),
                    ("Eth1/43".into(), "Pre-master".into())
                ],
                0
            )
        );
        assert_eq!(ptp_ports(&fx("ptp_brief_one")), vec![("Eth1/49".into(), "Slave".into())]);
        let text = "PTP port status\n-----------------------\nPort                  State\n--------------------- ------------\nEth1/1                Master\nEth1/49               Slave\n";
        assert_eq!(ptp_brief_text(text), vec![("Eth1/1".into(), "Master".into()), ("Eth1/49".into(), "Slave".into())]);
        // Une ligne sans port : comptée, pas inventée.
        assert_eq!(ptp_brief(&serde_json::json!({"TABLE_ptp": {"ROW_ptp": [{"state": "master"}]}})).1, 1);
        assert!(ptp_refused("% Invalid command at '^' marker."));
        assert!(!ptp_refused(text));
        // Les noms d'avant.
        let p = ptp(&fx("ptp_clock_old"), &fx("ptp_parent_old"), &Value::Null, vec![]);
        assert_eq!((p.domain.as_str(), p.offset_ns, p.delay_ns), ("0", Some(35.0), Some(120.0)));
        assert_eq!((p.grandmaster.as_str(), p.gm_class.as_str(), p.parent.as_str()), ("ec:46:70:ff:fe:00:1a:2b", "7", "00:3a:9c:ff:fe:21:00:01"));
        // Rien de lu : ni « on » ni ports.
        assert_eq!(ptp(&Value::Null, &Value::String("% Invalid command".into()), &Value::Null, vec![]).status, "");
    }

    #[test]
    fn show_lldp_mac_resources() {
        let l = lldp(&fx("lldp"));
        assert_eq!(l.len(), 2);
        assert_eq!(
            (l[0].local.as_str(), l[0].name.as_str(), l[0].port.as_str()),
            ("Eth1/49", "SPINE-A", "Eth1/1")
        );
        assert_eq!(l[0].mgmt, Some("10.0.0.2".parse().unwrap()));
        assert_eq!(l[1].name, "GM-PTP");
        let m = macs(&fx("mac"));
        assert_eq!(m.len(), 3);
        assert_eq!(
            m[0],
            MacEntry {
                mac: "3c:ec:ef:10:22:01".into(),
                vlan: "110".into(),
                port: "Eth1/1".into()
            }
        );
        assert_eq!(m[2].port, "Eth1/49");
        let (cpu, mem) = resources(&fx("resources"));
        assert_eq!(cpu.map(|c| c.round()), Some(18.0));
        assert_eq!(mem.map(|m| m.round()), Some(41.0));
        assert_eq!(temperature(&fx("temperature")), Some(41.0));
    }

    #[test]
    fn show_dhcp_snooping() {
        let b = dhcp_bindings(&fx("snooping"));
        // L'entrée statique n'est pas un bail DHCP.
        assert_eq!(b.len(), 2);
        assert_eq!(
            b[0],
            Binding {
                mac: "7c:2e:0d:11:4e:02".into(),
                ip: "10.0.0.121".parse().unwrap(),
                vlan: "10".into(),
                port: "Eth1/21".into()
            }
        );
        // Une seule ligne (un objet), noms des champs avec « _ », MAC à points, sans type.
        let one = serde_json::json!({"TABLE_binding": {"ROW_binding": {"mac_addr": "0800.46a1.0191",
            "ip_addr": "10.0.0.118", "lease_secs": "600", "vlan_id": "10", "if_name": "Ethernet1/3"}}});
        let b = dhcp_bindings(&one);
        assert_eq!(b.len(), 1);
        assert_eq!(
            (b[0].mac.as_str(), b[0].port.as_str()),
            ("08:00:46:a1:01:91", "Eth1/3")
        );
        // Le snooping absent (commande refusée) : rien.
        assert!(dhcp_bindings(&Value::Null).is_empty());
    }
}
