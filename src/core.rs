//! Ce que Network demande au Core, sur la machine (`STRATA_CORE_URL`, sans session) : le matériel
//! partagé (`/api/hardware/shared`) — si le serveur a des cartes média (`media1`) et les flux
//! ST 2110 du Core (la colonne « Utilisé par » du plan multicast) ; la convention d'adressage
//! multicast suivie par le Core et ses flux envoyés (`/api/hardware/convention`, importée au premier
//! lancement ; Network la tient ensuite et prévient le Core quand elle change). Les plages des équipements
//! sont lues sur la machine (`scan::describe`), pas ici.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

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

    /// La convention multicast du Core et ses flux envoyés (sans cache : relue par le sondage).
    pub fn convention(&self) -> Result<CoreConv, String> {
        CoreConv::of(&self.get("/api/hardware/convention")?)
    }

    /// Dit au Core que la convention tenue par Network a changé : il la relit aussitôt
    /// (`POST /api/hardware/convention/changed`, sans corps).
    pub fn convention_changed(&self) -> Result<(), String> {
        let id = std::env::var("STRATA_APP_ID").unwrap_or_else(|_| "network".into());
        let path = "/api/hardware/convention/changed";
        self.agent
            .post(format!("{}{path}", self.base))
            .header(APP_HEADER, id)
            .send_empty()
            .map(|_| ())
            .map_err(|e| format!("Core {path}: {e}"))
    }

    pub fn forget(&self) {
        *self.cache.lock().unwrap() = None;
    }
}

/// Le serveur a une carte média (`media1`) : il est lui-même un équipement ST 2110.
pub fn has_media(shared: &Value) -> bool {
    shared["network"]["media1"]["interface"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
}

/// L'adresse de gestion du serveur (sa plage : celle où chercher les ports des équipements).
pub fn management_ip(shared: &Value) -> Option<Ipv4Addr> {
    shared["network"]["management"]["ip"].as_str()?.parse().ok()
}

/// La convention du Core (`GET /api/hardware/convention`) : la convention, son motif, les flux
/// envoyés du Core (son émetteur, d'ID `convention.core`) et la révision, qui avance à chaque
/// changement.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CoreConv {
    pub convention: crate::multicast::Conv,
    pub pattern: String,
    pub senders: Vec<Sender>,
    pub revision: String,
}

impl Default for CoreConv {
    fn default() -> CoreConv {
        CoreConv {
            convention: crate::multicast::Conv::default(),
            pattern: "239.{E}{R}.{ID}.{F}".into(),
            senders: Vec::new(),
            revision: String::new(),
        }
    }
}

impl CoreConv {
    /// Lue de la réponse du Core ; refusée sans convention.
    pub fn of(v: &Value) -> Result<CoreConv, String> {
        if !v["convention"].is_object() {
            return Err("Core convention: no convention".into());
        }
        serde_json::from_value(v.clone()).map_err(|e| format!("Core convention: {e}"))
    }

    /// Les adresses (A et B) des flux envoyés du Core : l'émetteur, le flux, l'essence.
    pub fn addresses(&self) -> Vec<(Ipv4Addr, &Sender, &SenderEss)> {
        self.senders
            .iter()
            .flat_map(|s| {
                s.essences.iter().flat_map(move |x| {
                    [x.a, x.b]
                        .into_iter()
                        .flatten()
                        .map(move |(ip, _)| (ip, s, x))
                })
            })
            .collect()
    }
}

/// Un flux envoyé du Core : son groupe, son nom, son n° de flux, ses essences.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Sender {
    pub group: String,
    pub name: String,
    pub n: u32,
    pub enabled: bool,
    pub essences: Vec<SenderEss>,
}

/// Une essence d'un flux envoyé : sa place (`video`, `audio1`, `audio2`, `anc`), sa norme, ses
/// adresses (absente : pas envoyée sur ce réseau), si elle sert (une ANC coupée garde ses
/// adresses), si une adresse a été saisie à la main.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SenderEss {
    pub id: String,
    pub slot: String,
    pub part: u8,
    #[serde(deserialize_with = "addr_of")]
    pub a: Option<(Ipv4Addr, u16)>,
    #[serde(deserialize_with = "addr_of")]
    pub b: Option<(Ipv4Addr, u16)>,
    pub used: bool,
    pub manual: bool,
}

/// `"239.21.1.1:20000"` → l'adresse et le port ; `null` : aucune.
fn addr_of<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<(Ipv4Addr, u16)>, D::Error> {
    Ok(addr(&Value::deserialize(d)?))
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
pub mod tests {
    use super::*;
    use serde_json::json;

    /// La réponse du Core, comme dans docs/APPLIS.md du Core.
    pub fn sample() -> Value {
        json!({
            "convention": {
                "prefix": 239, "e": {"video": 2, "audio": 3, "data": 4}, "r": {"a": 1, "b": 2},
                "ports": {"20": 20000, "22": 22000, "30": 30000, "31": 31000, "40": 40000, "41": 41000, "43": 43000},
                "ids": [10, 200], "core": 5
            },
            "pattern": "239.{E}{R}.{ID}.{F}",
            "secondBytes": [21, 22, 31, 32, 41, 42],
            "senders": [
                {"group": "pgm", "name": "PGM", "n": 1, "enabled": true, "essences": [
                    {"id": "pgm", "slot": "video", "part": 20, "a": "239.21.5.1:20000", "b": "239.22.5.1:20000", "used": true, "manual": false},
                    {"id": "pgm-audio", "slot": "audio1", "part": 30, "a": "239.31.5.1:30000", "b": null, "used": true, "manual": false},
                    {"id": "pgm-audio2", "slot": "audio2", "part": 30, "a": "239.10.9.9:5004", "b": "239.11.9.9:5004", "used": true, "manual": true},
                    {"id": "pgm-anc", "slot": "anc", "part": 40, "a": "239.41.5.1:40000", "b": "239.42.5.1:40000", "used": false, "manual": false}
                ]}
            ],
            "revision": "1765612800.123-4096"
        })
    }

    #[test]
    fn convention_of_the_core() {
        let c = CoreConv::of(&sample()).unwrap();
        assert_eq!((c.convention.ids, c.convention.core), ([10, 200], 5));
        assert_eq!(c.convention.port(31), 31000);
        assert_eq!(c.revision, "1765612800.123-4096");
        let s = &c.senders[0];
        assert_eq!((s.name.as_str(), s.n, s.essences.len()), ("PGM", 1, 4));
        assert_eq!(s.essences[0].a, Some(("239.21.5.1".parse().unwrap(), 20000)));
        assert_eq!(s.essences[1].b, None);
        assert!(s.essences[2].manual && !s.essences[3].used);
        assert_eq!(c.addresses().len(), 7);
        // Sans convention : refusée ; une convention partielle : le reste par défaut.
        assert!(CoreConv::of(&json!({})).is_err());
        let p = CoreConv::of(&json!({"convention": {"prefix": 238}})).unwrap();
        assert_eq!((p.convention.prefix, p.convention.core, p.convention.port(20)), (238, 1, 20000));
    }

    #[test]
    fn convention_read_from_a_fake_core() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0u8; 2048];
                let n = s.read(&mut b).unwrap_or(0);
                let req = String::from_utf8_lossy(&b[..n]).to_string();
                let body = if req.starts_with("GET /api/hardware/convention ") {
                    sample().to_string()
                } else {
                    "{}".to_string()
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let core = Core::new(&format!("http://127.0.0.1:{port}/"));
        let c = core.convention().unwrap();
        assert_eq!(c.convention.core, 5);
        assert_eq!(c.senders.len(), 1);
        // Un Core injoignable : une erreur (Network garde alors la convention par défaut).
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(Core::new(&format!("http://127.0.0.1:{closed}")).convention().is_err());
    }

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
        assert!(has_media(&v));
        assert_eq!(management_ip(&v), Some(Ipv4Addr::new(10, 0, 0, 10)));
        assert!(!has_media(
            &json!({"network": {"media1": {"interface": ""}}})
        ));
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
