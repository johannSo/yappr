//! Where other devices reach this computer.
//!
//! Usually at its own addresses. In a container those may only exist inside,
//! and nobody in there can find out what the ones outside are. Then someone
//! has to say it, or there is no pairing code: one with a wrong address would
//! only look as if it worked.

use super::identity::addresses;
use anyhow::{Result, bail};
use std::{
    mem,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    os::fd::AsRawFd,
};

/// The addresses others use, such as `192.168.1.20` or `192.168.1.20:8000`.
const ADDRESS: &str = "YAPPR_ADDRESS";
/// Is set in the container image.
const CONTAINER: &str = "YAPPR_CONTAINER";
/// As many as fit into a code.
const MOST: usize = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reach {
    /// At every address this computer has.
    #[default]
    Own,
    /// The same, without those that only exist inside the container.
    FromContainer,
    /// Someone said where.
    Told {
        addresses: Vec<IpAddr>,
        /// If it's another one than Yappr listens on.
        port: Option<u16>,
    },
}

pub fn in_container() -> bool {
    std::env::var_os(CONTAINER).is_some()
}

impl Reach {
    pub fn from_env() -> Result<Self> {
        match std::env::var(ADDRESS) {
            // Empty is how compose files leave something out.
            Ok(text) if !text.trim().is_empty() => Self::parse(&text),
            _ if in_container() => Ok(Self::FromContainer),
            _ => Ok(Self::Own),
        }
    }

    fn parse(text: &str) -> Result<Self> {
        let mut addresses = Vec::new();
        let mut ports = Vec::new();
        for part in text.split([',', ' ']).filter(|p| !p.is_empty()) {
            let (ip, port) = match (part.parse::<IpAddr>(), part.parse::<SocketAddr>()) {
                (Ok(ip), _) => (ip, None),
                (_, Ok(both)) => (both.ip(), Some(both.port())),
                _ => bail!(
                    "{ADDRESS} has to be an IP address such as 192.168.1.20 or 192.168.1.20:8000, not {part}"
                ),
            };
            if ip.is_loopback() || ip.is_unspecified() || port == Some(0) {
                bail!("{ADDRESS} is {part}, which other devices can't reach");
            }
            if !addresses.contains(&ip) {
                addresses.push(ip);
            }
            ports.push(port);
        }
        // A code has room for one port.
        if ports.windows(2).any(|p| p[0] != p[1]) {
            bail!("every address in {ADDRESS} needs the same port");
        }
        if addresses.is_empty() || addresses.len() > MOST {
            bail!("{ADDRESS} needs one to {MOST} addresses");
        }
        let port = ports[0];
        Ok(Self::Told { addresses, port })
    }

    /// The best one first. Empty if there is none that others could use.
    pub fn addresses(&self) -> Vec<IpAddr> {
        match self {
            Self::Own => addresses(|_| true),
            Self::FromContainer => addresses(|name| !only_inside(name)),
            Self::Told { addresses, .. } => addresses.clone(),
        }
    }

    /// The port others use, if Yappr listens on `own`.
    pub fn port(&self, own: u16) -> u16 {
        match self {
            Self::Told { port, .. } => port.unwrap_or(own),
            _ => own,
        }
    }

    /// Why there is no address.
    pub fn problem(&self) -> &'static str {
        match self {
            Self::FromContainer => {
                "Yappr can't see from inside the container how other devices reach this computer; \
                 start the container with its address, such as YAPPR_ADDRESS=192.168.1.20"
            }
            _ => "this computer isn't in a network",
        }
    }
}

/// Whether a network interface leads only to the inside of this machine.
fn only_inside(name: &str) -> bool {
    is_inside(name, driver(name).as_deref())
}

/// It does if it's the container's end of a virtual cable to its host, or
/// belongs to slirp4netns. With the host's own network, a macvlan or Podman's
/// pasta, the addresses are real ones.
fn is_inside(name: &str, driver: Option<&str>) -> bool {
    name == "tap0" || driver == Some("veth")
}

/// What kind of network interface it is, as `ethtool -i` says.
fn driver(name: &str) -> Option<String> {
    const ETHTOOL_GDRVINFO: u32 = 3;
    // The size of `ethtool_drvinfo`: the question, then 32 bytes for the name
    // of the driver, then things that don't matter here.
    let mut info = [0_u32; 49];
    info[0] = ETHTOOL_GDRVINFO;
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    // SAFETY: zeros are a valid request, `info` is as long as the kernel's
    // answer, and both outlive the call. The name keeps its zero at the end.
    let answered = unsafe {
        let mut request: libc::ifreq = mem::zeroed();
        let room = request.ifr_name.len() - 1;
        for (to, from) in request.ifr_name[..room].iter_mut().zip(name.bytes()) {
            *to = from as libc::c_char;
        }
        request.ifr_ifru.ifru_data = info.as_mut_ptr().cast();
        libc::ioctl(socket.as_raw_fd(), libc::SIOCETHTOOL, &raw mut request) == 0
    };
    let bytes = info[1..9].iter().flat_map(|n| n.to_ne_bytes());
    let driver = bytes.take_while(|b| *b != 0).collect();
    answered.then(|| String::from_utf8(driver).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(text: &str) -> (Vec<String>, u16) {
        let reach = Reach::parse(text).unwrap();
        let addresses = reach.addresses().iter().map(IpAddr::to_string).collect();
        (addresses, reach.port(7411))
    }

    #[test]
    fn someone_can_say_where_it_is() {
        let one = |ip: &str, port| (vec![ip.to_owned()], port);
        assert_eq!(told("192.168.1.20"), one("192.168.1.20", 7411));
        assert_eq!(told(" 192.168.1.20:8000 "), one("192.168.1.20", 8000));
        assert_eq!(told("fd00::1"), one("fd00::1", 7411));
        assert_eq!(told("[fd00::1]:8000"), one("fd00::1", 8000));
        let both = vec!["192.168.1.20".to_owned(), "100.64.0.3".to_owned()];
        assert_eq!(told("192.168.1.20, 100.64.0.3"), (both, 7411));
    }

    #[test]
    fn an_address_nobody_could_use_is_refused() {
        for wrong in [
            "server",
            "192.168.1",
            "http://192.168.1.20",
            "127.0.0.1",
            "0.0.0.0:7411",
            "192.168.1.20:0",
            "192.168.1.20:7411,10.0.0.5:8000",
            "192.168.1.20:7411,10.0.0.5",
            "10.0.0.1,10.0.0.2,10.0.0.3,10.0.0.4,10.0.0.5",
            ",",
        ] {
            assert!(Reach::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_cable_into_the_container_is_recognised() {
        assert!(is_inside("eth0", Some("veth")));
        assert!(is_inside("tap0", Some("tun")));
        // In the network of the house, though they are virtual too.
        assert!(!is_inside("eth0", Some("macvlan")));
        assert!(!is_inside("eth0", Some("ipvlan")));
        assert!(!is_inside("wlan0", Some("iwlwifi")));
        // Podman's pasta calls its interface like the computer's own.
        assert!(!is_inside("enp5s0", Some("tun")));
        // Some don't say.
        assert!(!is_inside("eth0", None));
        assert_eq!(driver("not-there"), None);
    }

    #[test]
    fn a_container_without_an_address_says_what_to_do() {
        assert!(Reach::FromContainer.problem().contains("YAPPR_ADDRESS="));
        assert!(!Reach::Own.problem().contains("YAPPR_ADDRESS"));
    }
}
