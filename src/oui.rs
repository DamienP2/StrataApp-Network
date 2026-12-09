//! Le constructeur d'une carte réseau, d'après les trois premiers octets de sa MAC (OUI) : une
//! table réduite, celle des équipements d'une régie (broadcast, réseau, informatique).
const TABLE: &[(&str, &str)] = &[
    // Réseau
    ("00:00:0c", "Cisco"),
    ("00:01:42", "Cisco"),
    ("00:1b:54", "Cisco"),
    ("00:1e:f7", "Cisco"),
    ("00:22:bd", "Cisco"),
    ("00:25:b5", "Cisco"),
    ("00:3a:9c", "Cisco"),
    ("00:18:0a", "Cisco Meraki"),
    ("00:1c:73", "Arista"),
    ("44:4c:a8", "Arista"),
    ("00:05:85", "Juniper"),
    ("00:0b:86", "Aruba"),
    ("74:83:c2", "Ubiquiti"),
    ("24:5a:4c", "Ubiquiti"),
    ("fc:ec:da", "Ubiquiti"),
    ("78:8a:20", "Ubiquiti"),
    ("80:2a:a8", "Ubiquiti"),
    ("44:d9:e7", "Ubiquiti"),
    ("a0:40:a0", "Netgear"),
    ("50:c7:bf", "TP-Link"),
    // Broadcast
    ("08:00:46", "Sony"),
    ("00:13:a9", "Sony"),
    ("00:1d:ba", "Sony"),
    ("00:24:be", "Sony"),
    ("fc:f1:52", "Sony"),
    ("00:80:45", "Panasonic"),
    ("00:00:85", "Canon"),
    ("00:1e:8f", "Canon"),
    ("ec:46:70", "Meinberg"),
    ("00:0f:9b", "Ross"),
    ("00:0b:72", "Lawo"),
    ("00:1d:c1", "Audinate"),
    ("00:0e:dd", "Shure"),
    ("00:a0:de", "Yamaha"),
    ("7c:2e:0d", "Blackmagic"),
    ("00:0c:17", "AJA"),
    ("00:02:c5", "Evertz"),
    ("08:00:11", "Tektronix"),
    ("00:40:8c", "Axis"),
    ("ac:cc:8e", "Axis"),
    ("b8:a4:4f", "Axis"),
    // Serveurs et cartes
    ("3c:ec:ef", "Supermicro"),
    ("ac:1f:6b", "Supermicro"),
    ("0c:c4:7a", "Supermicro"),
    ("00:25:90", "Supermicro"),
    ("00:1b:21", "Intel"),
    ("a0:36:9f", "Intel"),
    ("3c:fd:fe", "Intel"),
    ("b4:96:91", "Intel"),
    ("40:a6:b7", "Intel"),
    ("68:05:ca", "Intel"),
    ("90:e2:ba", "Intel"),
    ("0c:42:a1", "NVIDIA"),
    ("1c:34:da", "NVIDIA"),
    ("98:03:9b", "NVIDIA"),
    ("b8:59:9f", "NVIDIA"),
    ("e4:1d:2d", "NVIDIA"),
    ("50:6b:4b", "NVIDIA"),
    ("ec:0d:9a", "NVIDIA"),
    ("18:66:da", "Dell"),
    ("f8:bc:12", "Dell"),
    ("14:18:77", "Dell"),
    ("b8:2a:72", "Dell"),
    ("00:14:22", "Dell"),
    ("3c:d9:2b", "HP"),
    ("00:1e:0b", "HP"),
    ("9c:8e:99", "HP"),
    ("a4:83:e7", "Apple"),
    ("f0:18:98", "Apple"),
    ("3c:22:fb", "Apple"),
    ("00:1c:b3", "Apple"),
    ("00:11:32", "Synology"),
    ("b8:27:eb", "Raspberry Pi"),
    ("dc:a6:32", "Raspberry Pi"),
    ("e4:5f:01", "Raspberry Pi"),
    ("d8:3a:dd", "Raspberry Pi"),
    ("00:50:56", "VMware"),
    ("00:0c:29", "VMware"),
    ("52:54:00", "QEMU"),
    ("00:15:5d", "Microsoft"),
];

/// Le constructeur d'une MAC (`08:00:46:a1:01:11`), s'il est dans la table.
pub fn vendor(mac: &str) -> Option<&'static str> {
    let m = mac.get(..8)?.to_ascii_lowercase();
    TABLE.iter().find(|(p, _)| *p == m).map(|(_, v)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup() {
        assert_eq!(vendor("08:00:46:a1:01:11"), Some("Sony"));
        assert_eq!(vendor("EC:46:70:00:1A:2B"), Some("Meinberg"));
        assert_eq!(vendor("02:00:00:00:00:01"), None);
        assert_eq!(vendor(""), None);
        let mut keys: Vec<&str> = TABLE.iter().map(|(p, _)| *p).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), TABLE.len(), "an OUI twice");
    }
}
