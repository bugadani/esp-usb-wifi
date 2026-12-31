//! SDIO with four data lines.

use embassy_net_esp_hosted::iface::sdio::SdioInterface;
use esp_hal::{
    Async,
    peripherals::{SDHOST, SDMMC_SLOT1},
    sdmmc::{Config, SdHostController, Slot, SlotConfig},
};
use static_cell::StaticCell;

use super::Pins;

pub const NAME: &str = "SDIO";

const CLOCK_HZ: u32 = 40_000_000;

pub type Bus = SdioInterface<Slot<'static, 1, Async>>;

pub fn open_bus(pins: Pins, host: SDHOST<'static>, slot: SDMMC_SLOT1<'static>) -> Bus {
    static CONTROLLER: StaticCell<SdHostController<'static>> = StaticCell::new();
    let controller =
        SdHostController::new(host, Config::default()).expect("the configuration is valid");
    let [data0, data1, data2, data3] = pins.data;
    let slot = CONTROLLER
        .init(controller)
        .slot(slot, SlotConfig::default())
        .with_clk(pins.clock)
        .with_cmd(pins.command)
        .with_data0(data0)
        .with_data1(data1)
        .with_data2(data2)
        .with_data3(data3)
        .into_async();
    SdioInterface::new(slot, CLOCK_HZ)
}
