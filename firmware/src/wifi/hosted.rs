//! An ESP32-C6 with the ESP-Hosted firmware as the radio.

#[cfg_attr(feature = "hosted-spi", path = "hosted/spi.rs")]
#[cfg_attr(feature = "hosted-sdio", path = "hosted/sdio.rs")]
mod bus;

use adapter_core::networks::Network;
use alloc::{format, string::String, vec::Vec};
use core::pin::pin;
use embassy_executor::{Spawner, task};
use embassy_futures::select::{Either, select};
use embassy_net_esp_hosted::{self as hosted, Control, NetDriver, Runner, Security, Status};
use embassy_time::{Duration, TimeoutError, Timer, with_timeout};
use esp_hal::{
    gpio::{AnyPin, Level, Output, OutputConfig},
    system::software_reset,
};
use static_cell::StaticCell;

pub use bus::{Bus, open_bus};

use super::{AccessPoint, JOIN_TIMEOUT, LEAVE_TIMEOUT, Reason, SCAN_TIMEOUT};

const START_TIMEOUT: Duration = Duration::from_secs(10);
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const STATUS_ATTEMPTS: usize = 3;
/// The time for a late answer to arrive, so that the next request does not take it.
const LATE_ANSWER_TIME: Duration = Duration::from_secs(1);
const LINK_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// The 802.11 reason for the end of an association that was not used.
const ASSOCIATION_EXPIRED: u32 = 4;

/// The co-processor reports the end of a connection about 4 ms after it answers the request to
/// leave.
const LEAVE_EVENT_TIME: Duration = Duration::from_millis(100);

const MAX_SCAN_RESULTS: usize = 32;

pub type NetDevice = NetDriver<'static>;

/// The most frame buffers that a [`NetDevice`] owns: its two queues of 4 frames, and the frame that
/// the runner works on in each direction.
pub const BUFFERS: usize = 2 * 4 + 2;

/// The pins between the two chips that both transports use.
pub struct Pins {
    pub clock: AnyPin<'static>,
    /// The command line of SDIO, or the chip select of SPI.
    pub command: AnyPin<'static>,
    pub data: [AnyPin<'static>; 4],
}

pub struct Radio(Control<'static>);

impl Radio {
    /// Starts the co-processor and waits until it answers.
    pub async fn new(
        spawner: Spawner,
        bus: Bus,
        reset: AnyPin<'static>,
    ) -> Result<(Self, NetDevice), hosted::Error> {
        static STATE: StaticCell<hosted::State> = StaticCell::new();
        let reset = Output::new(reset, Level::High, OutputConfig::default());
        let hosted::HostedResources {
            net_device,
            mut control,
            runner,
        } = hosted::new(STATE.init_with(hosted::State::new), bus, reset);
        spawner.spawn(run_bus(runner).unwrap());

        {
            let mut start = pin!(control.init());
            loop {
                match select(&mut start, Timer::after(START_TIMEOUT)).await {
                    Either::First(result) => break result?,
                    Either::Second(()) => log::error!(
                        "the co-processor does not answer over {}, is its firmware built for that?",
                        bus::NAME
                    ),
                }
            }
        }
        match with_timeout(VERSION_TIMEOUT, control.get_fw_version()).await {
            Ok(Ok(version)) => log::info!("the co-processor runs {version:?}"),
            error => log::warn!("the co-processor does not tell its version: {error:?}"),
        }
        Ok((Self(control), net_device))
    }

    pub async fn scan(&mut self) -> Result<Vec<AccessPoint>, Reason> {
        let mut found = heapless::Vec::<_, MAX_SCAN_RESULTS>::new();
        with_timeout(SCAN_TIMEOUT, self.0.scan(&mut found))
            .await
            .map_err(|_| "timeout")?
            .map_err(|error| format!("{error:?}"))?;
        Ok(found
            .into_iter()
            .map(|network| AccessPoint {
                ssid: ssid(&network.ssid),
                signal_dbm: signal_dbm(network.rssi),
                open: network.security == Security::Open,
            })
            .collect())
    }

    /// Leaves the current network and joins another one.
    pub async fn join(&mut self, network: &Network) -> Result<(), Reason> {
        self.leave().await;
        let mut result = self.connect(network).await;
        // An access point that still knows the station from before a reset ends the first attempt.
        if let Ok(Err(hosted::Error::Failed(ASSOCIATION_EXPIRED))) = result {
            result = self.connect(network).await;
        }
        let reason = match result {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(error)) => format!("{error:?}"),
            Err(_) => "timeout".into(),
        };
        // The co-processor can still try to join.
        self.leave().await;
        Err(reason)
    }

    async fn connect(
        &mut self,
        network: &Network,
    ) -> Result<Result<(), hosted::Error>, TimeoutError> {
        let password = network.password().unwrap_or_default();
        with_timeout(JOIN_TIMEOUT, self.0.connect(network.ssid(), password)).await
    }

    pub async fn leave(&mut self) {
        // Both errors mean that there is no network to leave.
        let _ = with_timeout(LEAVE_TIMEOUT, self.0.disconnect()).await;
        // The driver would take a later event as the result of the next `connect`.
        Timer::after(LEAVE_EVENT_TIME).await;
    }

    pub async fn is_joined(&mut self) -> bool {
        self.status().await.is_some()
    }

    /// Returns the network that the radio is joined to.
    pub async fn access_point(&mut self) -> Option<AccessPoint> {
        self.status().await.map(|status| AccessPoint {
            ssid: ssid(&status.ssid),
            signal_dbm: signal_dbm(status.rssi),
            open: status.security == Security::Open,
        })
    }

    /// Waits until the network can be lost. [`Self::is_joined`] then tells whether it is.
    pub async fn link_event(&self) {
        Timer::after(LINK_CHECK_INTERVAL).await;
    }

    async fn status(&mut self) -> Option<Status> {
        for _ in 0..STATUS_ATTEMPTS {
            match with_timeout(STATUS_TIMEOUT, self.0.get_status()).await {
                Ok(Ok(status)) => return Some(status),
                // The co-processor answers with an error code when it is not joined.
                Ok(Err(hosted::Error::Failed(_))) => return None,
                // A lost or a wrong answer says nothing about the connection.
                error => log::warn!("the co-processor does not tell its status: {error:?}"),
            }
            Timer::after(LATE_ANSWER_TIME).await;
        }
        None
    }
}

fn ssid(padded: &str) -> String {
    padded.trim_end_matches('\0').into()
}

fn signal_dbm(rssi: i32) -> i8 {
    rssi.clamp(i8::MIN.into(), i8::MAX.into()) as i8
}

#[task]
async fn run_bus(mut runner: Runner<'static, Bus, Output<'static>>) {
    let Err(error) = runner.run().await else {
        return;
    };
    log::error!("lost the co-processor: {error:?}");
    // The radio can only start together with the rest of the adapter.
    software_reset()
}
