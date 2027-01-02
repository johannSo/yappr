//! Who this computer is and who may use it, in a folder that only this user
//! can read. Which ones it may use itself is there too, from `yappr_link`.

use super::protocol::{About, Credentials, Kind};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
pub use yappr_link::paired::{Kept, Server, Servers, clean, fingerprint, now, random};
use yappr_link::{
    files::{private_dir, write_private},
    hex,
};

/// This computer's certificate. Clients recognise it by its fingerprint.
pub struct Identity {
    pub id: String,
    pub certificate: Vec<u8>,
    pub key: Vec<u8>,
}

impl Identity {
    pub fn load_or_create(dir: &Path) -> Result<Self> {
        private_dir(dir)?;
        let (certificate, key) = (dir.join("certificate.der"), dir.join("key.der"));
        let identity = if certificate.exists() && key.exists() {
            Self::new(fs::read(certificate)?, fs::read(key)?)
        } else {
            let made = rcgen::generate_simple_self_signed(vec!["yappr".to_owned()])
                .context("can't create a certificate")?;
            let made = Self::new(made.cert.der().to_vec(), made.signing_key.serialize_der());
            write_private(&key, &made.key)?;
            write_private(&certificate, &made.certificate)?;
            made
        };
        Ok(identity)
    }

    fn new(certificate: Vec<u8>, key: Vec<u8>) -> Self {
        Self {
            id: hex(&fingerprint(&certificate)[..8]),
            certificate,
            key,
        }
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        fingerprint(&self.certificate)
    }
}

/// A computer that may use this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: Kind,
    /// SHA-256 of its token. The token itself isn't kept.
    token: String,
    pub last_used: i64,
    /// Whether it may put text at this computer's cursor.
    #[serde(default)]
    pub may_type: bool,
}

pub struct Clients(Kept<Client>);

impl Clients {
    pub fn load(dir: &Path) -> Result<Self> {
        Kept::load(dir.join("clients.json")).map(Self)
    }

    pub fn list(&self) -> Vec<Client> {
        self.0.lock().clone()
    }

    /// Lets a computer in from now on. It gets the only copy of the token.
    pub fn add(&self, about: About) -> Result<Credentials> {
        let about = about.cleaned();
        let credentials = Credentials {
            client: hex(&random::<8>()),
            token: hex(&random::<32>()),
        };
        self.0.change(|list| {
            list.push(Client {
                id: credentials.client.clone(),
                name: about.name,
                kind: about.kind,
                token: hash(&credentials.token),
                last_used: now(),
                may_type: false,
            });
        })?;
        Ok(credentials)
    }

    pub fn check(&self, credentials: &Credentials) -> bool {
        let given = hash(&credentials.token);
        self.0.lock().iter().any(|c| {
            // The hash of a random token gives nothing away by its timing.
            c.id == credentials.client && c.token == given
        })
    }

    pub fn used(&self, id: &str, about: Option<About>) {
        let about = about.map(About::cleaned);
        let result = self.0.change(|list| {
            if let Some(client) = list.iter_mut().find(|c| c.id == id) {
                client.last_used = now();
                if let Some(about) = about {
                    (client.name, client.kind) = (about.name, about.kind);
                }
            }
        });
        if let Err(e) = result {
            log::warn!("{e:#}");
        }
    }

    pub fn is_phone(&self, id: &str) -> bool {
        self.list()
            .iter()
            .any(|c| c.id == id && c.kind == Kind::Phone)
    }

    pub fn may_type(&self, id: &str) -> bool {
        self.0.lock().iter().any(|c| c.id == id && c.may_type)
    }

    pub fn let_type(&self, id: &str, may: bool) -> Result<()> {
        self.0.change(|list| {
            if let Some(client) = list.iter_mut().find(|c| c.id == id) {
                client.may_type = may;
            }
        })
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        self.0.change(|list| {
            let before = list.len();
            list.retain(|c| c.id != id);
            list.len() < before
        })
    }
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// This computer's name and whether it is a laptop.
pub fn about_this_computer() -> About {
    let name = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let name = name.trim().split('.').next().unwrap_or_default().to_owned();
    let chassis = fs::read_to_string("/sys/class/dmi/id/chassis_type").unwrap_or_default();
    // Portable, laptop, notebook, sub-notebook, convertible, detachable.
    let portable = ["8", "9", "10", "14", "31", "32"].contains(&chassis.trim());
    About {
        name: clean(&name),
        kind: if portable {
            Kind::Laptop
        } else {
            Kind::Computer
        },
    }
}

/// Where others might reach this computer. Containers and virtual machines
/// have their own networks, which don't help. `usable` gets the name of each
/// interface.
pub fn addresses(usable: impl Fn(&str) -> bool) -> Vec<std::net::IpAddr> {
    let virtual_networks = ["docker", "br-", "veth", "virbr", "podman", "lxc", "vnet"];
    let mut found: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && !i.is_link_local())
        .filter(|i| !virtual_networks.iter().any(|v| i.name.starts_with(v)))
        .filter(|i| usable(&i.name))
        .map(|i| i.ip())
        .collect();
    found.sort_by_key(std::net::IpAddr::is_ipv6);
    found.dedup();
    // Privacy addresses pile up, and the code should stay short.
    let v6 = found.iter().position(std::net::IpAddr::is_ipv6);
    if let Some(first) = v6 {
        found.truncate(first + 1);
    }
    found.truncate(4);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;

    fn about(name: &str) -> About {
        About {
            name: name.into(),
            kind: Kind::Laptop,
        }
    }

    #[test]
    fn the_certificate_stays_the_same() {
        let temp = Temp::new();
        let first = Identity::load_or_create(&temp.0).unwrap();
        let again = Identity::load_or_create(&temp.0).unwrap();
        assert_eq!(
            (first.fingerprint(), &first.id),
            (again.fingerprint(), &again.id)
        );
        let other = Identity::load_or_create(&temp.0.join("other")).unwrap();
        assert_ne!(first.fingerprint(), other.fingerprint());
    }

    #[test]
    fn nobody_types_without_being_allowed_to() {
        let temp = Temp::new();
        let clients = Clients::load(&temp.0).unwrap();
        let [a, b] = ["phone", "other"].map(|n| clients.add(about(n)).unwrap().client);
        assert!(!clients.may_type(&a) && !clients.may_type("nobody"));
        clients.let_type(&a, true).unwrap();
        let clients = Clients::load(&temp.0).unwrap();
        assert!(clients.may_type(&a) && !clients.may_type(&b));
        // As version 1.0 wrote it.
        let file = temp.0.join("clients.json");
        let old = r#"[{"id":"x","name":"y","kind":"laptop","token":"z","last_used":1}]"#;
        fs::write(&file, old).unwrap();
        assert!(!Clients::load(&temp.0).unwrap().may_type("x"));
    }

    #[test]
    fn only_a_hash_of_the_token_is_kept() {
        let temp = Temp::new();
        let clients = Clients::load(&temp.0).unwrap();
        let credentials = clients.add(about("laptop\n\u{7}")).unwrap();
        let file = fs::read_to_string(temp.0.join("clients.json")).unwrap();
        assert!(!file.contains(&credentials.token));
        let clients = Clients::load(&temp.0).unwrap();
        assert_eq!(clients.list()[0].name, "laptop");
        assert!(clients.check(&credentials));
        let wrong = Credentials {
            token: hex(&random::<32>()),
            ..credentials.clone()
        };
        assert!(!clients.check(&wrong));
        assert!(clients.remove(&credentials.client).unwrap());
        assert!(!clients.check(&credentials) && !clients.remove("nobody").unwrap());
    }
}
