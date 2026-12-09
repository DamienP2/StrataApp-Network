//! Les fichiers du dossier de données : écrits d'un coup (un fichier temporaire renommé), en
//! 0600 pour les secrets.
use serde::Serialize;
use std::{io::Write, path::Path};

pub fn write_json<T: Serialize>(path: &Path, v: &T, secret: bool) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let body = serde_json::to_vec_pretty(v).map_err(std::io::Error::other)?;
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if secret {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(&body)?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    if secret {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_file_is_private() {
        let dir = std::env::temp_dir().join(format!("strata-network-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("secrets.json");
        write_json(&p, &serde_json::json!({"a": 1}), true).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(
            std::fs::read_to_string(&p).unwrap().trim(),
            "{\n  \"a\": 1\n}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
