//! Keeps the known networks in flash.

use embedded_storage_async::nor_flash::NorFlash;
use sequential_storage::{
    Error,
    cache::{Cache, Uncached},
    map::{MapConfig, MapConfigError, MapStorage},
};

use crate::networks::{KnownNetworks, MAX_STORED_LEN};

const NETWORKS_KEY: u8 = 0;

/// Holds the networks and their key, rounded up to the largest flash word.
const BUFFER_LEN: usize = (MAX_STORED_LEN + size_of::<u8>()).next_multiple_of(32);

pub struct NetworkStore<F: NorFlash>(MapStorage<u8, F, Cache<Uncached, Uncached, Uncached, u8>>);

impl<F: NorFlash> NetworkStore<F> {
    /// Uses the first `len` bytes of `flash`.
    pub fn new(flash: F, len: u32) -> Result<Self, MapConfigError> {
        let config = MapConfig::try_new(0..len)?;
        Ok(Self(MapStorage::new(flash, config, Cache::new_uncached())))
    }

    /// Loads the networks. Erases the flash if it holds no networks.
    pub async fn load(&mut self) -> Result<KnownNetworks, Error<F::Error>> {
        let mut buffer = [0; BUFFER_LEN];
        let stored = self.0.fetch_item::<&[u8]>(&mut buffer, &NETWORKS_KEY).await;
        match stored {
            Ok(Some(bytes)) => Ok(KnownNetworks::from_bytes(bytes).unwrap_or_default()),
            // Data of other firmware can look like empty pages. A later `save` would write over
            // it without an erase, and the result would not be readable.
            Ok(None) | Err(Error::Corrupted { .. }) => {
                self.0.erase_all().await?;
                Ok(KnownNetworks::default())
            }
            Err(error) => Err(error),
        }
    }

    pub async fn save(&mut self, networks: &KnownNetworks) -> Result<(), Error<F::Error>> {
        let mut buffer = [0; BUFFER_LEN];
        let bytes = networks.to_bytes();
        self.0
            .store_item(&mut buffer, &NETWORKS_KEY, &bytes.as_slice())
            .await
    }
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;

    use embassy_futures::block_on;
    use embedded_storage_async::nor_flash::{ErrorType, ReadNorFlash};

    use super::*;
    use crate::networks::Network;

    const LEN: usize = 0x6000;

    /// A write only clears bits, as in NOR flash.
    struct FakeFlash<'a>(&'a mut [u8]);

    impl ErrorType for FakeFlash<'_> {
        type Error = Infallible;
    }

    impl ReadNorFlash for FakeFlash<'_> {
        const READ_SIZE: usize = 1;

        async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Infallible> {
            bytes.copy_from_slice(&self.0[offset as usize..][..bytes.len()]);
            Ok(())
        }

        fn capacity(&self) -> usize {
            self.0.len()
        }
    }

    impl NorFlash for FakeFlash<'_> {
        const WRITE_SIZE: usize = 4;
        const ERASE_SIZE: usize = 4096;

        async fn erase(&mut self, from: u32, to: u32) -> Result<(), Infallible> {
            self.0[from as usize..to as usize].fill(0xFF);
            Ok(())
        }

        async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Infallible> {
            for (cell, byte) in self.0[offset as usize..].iter_mut().zip(bytes) {
                *cell &= byte;
            }
            Ok(())
        }
    }

    fn open(flash: &mut [u8]) -> NetworkStore<FakeFlash<'_>> {
        NetworkStore::new(FakeFlash(flash), LEN as u32).unwrap()
    }

    /// Saves a network after a first load, and loads it again as after a reset.
    fn assert_network_survives_a_reset(flash: &mut [u8]) {
        let mut store = open(flash);
        let mut networks = block_on(store.load()).unwrap();
        assert_eq!(networks, KnownNetworks::default());
        networks.remember(Network::new("phone", Some("password")).unwrap());
        block_on(store.save(&networks)).unwrap();

        assert_eq!(block_on(open(flash).load()).unwrap(), networks);
    }

    #[test]
    fn networks_survive_a_reset_on_blank_flash() {
        assert_network_survives_a_reset(&mut [0xFF; LEN]);
    }

    #[test]
    fn networks_survive_a_reset_on_flash_with_an_esp_idf_nvs() {
        let mut flash = [0xFF; LEN];
        // The header of an active NVS page: state, sequence number, version and checksum.
        flash[..4].copy_from_slice(&0xFFFF_FFFE_u32.to_le_bytes());
        flash[4..8].fill(0);
        flash[8] = 0xFE;
        flash[28..32].copy_from_slice(&[0x12, 0x9A, 0x45, 0x33]);
        // 20 entries of 32 bytes, each with 2 bits in the bitmap that starts at byte 32.
        flash[32..37].fill(0b1010_1010);
        flash[64..64 + 20 * 32].fill(0x5A);

        assert_network_survives_a_reset(&mut flash);
    }

    #[test]
    fn networks_survive_a_reset_on_flash_with_random_data() {
        assert_network_survives_a_reset(&mut [0x5A; LEN]);
    }
}
