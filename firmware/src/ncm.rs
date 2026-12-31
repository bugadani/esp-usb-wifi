//! The USB network card that the host sees.

use embassy_futures::join::join;
use embassy_net_driver_channel::{self as channel, RxRunner, StateRunner, TxRunner};
use embassy_usb::class::cdc_ncm::device::{CdcNcmClass, Receiver, Sender};
use esp_hal::usb::otg::embassy_usb_device::Driver;
use static_cell::ConstStaticCell;
use xarxa_driver::{HardwareAddress, LinkState};

use crate::manager::JOINED;

/// The frames that can wait in each direction.
pub const QUEUE_LEN: usize = 4;

/// An Ethernet frame without its checksum.
pub const FRAME_LEN: usize = 1514;

pub type NetDevice = channel::Device<'static>;

pub struct NetworkCard {
    class: CdcNcmClass<'static, Driver<'static>>,
    channel: channel::Runner<'static>,
}

impl NetworkCard {
    pub fn new(
        class: CdcNcmClass<'static, Driver<'static>>,
        mac_address: [u8; 6],
    ) -> (Self, NetDevice) {
        static STATE: ConstStaticCell<channel::State<QUEUE_LEN, QUEUE_LEN>> =
            ConstStaticCell::new(channel::State::new());
        let (channel, device) = channel::new(
            STATE.take(),
            HardwareAddress::Ethernet(mac_address),
            FRAME_LEN,
        );
        (Self { class, channel }, device)
    }

    pub async fn run(self) {
        let (usb_tx, usb_rx) = self.class.split();
        let (state, rx, tx) = self.channel.split();
        join(from_host(usb_rx, state, rx), to_host(usb_tx, tx)).await;
    }
}

async fn from_host(
    mut usb: Receiver<'static, Driver<'static>>,
    state: StateRunner<'static>,
    mut frames: RxRunner<'static>,
) {
    let mut joined = JOINED
        .receiver()
        .expect("this is the only receiver of JOINED");
    loop {
        // `wait_connection` tells the host that the cable is in. The host then asks for an
        // address, which only the Wi-Fi network can give.
        joined.get_and(|&joined| joined).await;
        if usb.wait_connection().await.is_err() {
            continue;
        }
        state.set_link_state(LinkState::Up);
        loop {
            let mut frame = frames.rx_buf().await;
            frame.set_len(frame.capacity());
            let Ok(len) = usb.read_packet(&mut frame).await else {
                break;
            };
            frame.set_len(len);
            frames.rx(frame).await;
        }
        state.set_link_state(LinkState::Down);
    }
}

async fn to_host(mut usb: Sender<'static, Driver<'static>>, mut frames: TxRunner<'static>) {
    loop {
        let frame = frames.tx().await;
        if let Err(error) = usb.write_packet(&frame).await {
            log::debug!("the host did not take a frame: {error:?}");
        }
    }
}
