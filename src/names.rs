//! Les noms des équipements trouvés sur le réseau, sans être root : le DNS inverse (PTR, par le
//! résolveur du système), le mDNS (une question PTR `x.x.x.x.in-addr.arpa` vers 224.0.0.251:5353,
//! réponse en unicast, sur la carte du réseau) et le NetBIOS (« node status », UDP 137, les postes
//! Windows). Le sysName LLDP vu par les Nexus est rapproché ailleurs (`Inventory::lldp_names`).
//! Délais courts, requêtes en parallèle limitées, résultats gardés un moment.
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::{
    collections::{BTreeMap, HashMap},
    mem::MaybeUninit,
    net::{Ipv4Addr, SocketAddrV4},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Mutex,
    },
    time::{Duration, Instant},
};

use crate::{inventory::Net, scan::NetInfo};

/// D'où vient un nom trouvé. L'ordre est la priorité (le nom saisi à la main passe avant tout).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Src {
    Lldp,
    Dns,
    Mdns,
    Netbios,
}

impl Src {
    /// Les sources interrogées au scan (LLDP vient des switchs).
    pub const LOOKUPS: [Src; 3] = [Src::Dns, Src::Mdns, Src::Netbios];
}

/// Le nom montré : celui saisi à la main, sinon le meilleur trouvé (et sa source).
pub fn pick<'a>(manual: &'a str, found: &'a BTreeMap<Src, String>) -> (&'a str, Option<Src>) {
    if !manual.is_empty() {
        return (manual, None);
    }
    found
        .iter()
        .find(|(_, n)| !n.is_empty())
        .map(|(s, n)| (n.as_str(), Some(*s)))
        .unwrap_or(("", None))
}

/// Un nom d'hôte raccourci : sans le domaine (`cam-1.regie.lan` → `cam-1`), sans `.local`.
pub fn short(name: &str) -> String {
    let n = name.trim().trim_end_matches('.');
    if n.is_empty() || n.parse::<Ipv4Addr>().is_ok() {
        return String::new();
    }
    let n = n.split('.').next().unwrap_or("");
    n.chars().filter(|c| !c.is_control()).take(63).collect()
}

/// Ce qu'un scan a trouvé pour une adresse : un nom, ou rien (la question a eu une réponse
/// négative ou est restée sans réponse).
pub type Found = Vec<(Ipv4Addr, Src, Option<String>)>;

/// Garder un nom trouvé 30 min, une absence de nom 10 min.
const KEEP_FOUND: u64 = 30 * 60 * 1000;
const KEEP_NONE: u64 = 10 * 60 * 1000;
/// Le délai d'une question ; les questions en même temps.
const WAIT: Duration = Duration::from_millis(900);
const PARALLEL: usize = 16;

/// Une réponse gardée : jusqu'à quand, le nom.
type Kept = (u64, Option<String>);

/// Les réponses gardées, par (source, adresse).
#[derive(Default)]
pub struct Cache {
    m: Mutex<HashMap<(Src, Ipv4Addr), Kept>>,
}

/// Une recherche sur un réseau : (adresse du serveur, adresses) → noms trouvés.
type Lookup = dyn Fn(Ipv4Addr, &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> + Sync;

impl Cache {
    fn get(&self, src: Src, ip: Ipv4Addr, now: u64) -> Option<Option<String>> {
        self.m
            .lock()
            .unwrap()
            .get(&(src, ip))
            .filter(|(until, _)| *until > now)
            .map(|(_, n)| n.clone())
    }

    fn put(&self, src: Src, ip: Ipv4Addr, name: Option<String>, now: u64) {
        let until = now
            + if name.is_some() {
                KEEP_FOUND
            } else {
                KEEP_NONE
            };
        let mut m = self.m.lock().unwrap();
        m.retain(|_, (u, _)| *u > now);
        m.insert((src, ip), (until, name));
    }
}

/// Cherche les noms des adresses vues (sur leur réseau), par les trois sources à la fois.
pub fn discover(targets: &[(Net, Ipv4Addr)], nets: &[NetInfo], cache: &Cache, now: u64) -> Found {
    let mut out = Found::new();
    let mut ask: BTreeMap<Src, Vec<(Net, Ipv4Addr)>> = BTreeMap::new();
    for &(net, ip) in targets {
        for src in Src::LOOKUPS {
            match cache.get(src, ip, now) {
                Some(n) => out.push((ip, src, n)),
                None => ask.entry(src).or_default().push((net, ip)),
            }
        }
    }
    let local = |n: Net| nets.iter().find(|x| x.net == n).and_then(|x| x.ip);
    let per_net = |list: &[(Net, Ipv4Addr)], f: &Lookup| {
        let mut all = HashMap::new();
        for n in Net::ALL {
            let ips: Vec<Ipv4Addr> = list.iter().filter(|x| x.0 == n).map(|x| x.1).collect();
            if let (Some(l), false) = (local(n), ips.is_empty()) {
                all.extend(f(l, &ips));
            }
        }
        all
    };
    let empty = Vec::new();
    let dns_ips: Vec<Ipv4Addr> = ask
        .get(&Src::Dns)
        .unwrap_or(&empty)
        .iter()
        .map(|x| x.1)
        .collect();
    let (dns, mdns, nb) = std::thread::scope(|s| {
        let d = s.spawn(|| dns_all(&dns_ips));
        let m = s.spawn(|| per_net(ask.get(&Src::Mdns).unwrap_or(&empty), &mdns));
        let b = s.spawn(|| per_net(ask.get(&Src::Netbios).unwrap_or(&empty), &netbios));
        (
            d.join().unwrap_or_default(),
            m.join().unwrap_or_default(),
            b.join().unwrap_or_default(),
        )
    });
    for (src, got) in [(Src::Dns, dns), (Src::Mdns, mdns), (Src::Netbios, nb)] {
        for &(_, ip) in ask.get(&src).unwrap_or(&empty) {
            let name = got.get(&ip).cloned().filter(|n| !n.is_empty());
            cache.put(src, ip, name.clone(), now);
            out.push((ip, src, name));
        }
    }
    out
}

// ---------- DNS inverse (le résolveur du système) ----------

/// Les recherches encore en cours (un résolveur lent n'en accumule pas sans fin).
static INFLIGHT: AtomicUsize = AtomicUsize::new(0);

fn ptr(ip: Ipv4Addr) -> Option<String> {
    let sa = libc::sockaddr_in {
        sin_family: libc::AF_INET as libc::sa_family_t,
        sin_port: 0,
        sin_addr: libc::in_addr {
            s_addr: u32::from(ip).to_be(),
        },
        sin_zero: [0; 8],
    };
    let mut host = [0 as libc::c_char; 256];
    // SAFETY: une adresse IPv4 valide et un tampon de la taille donnée.
    let r = unsafe {
        libc::getnameinfo(
            &sa as *const libc::sockaddr_in as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            host.as_mut_ptr(),
            host.len() as libc::socklen_t,
            std::ptr::null_mut(),
            0,
            libc::NI_NAMEREQD,
        )
    };
    if r != 0 {
        return None;
    }
    // SAFETY: getnameinfo termine le nom par un zéro.
    let s = unsafe { std::ffi::CStr::from_ptr(host.as_ptr()) };
    Some(short(&s.to_string_lossy())).filter(|n| !n.is_empty())
}

/// Le DNS inverse de chaque adresse : seize à la fois, chacune au plus `WAIT`.
fn dns_all(ips: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    let mut out = HashMap::new();
    for chunk in ips.chunks(PARALLEL) {
        let (tx, rx) = mpsc::channel();
        let mut sent = 0;
        for &ip in chunk {
            if INFLIGHT.load(Ordering::Relaxed) >= PARALLEL * 4 {
                break;
            }
            INFLIGHT.fetch_add(1, Ordering::Relaxed);
            sent += 1;
            let tx = tx.clone();
            std::thread::spawn(move || {
                let r = ptr(ip);
                INFLIGHT.fetch_sub(1, Ordering::Relaxed);
                let _ = tx.send((ip, r));
            });
        }
        let end = Instant::now() + WAIT;
        for _ in 0..sent {
            let left = end.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok((ip, Some(n))) => {
                    out.insert(ip, n);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    out
}

// ---------- Messages DNS (mDNS, NetBIOS) ----------

/// `10.0.0.31` → `31.0.0.10.in-addr.arpa`.
pub fn arpa(ip: Ipv4Addr) -> String {
    let o = ip.octets();
    format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0])
}

fn put_name(p: &mut Vec<u8>, name: &str) {
    for l in name.split('.').filter(|l| !l.is_empty()) {
        p.push(l.len() as u8);
        p.extend_from_slice(l.as_bytes());
    }
    p.push(0);
}

/// Une question DNS : un en-tête (une question), le nom, son type et sa classe.
fn question(id: u16, name: &[u8], qtype: u16, class: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(12 + name.len() + 4);
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    p.extend_from_slice(name);
    p.extend_from_slice(&qtype.to_be_bytes());
    p.extend_from_slice(&class.to_be_bytes());
    p
}

/// La question mDNS : PTR de `x.x.x.x.in-addr.arpa`, réponse en unicast (bit QU).
pub fn mdns_query(id: u16, ip: Ipv4Addr) -> Vec<u8> {
    let mut n = Vec::new();
    put_name(&mut n, &arpa(ip));
    question(id, &n, 12, 0x8001)
}

/// Un nom dans un message (avec la compression) : (nom, position après lui).
fn read_name(m: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut after = None;
    let mut jumps = 0;
    loop {
        let len = *m.get(pos)? as usize;
        match len {
            0 => {
                pos += 1;
                break;
            }
            l if l & 0xc0 == 0xc0 => {
                let to = ((l & 0x3f) << 8) | *m.get(pos + 1)? as usize;
                after.get_or_insert(pos + 2);
                jumps += 1;
                if jumps > 16 || to >= m.len() {
                    return None;
                }
                pos = to;
            }
            l if l < 64 => {
                let b = m.get(pos + 1..pos + 1 + l)?;
                labels.push(String::from_utf8_lossy(b).into_owned());
                pos += 1 + l;
            }
            _ => return None,
        }
    }
    Some((labels.join("."), after.unwrap_or(pos)))
}

fn u16_at(m: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*m.get(pos)?, *m.get(pos + 1)?]))
}

/// Les enregistrements d'une réponse (toutes sections) : (nom, type, position des données, longueur).
fn records(m: &[u8]) -> Option<Vec<(String, u16, usize, usize)>> {
    if m.len() < 12 || m[2] & 0x80 == 0 {
        return None;
    }
    let qd = u16_at(m, 4)? as usize;
    let rr = u16_at(m, 6)? as usize + u16_at(m, 8)? as usize + u16_at(m, 10)? as usize;
    let mut pos = 12;
    for _ in 0..qd {
        pos = read_name(m, pos)?.1 + 4;
    }
    let mut out = Vec::new();
    for _ in 0..rr {
        let (name, p) = read_name(m, pos)?;
        let ty = u16_at(m, p)?;
        let len = u16_at(m, p + 8)? as usize;
        let data = p + 10;
        if data + len > m.len() {
            return None;
        }
        out.push((name, ty, data, len));
        pos = data + len;
    }
    Some(out)
}

/// Une réponse mDNS : les PTR qu'elle donne, (adresse, nom sans `.local`).
pub fn parse_mdns(m: &[u8]) -> Vec<(Ipv4Addr, String)> {
    let mut out = Vec::new();
    for (owner, ty, data, _) in records(m).unwrap_or_default() {
        if ty != 12 {
            continue;
        }
        let Some(ip) = from_arpa(&owner) else {
            continue;
        };
        if let Some((target, _)) = read_name(m, data) {
            let n = short(target.trim_end_matches(".local"));
            if !n.is_empty() {
                out.push((ip, n));
            }
        }
    }
    out
}

fn from_arpa(name: &str) -> Option<Ipv4Addr> {
    let rest = name.to_ascii_lowercase();
    let rest = rest.strip_suffix(".in-addr.arpa")?;
    let o: Vec<u8> = rest
        .split('.')
        .map(|x| x.parse().ok())
        .collect::<Option<_>>()?;
    (o.len() == 4).then(|| Ipv4Addr::new(o[3], o[2], o[1], o[0]))
}

/// La question NetBIOS « node status » (NBSTAT) pour le nom `*`.
pub fn nbstat_query(id: u16) -> Vec<u8> {
    let mut n = vec![32];
    let mut raw = [0u8; 16];
    raw[0] = b'*';
    for b in raw {
        n.push(b'A' + (b >> 4));
        n.push(b'A' + (b & 0xf));
    }
    n.push(0);
    question(id, &n, 0x21, 1)
}

/// Une réponse NetBIOS « node status » : le nom de la machine (suffixe 0x00, nom unique).
pub fn parse_nbstat(m: &[u8]) -> Option<String> {
    let (_, _, data, len) = records(m)?.into_iter().find(|r| r.1 == 0x21)?;
    let rd = &m[data..data + len];
    let count = *rd.first()? as usize;
    let names: Vec<(&[u8], u8, u16)> = (0..count)
        .filter_map(|k| {
            let e = rd.get(1 + k * 18..1 + (k + 1) * 18)?;
            Some((&e[..15], e[15], u16::from_be_bytes([e[16], e[17]])))
        })
        .collect();
    let text = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .trim_end_matches([' ', '\0'])
            .to_string()
    };
    names
        .iter()
        .find(|(_, suffix, flags)| *suffix == 0 && flags & 0x8000 == 0)
        .or_else(|| names.iter().find(|(_, suffix, _)| *suffix == 0x20))
        .map(|(n, ..)| text(n))
        .filter(|n| !n.is_empty() && n != "*")
}

// ---------- Envoi et réponses (un socket par réseau) ----------

/// Envoie les questions depuis l'adresse du serveur sur ce réseau, puis lit les réponses pendant
/// `WAIT` : (adresse d'où vient la réponse, octets).
fn exchange(
    local: Ipv4Addr,
    packets: &[(SocketAddrV4, Vec<u8>)],
    multicast: bool,
) -> Vec<(Ipv4Addr, Vec<u8>)> {
    let Ok(sock) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) else {
        return Vec::new();
    };
    if sock
        .bind(&SockAddr::from(SocketAddrV4::new(local, 0)))
        .is_err()
    {
        return Vec::new();
    }
    if multicast {
        let _ = sock.set_multicast_if_v4(&local);
        let _ = sock.set_multicast_ttl_v4(255);
        let _ = sock.set_multicast_loop_v4(false);
    }
    let _ = sock.set_read_timeout(Some(Duration::from_millis(50)));
    let mut out = Vec::new();
    let mut buf = [MaybeUninit::<u8>::uninit(); 1500];
    let mut read = |sock: &Socket, out: &mut Vec<(Ipv4Addr, Vec<u8>)>| {
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            if let Some(a) = from.as_socket_ipv4() {
                // SAFETY: recv_from a écrit les n premiers octets.
                let b: Vec<u8> = buf[..n]
                    .iter()
                    .map(|x| unsafe { x.assume_init() })
                    .collect();
                out.push((*a.ip(), b));
            }
        }
    };
    for (k, (to, p)) in packets.iter().enumerate() {
        let _ = sock.send_to(p, &SockAddr::from(*to));
        if k % 32 == 31 {
            read(&sock, &mut out);
        }
    }
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        read(&sock, &mut out);
    }
    out
}

fn mdns(local: Ipv4Addr, ips: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    let group = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
    let packets: Vec<_> = ips
        .iter()
        .enumerate()
        .map(|(k, ip)| (group, mdns_query(k as u16 + 1, *ip)))
        .collect();
    let mut out = HashMap::new();
    for (_, m) in exchange(local, &packets, true) {
        for (ip, n) in parse_mdns(&m) {
            if ips.contains(&ip) {
                out.entry(ip).or_insert(n);
            }
        }
    }
    out
}

fn netbios(local: Ipv4Addr, ips: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    let packets: Vec<_> = ips
        .iter()
        .enumerate()
        .map(|(k, ip)| (SocketAddrV4::new(*ip, 137), nbstat_query(k as u16 + 1)))
        .collect();
    let mut out = HashMap::new();
    for (from, m) in exchange(local, &packets, false) {
        if ips.contains(&from) {
            if let Some(n) = parse_nbstat(&m) {
                out.entry(from).or_insert(n);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_priority() {
        let mut f = BTreeMap::new();
        assert_eq!(pick("", &f), ("", None));
        f.insert(Src::Netbios, "POSTE-07".to_string());
        assert_eq!(pick("", &f), ("POSTE-07", Some(Src::Netbios)));
        f.insert(Src::Mdns, "hdc-3500".to_string());
        assert_eq!(pick("", &f), ("hdc-3500", Some(Src::Mdns)));
        f.insert(Src::Dns, "cam-5".to_string());
        assert_eq!(pick("", &f), ("cam-5", Some(Src::Dns)));
        f.insert(Src::Lldp, "CAM5-SW".to_string());
        assert_eq!(pick("", &f), ("CAM5-SW", Some(Src::Lldp)));
        // Le nom saisi à la main passe toujours avant.
        assert_eq!(pick("CAM 5", &f), ("CAM 5", None));
        assert_eq!(short("cam-1.regie.lan."), "cam-1");
        assert_eq!(short("10.0.0.31"), "");
    }

    #[test]
    fn mdns_answer() {
        let ip: Ipv4Addr = "10.0.0.118".parse().unwrap();
        let q = mdns_query(7, ip);
        assert_eq!(&q[12..17], b"\x03118\x01");
        assert_eq!(&q[q.len() - 4..], &[0, 12, 0x80, 1]);
        // La réponse d'un appareil : la question reprise ; un PTR (nom compressé vers la
        // question) vers « HDC-3500-4F2A.local » ; un second PTR, pour une autre adresse, dont la
        // cible renvoie à « local » du premier ; un A additionnel dont le nom renvoie à la cible.
        let mut m = vec![0, 7, 0x84, 0, 0, 1, 0, 2, 0, 0, 0, 1];
        m.extend_from_slice(&q[12..]);
        let rr = |m: &mut Vec<u8>, name: &[u8], ty: u16, data: &[u8]| {
            m.extend_from_slice(name);
            m.extend_from_slice(&ty.to_be_bytes());
            m.extend_from_slice(&[0x80, 1, 0, 0, 0, 120]);
            m.extend_from_slice(&(data.len() as u16).to_be_bytes());
            let at = m.len();
            m.extend_from_slice(data);
            at
        };
        let target = rr(&mut m, &[0xc0, 12], 12, b"\x0dHDC-3500-4F2A\x05local\x00");
        let local = (target + 14) as u8;
        let mut other = Vec::new();
        put_name(&mut other, &arpa("10.0.0.32".parse().unwrap()));
        rr(
            &mut m,
            &other,
            12,
            &[4, b'c', b'a', b'm', b'2', 0xc0, local],
        );
        rr(&mut m, &[0xc0, target as u8], 1, &[10, 0, 0, 118]);
        assert_eq!(
            parse_mdns(&m),
            vec![
                (ip, "HDC-3500-4F2A".to_string()),
                ("10.0.0.32".parse().unwrap(), "cam2".to_string())
            ]
        );
        // Une question (pas une réponse) ou un message tronqué : rien.
        assert!(parse_mdns(&q).is_empty());
        assert!(parse_mdns(&m[..40]).is_empty());
        // Une boucle de pointeurs : rien, sans tourner sans fin.
        let mut bad = m.clone();
        bad[q.len()] = 0xc0;
        bad[q.len() + 1] = q.len() as u8;
        assert!(parse_mdns(&bad).is_empty());
        assert_eq!(
            from_arpa("31.0.0.10.in-addr.arpa"),
            Some("10.0.0.31".parse().unwrap())
        );
    }

    #[test]
    fn netbios_answer() {
        let q = nbstat_query(0x1234);
        assert_eq!(q.len(), 12 + 34 + 4);
        assert_eq!(&q[13..15], b"CK");
        assert_eq!(&q[q.len() - 4..], &[0, 0x21, 0, 1]);
        // Une réponse de Windows : le nom de la machine (<00> unique), le groupe (<00> groupe),
        // le service serveur (<20>).
        let mut m = vec![0x12, 0x34, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        m.extend_from_slice(&q[12..12 + 34]);
        m.extend_from_slice(&[0, 0x21, 0, 1, 0, 0, 0, 0]);
        let entry = |name: &str, suffix: u8, flags: u16| {
            let mut e = format!("{name:<15}").into_bytes();
            e.push(suffix);
            e.extend_from_slice(&flags.to_be_bytes());
            e
        };
        let mut rd = vec![3];
        rd.extend(entry("WORKGROUP", 0, 0x8400));
        rd.extend(entry("POSTE-REAL", 0, 0x0400));
        rd.extend(entry("POSTE-REAL", 0x20, 0x0400));
        rd.extend_from_slice(&[0x00, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e]);
        m.extend_from_slice(&(rd.len() as u16).to_be_bytes());
        m.extend_from_slice(&rd);
        assert_eq!(parse_nbstat(&m).as_deref(), Some("POSTE-REAL"));
        assert_eq!(parse_nbstat(&m[..40]), None);
        assert_eq!(parse_nbstat(&q), None);
    }
}
