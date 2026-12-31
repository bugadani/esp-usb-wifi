#![no_std]
#![no_main]

extern crate alloc;

mod console;
mod manager;
mod ncm;
mod storage;
mod wifi;

use adapter_core::bridge;
use core::fmt::Write;
use embassy_executor::{Spawner, task};
use embassy_usb::{
    Builder, UsbDevice,
    class::{
        cdc_acm::device::{CdcAcmClass, Config as AcmConfig, State as AcmState},
        cdc_ncm::device::{CdcNcmClass, Config as NcmConfig, State as NcmState},
    },
};
use esp_backtrace as _;
use esp_bootloader_esp_idf::partitions::FlashStorage;
use esp_hal::{
    clock::CpuClock,
    flash::{self, Flash},
    ram,
    timer::timg::TimerGroup,
    usb::otg::{
        Usb,
        embassy_usb_device::{Config as DriverConfig, Driver},
    },
};
use static_cell::{ConstStaticCell, StaticCell};
use xarxa::StaticPool;
use xarxa_driver::{Driver as _, HardwareAddress};

use crate::{
    console::Console,
    manager::Manager,
    ncm::{FRAME_LEN, NetworkCard, QUEUE_LEN},
    wifi::Radio,
};

/// The bridge needs a buffer for each frame that can be somewhere: the two queues of the network
/// card, the frame that each of its two loops works on, and the frames of the radio.
type Pool = StaticPool<FRAME_LEN, { 2 * QUEUE_LEN + 2 + wifi::BUFFERS }>;

// The pid.codes test ID. It is only for development.
const USB_VENDOR_ID: u16 = 0x1209;
const USB_PRODUCT_ID: u16 = 0x0001;

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
async fn main(spawner: Spawner) {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    cfg_select! {
        // The USB port of the log is not the port of the adapter.
        feature = "esp32p4" => esp_log::init_usb!(peripherals),
        _ => esp_log::init_uart!(peripherals),
    }

    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: esp_bootloader_esp_idf::RECLAIMED_MEMORY_SIZE);
    esp_alloc::heap_allocator!(size: 64 * 1024);

    let timers = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timers.timer0);

    let radio = cfg_select! {
        feature = "esp32s3" => Radio::new(peripherals.WIFI),
        // The wiring of the ESP32-P4-Function-EV-Board.
        feature = "esp32p4" => {{
            let pins = wifi::Pins {
                clock: peripherals.GPIO18.into(),
                command: peripherals.GPIO19.into(),
                data: [
                    peripherals.GPIO14.into(),
                    peripherals.GPIO15.into(),
                    peripherals.GPIO16.into(),
                    peripherals.GPIO17.into(),
                ],
            };
            let bus = cfg_select! {
                feature = "hosted-spi" => wifi::open_bus(
                    pins,
                    peripherals.SPI2,
                    peripherals.DMA_AXI_CH0,
                    peripherals.GPIO6.into(),
                ),
                feature = "hosted-sdio" => {
                    wifi::open_bus(pins, peripherals.SDHOST, peripherals.SDMMC_SLOT1)
                }
            };
            Radio::new(spawner, bus, peripherals.GPIO54.into()).await
        }}
    };
    let (radio, wifi_device) = radio.expect("the radio starts");
    let HardwareAddress::Ethernet(mac_address) = wifi_device.hardware_address() else {
        panic!("a station has an Ethernet address");
    };

    let usb = cfg_select! {
        feature = "esp32s3" => {
            Usb::new_fs(peripherals.USB_FS, peripherals.GPIO20, peripherals.GPIO19)
        }
        feature = "esp32p4" => Usb::new_hs(peripherals.USB_HS),
    };
    // An access point only takes frames from the address of the station, so the host must use it.
    let (usb_device, network_card, console) = usb_functions(usb, mac_address);
    let (network_card, usb_net_device) = NetworkCard::new(network_card, mac_address);

    let storage = open_storage(Flash::new(peripherals.FLASH, Default::default()));
    let manager = Manager::new(radio, storage).await;

    spawner.spawn(run_usb(usb_device).unwrap());
    spawner.spawn(run_network_card(network_card).unwrap());
    spawner.spawn(run_bridge(wifi_device, usb_net_device).unwrap());
    spawner.spawn(run_console(console).unwrap());
    spawner.spawn(run_manager(manager).unwrap());
}

fn usb_functions(
    usb: Usb<'static>,
    mac_address: [u8; 6],
) -> (
    UsbDevice<'static, Driver<'static>>,
    CdcNcmClass<'static, Driver<'static>>,
    Console,
) {
    static SERIAL_NUMBER: StaticCell<heapless::String<12>> = StaticCell::new();
    let serial_number = SERIAL_NUMBER.init_with(heapless::String::new);
    for byte in mac_address {
        write!(serial_number, "{byte:02X}").expect("the string holds the address");
    }

    let mut config = embassy_usb::Config::new(USB_VENDOR_ID, USB_PRODUCT_ID);
    config.manufacturer = Some("esp-usb-wifi");
    config.product = Some("ESP USB Wi-Fi adapter");
    config.serial_number = Some(serial_number);
    config.max_power = 500;

    // The control endpoint, the network card and the serial port each get a packet, of up to 512
    // bytes at High Speed.
    static OUT_BUFFER: ConstStaticCell<[u8; 64 + 2 * 512]> = ConstStaticCell::new([0; _]);
    static CONFIG_DESCRIPTOR: ConstStaticCell<[u8; 256]> = ConstStaticCell::new([0; 256]);
    static BOS_DESCRIPTOR: ConstStaticCell<[u8; 64]> = ConstStaticCell::new([0; 64]);
    static CONTROL_BUFFER: ConstStaticCell<[u8; 64]> = ConstStaticCell::new([0; 64]);
    let mut builder = Builder::new(
        Driver::new(usb, OUT_BUFFER.take(), DriverConfig::default()),
        config,
        CONFIG_DESCRIPTOR.take(),
        BOS_DESCRIPTOR.take(),
        &mut [],
        CONTROL_BUFFER.take(),
    );

    static NCM_STATE: StaticCell<NcmState<'static>> = StaticCell::new();
    let network_card = CdcNcmClass::new(
        &mut builder,
        NCM_STATE.init_with(NcmState::new),
        NcmConfig::new(mac_address),
    );

    static ACM_STATE: StaticCell<AcmState<'static>> = StaticCell::new();
    let serial_port = CdcAcmClass::new(
        &mut builder,
        ACM_STATE.init_with(AcmState::new),
        AcmConfig::new(),
    );
    let (tx, rx, control) = serial_port.split_with_control();

    (builder.build(), network_card, Console { tx, rx, control })
}

fn open_storage(
    flash: Result<FlashStorage<'static>, flash::ConfigError>,
) -> Option<storage::Storage> {
    static FLASH: StaticCell<FlashStorage<'static>> = StaticCell::new();
    let flash = flash
        .inspect_err(|error| log::error!("can't use the flash: {error:?}"))
        .ok()?;
    storage::open(FLASH.init(flash))
        .inspect_err(|error| log::error!("can't open the storage: {error:?}"))
        .ok()
}

#[task]
async fn run_usb(mut device: UsbDevice<'static, Driver<'static>>) {
    device.run().await
}

#[task]
async fn run_network_card(card: NetworkCard) {
    card.run().await
}

#[task]
async fn run_bridge(wifi: wifi::NetDevice, usb: ncm::NetDevice) {
    static POOL: ConstStaticCell<Pool> = ConstStaticCell::new(Pool::new());
    bridge::run(wifi, usb, POOL.take()).await
}

#[task]
async fn run_console(mut console: Console) {
    console.run().await
}

#[task]
async fn run_manager(mut manager: Manager) {
    manager.run().await
}
