//! Keeps the known networks in the NVS partition.

use adapter_core::networks::{KnownNetworks, MAX_STORED_LEN};
use embassy_embedded_hal::adapter::BlockingAsync;
use esp_bootloader_esp_idf::partitions::{
    self, DataPartitionSubType, FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionType,
    read_partition_table,
};
use sequential_storage::{
    Error,
    cache::{Cache, Uncached},
    map::{MapConfig, MapStorage},
};

const NETWORKS_KEY: u8 = 0;

/// Holds the networks and their key, rounded up to the 4-byte words of the flash.
const BUFFER_LEN: usize = (MAX_STORED_LEN + size_of::<u8>()).next_multiple_of(4);

type Flash = BlockingAsync<FlashRegion<'static, 'static>>;

pub type StorageError = Error<partitions::Error>;

pub struct Storage(MapStorage<u8, Flash, Cache<Uncached, Uncached, Uncached, u8>>);

impl Storage {
    pub fn new(flash: &'static mut FlashStorage<'static>) -> Result<Self, partitions::Error> {
        let mut buffer = [0; PARTITION_TABLE_MAX_LEN];
        let table = read_partition_table(flash, &mut buffer)?;
        let nvs = table
            .find_partition(PartitionType::Data(DataPartitionSubType::Nvs))?
            .ok_or(partitions::Error::Invalid)?;
        let config = MapConfig::try_new(0..nvs.len()).map_err(|_| partitions::Error::NotAligned)?;
        let region = nvs.as_flash_region(flash)?;
        Ok(Self(MapStorage::new(
            BlockingAsync::new(region),
            config,
            Cache::new_uncached(),
        )))
    }

    /// Loads the networks. An empty or foreign partition has none.
    pub async fn load(&mut self) -> Result<KnownNetworks, StorageError> {
        let mut buffer = [0; BUFFER_LEN];
        let stored = self.0.fetch_item::<&[u8]>(&mut buffer, &NETWORKS_KEY).await;
        match stored {
            Ok(stored) => Ok(stored
                .and_then(KnownNetworks::from_bytes)
                .unwrap_or_default()),
            Err(Error::Corrupted { .. }) => {
                log::warn!("the storage has unknown data, erasing it");
                self.0.erase_all().await?;
                Ok(KnownNetworks::default())
            }
            Err(error) => Err(error),
        }
    }

    pub async fn save(&mut self, networks: &KnownNetworks) -> Result<(), StorageError> {
        let mut buffer = [0; BUFFER_LEN];
        let bytes = networks.to_bytes();
        self.0
            .store_item(&mut buffer, &NETWORKS_KEY, &bytes.as_slice())
            .await
    }
}
