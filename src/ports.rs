//! Les ports TCP ouverts des équipements, après chaque scan, sur leur IP de gestion : une liste
//! fixe de ports courants. Une page web (HTTP ou HTTPS) est reconnue à sa réponse, pour
//! l'ouvrir dans un nouvel onglet du navigateur.
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

/// Les ports essayés, et le service qu'on y attend.
pub const PORTS: [(u16, &str); 13] = [
    (21, "FTP"),
    (22, "SSH"),
    (23, "Telnet"),
    (80, "HTTP"),
    (443, "HTTPS"),
    (554, "RTSP"),
    (3211, "NMOS"),
    (3212, "NMOS"),
    (5000, ""),
    (8000, ""),
    (8080, ""),
    (8443, ""),
    (9990, ""),
];

/// Les ports où chercher une page web.
const WEB: [u16; 5] = [80, 443, 8000, 8080, 8443];

/// Le temps laissé à chaque connexion et à chaque réponse.
const WAIT: Duration = Duration::from_millis(400);

/// Un port ouvert : l'IP, le numéro, le service, la page web (`http`, `https`) s'il y en a une.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OpenPort {
    pub ip: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub service: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
}

/// Ce qu'une réponse dit d'un port : une page web en clair, en TLS, ou rien de connu.
fn web_of(answer: &[u8]) -> Option<&'static str> {
    if answer.starts_with(b"HTTP/") {
        Some("http")
    } else if answer.len() >= 2 && answer[0] == 0x15 && answer[1] == 0x03 {
        // Une alerte TLS : il attendait un ClientHello.
        Some("https")
    } else {
        None
    }
}

/// Demande une page en clair : la réponse dit HTTP, ou TLS (une alerte), ou rien.
fn ask(s: &mut TcpStream, ip: Ipv4Addr) -> Vec<u8> {
    let _ = s.set_read_timeout(Some(WAIT));
    let _ = s.set_write_timeout(Some(WAIT));
    if s
        .write_all(format!("HEAD / HTTP/1.0\r\nHost: {ip}\r\n\r\n").as_bytes())
        .is_err()
    {
        return Vec::new();
    }
    let mut buf = [0u8; 16];
    match s.read(&mut buf) {
        Ok(n) => buf[..n].to_vec(),
        Err(_) => Vec::new(),
    }
}

/// Les ports ouverts d'une adresse, parmi `ports`.
pub fn probe(ip: Ipv4Addr, ports: &[(u16, &str)]) -> Vec<OpenPort> {
    let mut out = Vec::new();
    for &(port, service) in ports {
        let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::from((ip, port)), WAIT) else {
            continue;
        };
        let mut web = None;
        if WEB.contains(&port) {
            web = web_of(&ask(&mut s, ip)).map(str::to_string);
            // 443 et 8443 qui ne répondent pas en clair : du TLS.
            if web.is_none() && matches!(port, 443 | 8443) {
                web = Some("https".into());
            }
        }
        let service = match web.as_deref() {
            Some("http") => "HTTP",
            Some("https") => "HTTPS",
            _ => service,
        };
        out.push(OpenPort {
            ip: ip.to_string(),
            port,
            service: service.to_string(),
            web,
        });
    }
    out
}

/// Les ports ouverts de plusieurs équipements (clé, IP), 32 à la fois.
pub fn probe_all(targets: &[(String, Ipv4Addr)]) -> Vec<(String, Vec<OpenPort>)> {
    let mut out = Vec::new();
    for chunk in targets.chunks(32) {
        let handles: Vec<_> = chunk
            .iter()
            .cloned()
            .map(|(k, ip)| std::thread::spawn(move || (k, probe(ip, &PORTS))))
            .collect();
        out.extend(handles.into_iter().filter_map(|h| h.join().ok()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Un serveur local qui répond `answer` à chaque connexion ; son port.
    fn serve(answer: &'static [u8]) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0u8; 64];
                let _ = s.read(&mut b);
                let _ = s.write_all(answer);
            }
        });
        port
    }

    #[test]
    fn answers() {
        assert_eq!(web_of(b"HTTP/1.1 200 OK"), Some("http"));
        assert_eq!(web_of(&[0x15, 0x03, 0x03, 0x00, 0x02]), Some("https"));
        assert_eq!(web_of(b"SSH-2.0-OpenSSH"), None);
        assert_eq!(web_of(b""), None);
    }

    #[test]
    fn local_ports() {
        let lo = Ipv4Addr::LOCALHOST;
        let http = serve(b"HTTP/1.0 200 OK\r\n\r\n");
        let ssh = serve(b"SSH-2.0-test\r\n");
        // Un port fermé : un port libéré juste avant.
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let found = probe(lo, &[(http, ""), (ssh, "SSH"), (closed, "")]);
        // Hors de la liste des ports web, un port HTTP n'est pas interrogé.
        assert_eq!(
            found.iter().map(|p| p.port).collect::<Vec<_>>(),
            [http, ssh]
        );
        assert_eq!(found[1].service, "SSH");
        assert!(found.iter().all(|p| p.web.is_none()));
        let mut s = TcpStream::connect((lo, http)).unwrap();
        assert_eq!(web_of(&ask(&mut s, lo)), Some("http"));
    }
}
