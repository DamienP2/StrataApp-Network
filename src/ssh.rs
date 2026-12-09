//! SSH vers un switch (russh, en Rust) : une connexion gardée, une commande par canal. La clé du
//! switch est retenue à la première connexion ; une autre clé ensuite est refusée.
use russh::{
    client,
    keys::{decode_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
    ChannelMsg, Disconnect, Preferred,
};
use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Ce qu'il faut pour se connecter : un mot de passe ou une clé privée (OpenSSH ou PEM).
#[derive(Clone, Debug, Default)]
pub struct Login {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub key: String,
    /// L'empreinte retenue de la clé du switch ("" : la première venue).
    pub hostkey: String,
}

struct Checker {
    expected: String,
    got: Arc<Mutex<String>>,
}

fn fingerprint(k: &PublicKeyOrCertificate) -> String {
    match k {
        PublicKeyOrCertificate::PublicKey { key, .. } => {
            key.fingerprint(HashAlg::Sha256).to_string()
        }
        PublicKeyOrCertificate::Certificate(c) => {
            c.public_key().fingerprint(HashAlg::Sha256).to_string()
        }
    }
}

impl client::Handler for Checker {
    type Error = russh::Error;

    async fn check_server_key(&mut self, k: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fp = fingerprint(k);
        let ok = self.expected.is_empty() || self.expected == fp;
        *self.got.lock().unwrap() = fp;
        Ok(ok)
    }
}

pub struct Ssh {
    handle: client::Handle<Checker>,
    /// L'empreinte de la clé du switch.
    pub hostkey: String,
}

/// Une clé collée dans un champ d'une ligne : ses retours à la ligne refaits.
pub fn normalize_key(k: &str) -> String {
    let k = k.trim();
    let Some(start) = k.find("-----BEGIN ") else {
        return k.to_string();
    };
    let Some(h_end) = k[start + 11..].find("-----").map(|i| start + 11 + i + 5) else {
        return k.to_string();
    };
    let Some(f_start) = k[h_end..].find("-----END ").map(|i| h_end + i) else {
        return k.to_string();
    };
    let header = &k[start..h_end];
    let footer = k[f_start..].trim();
    let body: String = k[h_end..f_start]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(70)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();
    format!("{header}\n{}\n{footer}\n", lines.join("\n"))
}

fn config() -> client::Config {
    use russh::kex;
    // Les échanges de clés des NX-OS récents et plus anciens (groupe 14 en SHA-1 compris).
    let kex = vec![
        kex::CURVE25519,
        kex::CURVE25519_PRE_RFC_8731,
        kex::ECDH_SHA2_NISTP256,
        kex::ECDH_SHA2_NISTP384,
        kex::ECDH_SHA2_NISTP521,
        kex::DH_GEX_SHA256,
        kex::DH_G16_SHA512,
        kex::DH_G14_SHA256,
        kex::DH_G14_SHA1,
        kex::EXTENSION_SUPPORT_AS_CLIENT,
        kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
    ];
    client::Config {
        inactivity_timeout: Some(Duration::from_secs(120)),
        keepalive_interval: Some(Duration::from_secs(30)),
        preferred: Preferred {
            kex: Cow::Owned(kex),
            ..Preferred::default()
        },
        ..client::Config::default()
    }
}

/// Se connecte et s'identifie.
pub async fn connect(l: &Login) -> Result<Ssh, String> {
    let got = Arc::new(Mutex::new(String::new()));
    let checker = Checker {
        expected: l.hostkey.clone(),
        got: got.clone(),
    };
    let addr = (l.host.as_str(), if l.port == 0 { 22 } else { l.port });
    let mut handle = match tokio::time::timeout(
        Duration::from_secs(6),
        client::connect(Arc::new(config()), addr, checker),
    )
    .await
    {
        Err(_) => return Err("the switch does not answer".into()),
        Ok(Err(russh::Error::UnknownKey)) => return Err("the switch key changed".into()),
        Ok(Err(russh::Error::IO(_))) => return Err("the switch does not answer".into()),
        Ok(Err(e)) => return Err(e.to_string()),
        Ok(Ok(h)) => h,
    };
    let hostkey = got.lock().unwrap().clone();
    let auth = async {
        if !l.key.trim().is_empty() {
            let key = decode_secret_key(&normalize_key(&l.key), None)
                .map_err(|e| format!("bad key: {e}"))?;
            let hash = handle
                .best_supported_rsa_hash()
                .await
                .map_err(|e| e.to_string())?
                .flatten();
            let r = handle
                .authenticate_publickey(&l.user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(|e| e.to_string())?;
            return Ok::<bool, String>(r.success());
        }
        let r = handle
            .authenticate_password(&l.user, &l.password)
            .await
            .map_err(|e| e.to_string())?;
        if r.success() {
            return Ok(true);
        }
        // Certains switchs n'acceptent le mot de passe qu'en « keyboard-interactive ».
        use client::KeyboardInteractiveAuthResponse as K;
        let mut r = handle
            .authenticate_keyboard_interactive_start(&l.user, None)
            .await
            .map_err(|e| e.to_string())?;
        for _ in 0..3 {
            match r {
                K::Success => return Ok(true),
                K::Failure { .. } => return Ok(false),
                K::InfoRequest { prompts, .. } => {
                    let answers = prompts.iter().map(|_| l.password.clone()).collect();
                    r = handle
                        .authenticate_keyboard_interactive_respond(answers)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(false)
    };
    match tokio::time::timeout(Duration::from_secs(10), auth).await {
        Err(_) => Err("the switch does not answer".into()),
        Ok(Err(e)) => Err(e),
        Ok(Ok(false)) => Err("authentication failed".into()),
        Ok(Ok(true)) => Ok(Ssh { handle, hostkey }),
    }
}

impl Ssh {
    /// Lance une commande ; sa sortie (texte), ou son erreur.
    pub async fn run(&self, cmd: &str) -> Result<String, String> {
        let go = async {
            let mut ch = self
                .handle
                .channel_open_session()
                .await
                .map_err(|e| e.to_string())?;
            ch.exec(true, cmd).await.map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            let mut err = Vec::new();
            let mut code = None;
            while let Some(m) = ch.wait().await {
                match m {
                    ChannelMsg::Data { data } => out.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, .. } => err.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                    ChannelMsg::Close => break,
                    ChannelMsg::Eof if code.is_some() => break,
                    _ => {}
                }
                if out.len() > 32 << 20 {
                    return Err("output too long".into());
                }
            }
            let text = String::from_utf8_lossy(&out).into_owned();
            if text.trim().is_empty() && !err.is_empty() {
                return Err(String::from_utf8_lossy(&err).trim().to_string());
            }
            Ok(text)
        };
        tokio::time::timeout(Duration::from_secs(20), go)
            .await
            .map_err(|_| "the switch does not answer".to_string())?
    }

    pub fn closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub async fn close(self) {
        let _ = self
            .handle
            .disconnect(Disconnect::ByApplication, "", "fr")
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_key() {
        let k = "-----BEGIN OPENSSH PRIVATE KEY----- b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW QyNTUxOQ -----END OPENSSH PRIVATE KEY-----";
        let n = normalize_key(k);
        assert!(n.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNz"));
        assert!(n.ends_with("\n-----END OPENSSH PRIVATE KEY-----\n"));
        assert_eq!(n.lines().nth(1).unwrap().len(), 70);
        assert_eq!(normalize_key("hunter2"), "hunter2");
    }
}
