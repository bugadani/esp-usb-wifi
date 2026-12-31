//! The flash partition for the known networks.

use adapter_core::store::NetworkStore;
use embassy_embedded_hal::adapter::BlockingAsync;
use esp_bootloader_esp_idf::partitions::{
    DataPartitionSubType, Error, FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionType,
    read_partition_table,
};

pub type Storage = NetworkStore<BlockingAsync<FlashRegion<'static, 'static>>>;

/// Opens the NVS partition.
pub fn open(flash: &'static mut FlashStorage<'static>) -> Result<Storage, Error> {
    let mut buffer = [0; PARTITION_TABLE_MAX_LEN];
    let table = read_partition_table(flash, &mut buffer)?;
    let nvs = table
        .find_partition(PartitionType::Data(DataPartitionSubType::Nvs))?
        .ok_or(Error::Invalid)?;
    let len = nvs.len();
    let region = nvs.as_flash_region(flash)?;
    NetworkStore::new(BlockingAsync::new(region), len).map_err(|_| Error::NotAligned)
}
