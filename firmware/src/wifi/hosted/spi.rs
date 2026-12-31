//! Half-duplex SPI with four data lines.

use embassy_net_esp_hosted::iface::hd_spi::{HdCommand, HdSpi, HdSpiInterface};
use esp_hal::{
    Async, dma_rx_buffer, dma_tx_buffer,
    gpio::{AnyPin, Input, InputConfig, Pull},
    peripherals::{DMA_AXI_CH0, SPI2},
    spi::{
        Mode,
        master::{Address, Command, Config, DataMode, Spi, SpiDma},
    },
    time::Rate,
};

use super::Pins;

pub const NAME: &str = "SPI";

/// The size of the largest transfer of ESP-Hosted.
const MAX_TRANSFER: usize = 1600;

const DUMMY_CYCLES: u8 = 8;

pub type Bus = HdSpiInterface<QuadSpi, Input<'static>>;

pub struct QuadSpi(SpiDma<'static, Async>);

pub fn open_bus(
    pins: Pins,
    spi: SPI2<'static>,
    dma: DMA_AXI_CH0<'static>,
    data_ready: AnyPin<'static>,
) -> Bus {
    let config = Config::default()
        .with_frequency(Rate::from_mhz(40))
        .with_mode(Mode::_3);
    let [data0, data1, data2, data3] = pins.data;
    let spi = Spi::new(spi, config)
        .expect("the configuration is valid")
        .with_sck(pins.clock)
        .with_cs(pins.command)
        .with_sio0(data0)
        .with_sio1(data1)
        .with_sio2(data2)
        .with_sio3(data3)
        .with_dma(dma)
        .with_buffers(
            dma_rx_buffer!(MAX_TRANSFER).expect("the buffer is valid"),
            dma_tx_buffer!(MAX_TRANSFER).expect("the buffer is valid"),
        )
        .into_async();
    let data_ready = Input::new(data_ready, InputConfig::default().with_pull(Pull::Down));
    HdSpiInterface::new(QuadSpi(spi), data_ready)
}

fn header(command: HdCommand, addr: u32) -> (Command, Address) {
    (
        Command::_8Bit(command.quad_spi().into(), DataMode::Single),
        Address::_8Bit(addr, DataMode::Quad),
    )
}

impl HdSpi for QuadSpi {
    async fn read(&mut self, command: HdCommand, addr: u32, buf: &mut [u8]) {
        let (command, address) = header(command, addr);
        let read =
            self.0
                .half_duplex_read_async(DataMode::Quad, command, address, DUMMY_CYCLES, buf);
        if let Err(error) = read.await {
            log::warn!("can't read from the co-processor: {error:?}");
            // The buffer can still hold the last sent frame.
            buf.fill(0);
        }
    }

    async fn write(&mut self, command: HdCommand, addr: u32, buf: &[u8]) {
        let (command, address) = header(command, addr);
        let write =
            self.0
                .half_duplex_write_async(DataMode::Quad, command, address, DUMMY_CYCLES, buf);
        if let Err(error) = write.await {
            log::warn!("can't write to the co-processor: {error:?}");
        }
    }
}
