//! Le scan des réseaux du serveur, sans être root : un ping ICMP « datagram » à chaque adresse
//! (ou, si le système le refuse, une connexion TCP), puis la table ARP du noyau
//! (`/proc/net/arp`) pour la MAC de chaque adresse qui a répondu à l'ARP.
use serde::Serialize;
use serde_json::Value;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::{
    collections::HashSet,
    mem::MaybeUninit,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream},
    time::{Duration, Instant},
};

use crate::inventory::{Range, Seen};

/// Une plage à scanner : sa carte, l'adresse du serveur, son préfixe, la MAC de la carte.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NetInfo {
    pub iface: String,
    pub ip: Ipv4Addr,
    pub prefix: u8,
    pub mac: String,
}

impl NetInfo {
    pub fn range(&self) -> Range {
        Range::of(self.ip, self.prefix, &self.iface)
    }
}

/// Les cartes qui ne sont pas des réseaux de la régie : boucle, conteneurs, tunnels, VPN.
fn virtual_iface(name: &str) -> bool {
    const PREFIX: [&str; 13] = [
        "docker",
        "br-",
        "veth",
        "virbr",
        "cni",
        "flannel",
        "podman",
        "lxcbr",
        "lxdbr",
        "tailscale",
        "kube",
        "cali",
        "vxlan",
    ];
    // wg0, tun0, tap0, zt… : un préfixe court suivi d'un numéro ou d'un identifiant.
    let short = ["wg", "tun", "tap", "zt"].iter().any(|p| {
        name.strip_prefix(p).is_some_and(|r| {
            r.chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || *p == "zt")
        })
    });
    name == "lo" || short || PREFIX.iter().any(|p| name.starts_with(p))
}

/// `ip -j -4 addr show` : chaque adresse IPv4 de chaque carte (sauf la boucle et les cartes
/// virtuelles), avec son préfixe et la MAC de la carte.
pub fn parse_ip_addr(v: &Value) -> Vec<NetInfo> {
    let mut out = Vec::new();
    for dev in v.as_array().into_iter().flatten() {
        let iface = dev["ifname"].as_str().unwrap_or_default();
        if iface.is_empty() || dev["link_type"] == "loopback" || virtual_iface(iface) {
            continue;
        }
        let mac = dev["address"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        for a in dev["addr_info"].as_array().into_iter().flatten() {
            if a["family"] != "inet" || a["scope"] == "host" {
                continue;
            }
            let (Some(ip), Some(prefix)) = (
                a["local"].as_str().and_then(|s| s.parse::<Ipv4Addr>().ok()),
                a["prefixlen"].as_u64(),
            ) else {
                continue;
            };
            // Une adresse seule (/31, /32) : rien à scanner.
            if !(8..=30).contains(&prefix) || ip.is_loopback() || ip.is_link_local() {
                continue;
            }
            out.push(NetInfo {
                iface: iface.to_string(),
                ip,
                prefix: prefix as u8,
                mac: mac.clone(),
            });
        }
    }
    out
}

/// Les plages des cartes réseau du serveur, lues sur la machine (`ip -j -4 addr show`).
pub fn describe() -> Vec<NetInfo> {
    std::process::Command::new("ip")
        .args(["-j", "-4", "addr", "show"])
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
        .map(|v| parse_ip_addr(&v))
        .unwrap_or_default()
}

/// Les adresses à essayer : le réseau sans son adresse ni sa diffusion, au plus un /22 autour de
/// l'adresse du serveur.
pub fn hosts(ip: Ipv4Addr, prefix: u8) -> Vec<Ipv4Addr> {
    let prefix = prefix.clamp(22, 30) as u32;
    let mask = u32::MAX << (32 - prefix);
    let net = u32::from(ip) & mask;
    let bcast = net | !mask;
    (net + 1..bcast)
        .filter(|x| *x != u32::from(ip))
        .map(Ipv4Addr::from)
        .collect()
}

/// La table ARP du noyau : (adresse, MAC, carte) des entrées résolues.
pub fn parse_arp(text: &str) -> Vec<(Ipv4Addr, String, String)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 6 {
                return None;
            }
            let flags = u32::from_str_radix(f[2].trim_start_matches("0x"), 16).ok()?;
            if flags & 0x2 == 0 || f[3] == "00:00:00:00:00:00" {
                return None;
            }
            Some((
                f[0].parse().ok()?,
                f[3].to_ascii_lowercase(),
                f[5].to_string(),
            ))
        })
        .collect()
}

/// Une demande d'écho ICMP (le noyau met l'identifiant et la somme de contrôle d'un socket
/// « datagram » ; on la calcule quand même).
pub fn echo(seq: u16) -> Vec<u8> {
    let mut p = vec![8, 0, 0, 0, 0, 0, (seq >> 8) as u8, seq as u8];
    p.extend_from_slice(b"strata-network");
    let mut sum: u32 = 0;
    for c in p.chunks(2) {
        sum += u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]) as u32;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    let ck = !(sum as u16);
    p[2] = (ck >> 8) as u8;
    p[3] = ck as u8;
    p
}

fn ping(targets: &[Ipv4Addr]) -> std::io::Result<HashSet<Ipv4Addr>> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?;
    sock.set_read_timeout(Some(Duration::from_millis(5)))?;
    let mut alive = HashSet::new();
    let mut buf = [MaybeUninit::<u8>::uninit(); 1500];
    let mut drain = |sock: &Socket, until: Instant, alive: &mut HashSet<Ipv4Addr>| {
        while Instant::now() < until {
            match sock.recv_from(&mut buf) {
                Ok((n, from)) if n > 0 => {
                    // Une réponse d'écho (type 0).
                    if unsafe { buf[0].assume_init() } == 0 {
                        if let Some(a) = from.as_socket_ipv4() {
                            alive.insert(*a.ip());
                        }
                    }
                }
                _ => break,
            }
        }
    };
    for (i, ip) in targets.iter().enumerate() {
        let _ = sock.send_to(&echo(i as u16), &SockAddr::from(SocketAddrV4::new(*ip, 0)));
        if i % 64 == 63 {
            drain(
                &sock,
                Instant::now() + Duration::from_millis(20),
                &mut alive,
            );
        }
    }
    let end = Instant::now() + Duration::from_millis(1500);
    sock.set_read_timeout(Some(Duration::from_millis(100)))?;
    while Instant::now() < end {
        drain(&sock, end, &mut alive);
    }
    Ok(alive)
}

/// Sans ping permis : une connexion TCP (port 80) à chaque adresse fait faire l'ARP au noyau.
fn knock(targets: &[Ipv4Addr]) {
    for chunk in targets.chunks(64) {
        std::thread::scope(|s| {
            for ip in chunk {
                s.spawn(move || {
                    let _ = TcpStream::connect_timeout(
                        &SocketAddr::V4(SocketAddrV4::new(*ip, 80)),
                        Duration::from_millis(400),
                    );
                });
            }
        });
    }
}

/// Scanne les plages (bloquant, quelques secondes) : ce qui répond, avec sa MAC.
pub fn sweep(nets: &[NetInfo]) -> Vec<Seen> {
    let mut out = Vec::new();
    for n in nets {
        let ip = n.ip;
        let targets = hosts(ip, n.prefix);
        if let Err(e) = ping(&targets) {
            tracing::info!("ICMP not allowed on {} ({e}): TCP instead", n.iface);
            knock(&targets);
        }
        let arp = std::fs::read_to_string("/proc/net/arp").unwrap_or_default();
        let set: HashSet<Ipv4Addr> = targets.iter().copied().collect();
        for (a, mac, dev) in parse_arp(&arp) {
            if dev == n.iface && set.contains(&a) {
                out.push(Seen { ip: a, mac });
            }
        }
        if !n.mac.is_empty() {
            out.push(Seen {
                ip,
                mac: n.mac.to_ascii_lowercase(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ranges() {
        let h = hosts("192.168.10.10".parse().unwrap(), 24);
        assert_eq!(h.len(), 253);
        assert_eq!(h[0], "192.168.10.1".parse::<Ipv4Addr>().unwrap());
        assert_eq!(
            *h.last().unwrap(),
            "192.168.10.254".parse::<Ipv4Addr>().unwrap()
        );
        assert!(!h.contains(&"192.168.10.10".parse().unwrap()));
        // Un /16 : seulement le /22 autour du serveur.
        let h = hosts("10.1.6.20".parse().unwrap(), 16);
        assert_eq!(h.len(), 1021);
        assert_eq!(h[0], "10.1.4.1".parse::<Ipv4Addr>().unwrap());
        let n = NetInfo {
            iface: "ens1f0".into(),
            ip: "192.168.10.10".parse().unwrap(),
            prefix: 24,
            mac: String::new(),
        };
        assert_eq!(n.range().cidr(), "192.168.10.0/24");
    }

    #[test]
    fn arp_table() {
        let t = "IP address       HW type     Flags       HW address            Mask     Device\n\
                 192.168.10.31    0x1         0x2         08:00:46:A1:01:12     *        ens1f0\n\
                 192.168.10.33    0x1         0x0         00:00:00:00:00:00     *        ens1f0\n\
                 10.0.0.2         0x1         0x2         00:3a:9c:21:00:01     *        eno1\n";
        let a = parse_arp(t);
        assert_eq!(a.len(), 2);
        assert_eq!(
            a[0],
            (
                "192.168.10.31".parse().unwrap(),
                "08:00:46:a1:01:12".into(),
                "ens1f0".into()
            )
        );
    }

    #[test]
    fn ip_command() {
        let v = json!([
            {"ifindex": 1, "ifname": "lo", "link_type": "loopback", "address": "00:00:00:00:00:00",
             "addr_info": [{"family": "inet", "local": "127.0.0.1", "prefixlen": 8, "scope": "host"}]},
            {"ifindex": 2, "ifname": "eno1", "address": "3C:EC:EF:10:22:01",
             "addr_info": [{"family": "inet", "local": "10.0.0.10", "prefixlen": 23, "scope": "global"},
                           {"family": "inet", "local": "10.0.5.10", "prefixlen": 24, "scope": "global"}]},
            {"ifindex": 3, "ifname": "ens1f0", "address": "b8:ce:f6:00:00:01",
             "addr_info": [{"family": "inet", "local": "192.168.10.10", "prefixlen": 24, "scope": "global"}]},
            {"ifindex": 4, "ifname": "docker0", "address": "02:42:ac:11:00:01",
             "addr_info": [{"family": "inet", "local": "172.17.0.1", "prefixlen": 16, "scope": "global"}]},
            {"ifindex": 5, "ifname": "wg0", "addr_info": [{"family": "inet", "local": "10.9.0.1", "prefixlen": 24, "scope": "global"}]},
            {"ifindex": 6, "ifname": "eno2", "address": "3c:ec:ef:10:22:02",
             "addr_info": [{"family": "inet", "local": "10.0.1.10", "prefixlen": 32, "scope": "global"}]}
        ]);
        let n = parse_ip_addr(&v);
        let got: Vec<(String, String)> = n
            .iter()
            .map(|x| (x.iface.clone(), x.range().cidr()))
            .collect();
        assert_eq!(
            got,
            [
                ("eno1".to_string(), "10.0.0.0/23".to_string()),
                ("eno1".to_string(), "10.0.5.0/24".to_string()),
                ("ens1f0".to_string(), "192.168.10.0/24".to_string())
            ]
        );
        assert_eq!(n[0].mac, "3c:ec:ef:10:22:01");
        assert!(virtual_iface("br-3f2a") && virtual_iface("veth12") && !virtual_iface("br0"));
        assert!(!virtual_iface("lom1") && !virtual_iface("wlan0") && virtual_iface("wg1"));
    }

    #[test]
    fn echo_checksum() {
        let p = echo(7);
        let mut sum: u32 = 0;
        for c in p.chunks(2) {
            sum += u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]) as u32;
        }
        while sum >> 16 != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        assert_eq!(sum, 0xffff);
    }
}
