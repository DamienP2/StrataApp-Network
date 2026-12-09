//! Ce que Network demande au Core, sur la machine (`STRATA_CORE_URL`, sans session) : le matériel
//! partagé (`/api/hardware/shared`) — les cartes réseau et leur rôle (`management`, `media1`,
//! `media2`) et les flux ST 2110 du Core (la colonne « Utilisé par » du plan multicast).
use serde::Serialize;
use serde_json::Value;
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::inventory::Net;

const APP_HEADER: &str = "X-Strata-App";

pub struct Core {
    base: String,
    agent: ureq::Agent,
    cache: Mutex<Option<(Instant, Arc<Value>)>>,
}

impl Core {
    pub fn new(base: &str) -> Core {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(4)))
            .build()
            .into();
        Core {
            base: base.trim_end_matches('/').to_string(),
            agent,
            cache: Mutex::new(None),
        }
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let id = std::env::var("STRATA_APP_ID").unwrap_or_else(|_| "network".into());
        let mut res = self
            .agent
            .get(format!("{}{path}", self.base))
            .header(APP_HEADER, id)
            .call()
            .map_err(|e| format!("Core {path}: {e}"))?;
        res.body_mut()
            .with_config()
            .limit(16 << 20)
            .read_json::<Value>()
            .map_err(|e| format!("Core {path}: {e}"))
    }

    /// Le matériel partagé du serveur (gardé 5 s).
    pub fn shared(&self) -> Result<Arc<Value>, String> {
        if let Some((t, v)) = &*self.cache.lock().unwrap() {
            if t.elapsed() < Duration::from_secs(5) {
                return Ok(v.clone());
            }
        }
        let v = Arc::new(self.get("/api/hardware/shared")?);
        *self.cache.lock().unwrap() = Some((Instant::now(), v.clone()));
        Ok(v)
    }

    pub fn forget(&self) {
        *self.cache.lock().unwrap() = None;
    }
}

/// Une carte réseau du serveur et son rôle.
#[derive(Clone, Debug, PartialEq)]
pub struct Role {
    pub net: Net,
    pub iface: String,
    pub ip: Option<Ipv4Addr>,
    /// La longueur du préfixe, si le Core la donne.
    pub prefix: Option<u8>,
}

/// Les rôles de `network` : `management` (Gestion), `media1` (Média A), `media2` (Média B).
pub fn roles(shared: &Value) -> Vec<Role> {
    [
        ("management", Net::G),
        ("media1", Net::A),
        ("media2", Net::B),
    ]
    .into_iter()
    .filter_map(|(k, net)| {
        let r = &shared["network"][k];
        let iface = r["interface"]
            .as_str()
            .filter(|s| !s.is_empty())?
            .to_string();
        Some(Role {
            net,
            iface,
            ip: r["ip"].as_str().and_then(|s| s.parse().ok()),
            prefix: r["prefix"].as_u64().map(|p| p.min(32) as u8),
        })
    })
    .collect()
}

/// Un flux ST 2110 du Core.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CoreFlow {
    pub id: String,
    pub name: String,
    /// video, audio, data.
    pub essence: String,
    pub output: bool,
    pub jpegxs: bool,
    pub red: Option<(Ipv4Addr, u16)>,
    pub blue: Option<(Ipv4Addr, u16)>,
}

impl CoreFlow {
    /// La partie ST 2110 du flux.
    pub fn part(&self) -> u8 {
        match self.essence.as_str() {
            "video" if self.jpegxs => 22,
            "video" => 20,
            "audio" => 30,
            _ => 40,
        }
    }
}

fn addr(v: &Value) -> Option<(Ipv4Addr, u16)> {
    let s = v.as_str()?;
    let (ip, port) = s.rsplit_once(':').unwrap_or((s, "0"));
    Some((ip.trim().parse().ok()?, port.trim().parse().unwrap_or(0)))
}

/// Les flux de `flows`.
pub fn flows(shared: &Value) -> Vec<CoreFlow> {
    shared["flows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let id = f["id"].as_str()?.to_string();
            let name = f["name"].as_str().unwrap_or(&id).to_string();
            let label = f["label"].as_str().filter(|l| !l.is_empty());
            Some(CoreFlow {
                name: label.map_or(name.clone(), |l| format!("{name} · {l}")),
                id,
                essence: f["essence"].as_str().unwrap_or("video").to_string(),
                output: f["direction"] == "output",
                jpegxs: f["codec"] == "jpegxs",
                red: addr(&f["red"]),
                blue: addr(&f["blue"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_of_the_core() {
        let v = json!({
            "network": {
                "management": {"interface": "eno1", "ip": "10.0.0.10"},
                "ndi": {"interface": "eno1", "ip": "10.0.0.10"},
                "mediaMode": "redundant",
                "media1": {"interface": "ens1f0", "ip": "192.168.10.10"},
                "media2": {"interface": "", "ip": null},
                "ptp": {"interface": "ens1f0", "ip": "192.168.10.10"}
            },
            "flows": [
                {"id": "pgm", "name": "PGM", "direction": "output", "essence": "video", "red": "239.21.1.1:20000", "blue": "239.22.1.1:20000"},
                {"id": "pgm-audio", "name": "PGM", "label": "son", "direction": "output", "essence": "audio", "red": "239.31.1.1:30000"},
                {"id": "xs", "name": "XS", "direction": "input", "essence": "video", "codec": "jpegxs", "red": "239.10.2.1:5004"}
            ]
        });
        let r = roles(&v);
        assert_eq!(r.len(), 2);
        assert_eq!(
            (r[0].net, r[0].iface.as_str(), r[0].ip),
            (Net::G, "eno1", Some("10.0.0.10".parse().unwrap()))
        );
        assert_eq!(r[1].net, Net::A);
        let f = flows(&v);
        assert_eq!(f.len(), 3);
        assert_eq!(f[0].red, Some(("239.21.1.1".parse().unwrap(), 20000)));
        assert_eq!(
            (f[1].name.as_str(), f[1].part(), f[1].blue),
            ("PGM · son", 30, None)
        );
        assert_eq!((f[2].part(), f[2].output), (22, false));
    }
}
