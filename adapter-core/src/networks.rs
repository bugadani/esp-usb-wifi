//! The Wi-Fi networks that the adapter knows.

use heapless::{String, Vec};

const MAX_SSID_LEN: usize = 32;
const MAX_PASSWORD_LEN: usize = 64;
const MAX_NETWORKS: usize = 8;

/// The first byte of the stored form. Data with another value is not read.
const FORMAT: u8 = 1;

/// The largest size of [`KnownNetworks::to_bytes`].
pub const MAX_STORED_LEN: usize = 1 + MAX_NETWORKS * (1 + MAX_SSID_LEN + 1 + MAX_PASSWORD_LEN);

pub type Ssid = String<MAX_SSID_LEN>;

/// A network and what is needed to join it.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Network {
    ssid: Ssid,
    password: Option<String<MAX_PASSWORD_LEN>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidNetwork {
    Ssid,
    Password,
}

impl Network {
    /// Creates a network. Without a password, the network is open.
    ///
    /// The SSID has 1 to 32 bytes. The password is a WPA passphrase of 8 to 63 bytes, or a key of
    /// 64 hexadecimal digits.
    pub fn new(ssid: &str, password: Option<&str>) -> Result<Self, InvalidNetwork> {
        let ssid = parse_ssid(ssid)?;
        let password = password.map(parse_password).transpose()?;
        Ok(Self { ssid, password })
    }

    pub fn ssid(&self) -> &str {
        &self.ssid
    }

    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }
}

/// Checks the length of an SSID.
pub fn parse_ssid(ssid: &str) -> Result<Ssid, InvalidNetwork> {
    if ssid.is_empty() {
        return Err(InvalidNetwork::Ssid);
    }
    Ssid::try_from(ssid).map_err(|_| InvalidNetwork::Ssid)
}

fn parse_password(password: &str) -> Result<String<MAX_PASSWORD_LEN>, InvalidNetwork> {
    let valid = match password.len() {
        8..=63 => true,
        MAX_PASSWORD_LEN => password.bytes().all(|byte| byte.is_ascii_hexdigit()),
        _ => false,
    };
    if !valid {
        return Err(InvalidNetwork::Password);
    }
    String::try_from(password).map_err(|_| InvalidNetwork::Password)
}

/// Up to 8 networks, the last joined one first.
#[derive(Clone, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct KnownNetworks(Vec<Network, MAX_NETWORKS>);

impl KnownNetworks {
    pub fn iter(&self) -> impl Iterator<Item = &Network> {
        self.0.iter()
    }

    /// Puts a network first. It replaces the entry with the same SSID. When the list is full, the
    /// last entry goes.
    pub fn remember(&mut self, network: Network) {
        self.forget(network.ssid());
        if self.0.is_full() {
            self.0.pop();
        }
        let inserted = self.0.insert(0, network);
        assert!(inserted.is_ok(), "the list has room");
    }

    /// Removes a network. Returns whether the list had it.
    pub fn forget(&mut self, ssid: &str) -> bool {
        let len = self.0.len();
        self.0.retain(|known| known.ssid() != ssid);
        self.0.len() != len
    }

    pub fn to_bytes(&self) -> Vec<u8, MAX_STORED_LEN> {
        let mut bytes = Vec::new();
        let mut write = |part: &[u8]| {
            bytes
                .extend_from_slice(part)
                .expect("MAX_STORED_LEN covers a full list");
        };
        write(&[FORMAT]);
        for network in self.iter() {
            // An open network has a password of length 0.
            for field in [network.ssid(), network.password().unwrap_or_default()] {
                write(&[field.len() as u8]);
                write(field.as_bytes());
            }
        }
        bytes
    }

    /// Reads the result of [`Self::to_bytes`]. Returns `None` for anything else.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (&FORMAT, mut rest) = bytes.split_first()? else {
            return None;
        };
        let mut networks = Vec::new();
        while !rest.is_empty() {
            let ssid = take_field(&mut rest)?;
            let password = take_field(&mut rest)?;
            let password = Some(password).filter(|password| !password.is_empty());
            let network = Network::new(ssid, password).ok()?;
            networks.push(network).ok()?;
        }
        Some(Self(networks))
    }
}

fn take_field<'a>(bytes: &mut &'a [u8]) -> Option<&'a str> {
    let (&len, rest) = bytes.split_first()?;
    let (field, rest) = rest.split_at_checked(usize::from(len))?;
    *bytes = rest;
    str::from_utf8(field).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(ssid: &str) -> Network {
        Network::new(ssid, Some("password")).unwrap()
    }

    fn ssids(networks: &KnownNetworks) -> std::vec::Vec<&str> {
        networks.iter().map(Network::ssid).collect()
    }

    #[test]
    fn network_checks_the_lengths() {
        let ssid = "s".repeat(32);
        let too_long = "s".repeat(33);
        let passphrase = "é".repeat(31);
        let key = "0aF9".repeat(16);
        let not_a_key = "x".repeat(64);

        assert!(Network::new(&ssid, None).is_ok());
        assert_eq!(Network::new("", None), Err(InvalidNetwork::Ssid));
        assert_eq!(Network::new(&too_long, None), Err(InvalidNetwork::Ssid));

        for password in ["12345678", &passphrase, &key] {
            assert!(Network::new("ssid", Some(password)).is_ok(), "{password}");
        }
        for password in ["", "1234567", &not_a_key, &"0".repeat(65)] {
            let network = Network::new("ssid", Some(password));
            assert_eq!(network, Err(InvalidNetwork::Password), "{password}");
        }
    }

    #[test]
    fn a_joined_network_moves_to_the_front_with_its_new_password() {
        let mut networks = KnownNetworks::default();
        networks.remember(network("a"));
        networks.remember(network("b"));
        networks.remember(Network::new("a", None).unwrap());

        assert_eq!(ssids(&networks), ["a", "b"]);
        assert_eq!(networks.iter().next().unwrap().password(), None);
    }

    #[test]
    fn a_full_list_drops_the_oldest_network() {
        let mut networks = KnownNetworks::default();
        for ssid in ["1", "2", "3", "4", "5", "6", "7", "8", "9"] {
            networks.remember(network(ssid));
        }

        assert_eq!(ssids(&networks), ["9", "8", "7", "6", "5", "4", "3", "2"]);
    }

    #[test]
    fn forget_reports_if_the_network_was_known() {
        let mut networks = KnownNetworks::default();
        networks.remember(network("a"));

        assert!(!networks.forget("b"));
        assert!(networks.forget("a"));
        assert_eq!(networks, KnownNetworks::default());
    }

    #[test]
    fn the_largest_list_survives_storage() {
        let mut networks = KnownNetworks::default();
        for i in 0..MAX_NETWORKS {
            let ssid = format!("{i:032}");
            networks.remember(Network::new(&ssid, Some(&"a".repeat(64))).unwrap());
        }

        let bytes = networks.to_bytes();

        assert_eq!(bytes.len(), MAX_STORED_LEN);
        assert_eq!(KnownNetworks::from_bytes(&bytes), Some(networks));
    }

    #[test]
    fn an_open_network_survives_storage() {
        let mut networks = KnownNetworks::default();
        networks.remember(Network::new("open", None).unwrap());

        assert_eq!(
            KnownNetworks::from_bytes(&networks.to_bytes()),
            Some(networks)
        );
    }

    #[test]
    fn damaged_data_is_not_read() {
        let mut networks = KnownNetworks::default();
        networks.remember(network("ssid"));
        let bytes = networks.to_bytes();

        assert_eq!(KnownNetworks::from_bytes(&[]), None);
        assert_eq!(KnownNetworks::from_bytes(&[FORMAT + 1]), None);
        assert_eq!(KnownNetworks::from_bytes(&[FORMAT, 1, 0xFF, 0]), None);
        for len in 2..bytes.len() {
            assert_eq!(KnownNetworks::from_bytes(&bytes[..len]), None, "{len}");
        }
    }
}
