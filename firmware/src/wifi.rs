//! The Wi-Fi station of the chip.

use adapter_core::networks::Network;
use alloc::{format, string::String, vec::Vec};
use embassy_time::{Duration, with_timeout};
use esp_hal::peripherals::WIFI;
use esp_radio::wifi::{
    AuthenticationMethod, AuthenticationMethodConfig, Config, ConnectionError, ControllerConfig,
    Interface, WifiController, WifiError,
    scan::{AccessPointInfo, ScanConfig},
    sta::StationConfig,
};

// The driver can lose the event that ends an operation, so each wait has a limit.
const SCAN_TIMEOUT: Duration = Duration::from_secs(15);
const JOIN_TIMEOUT: Duration = Duration::from_secs(20);
const LEAVE_TIMEOUT: Duration = Duration::from_secs(2);
const LINK_CHECK_INTERVAL: Duration = Duration::from_secs(5);

pub type NetDevice = Interface;

pub struct Radio(WifiController<'static>);

pub struct AccessPoint {
    pub ssid: String,
    pub signal_dbm: i8,
    pub open: bool,
}

impl From<AccessPointInfo> for AccessPoint {
    fn from(info: AccessPointInfo) -> Self {
        Self {
            ssid: info.ssid.as_str().into(),
            signal_dbm: info.signal_strength,
            open: info.auth_method == Some(AuthenticationMethod::None),
        }
    }
}

/// Why the radio did not do what it was asked, for the user.
pub type Reason = String;

impl Radio {
    pub fn new(wifi: WIFI<'static>) -> Result<(Self, NetDevice), WifiError> {
        let config = ControllerConfig::default()
            .with_initial_config(Config::Station(StationConfig::default()));
        let controller = WifiController::new(wifi, config)?;
        Ok((Self(controller), Interface::station()))
    }

    pub async fn scan(&mut self) -> Result<Vec<AccessPoint>, Reason> {
        let config = ScanConfig::default();
        let result = with_timeout(SCAN_TIMEOUT, self.0.scan_async(&config))
            .await
            .map_err(|_| "timeout")?;
        let found = result.map_err(|error| format!("{error:?}"))?;
        Ok(found.into_iter().map(AccessPoint::from).collect())
    }

    /// Leaves the current network and joins another one.
    pub async fn join(&mut self, network: &Network) -> Result<(), Reason> {
        self.leave().await;
        let Ok(result) = with_timeout(JOIN_TIMEOUT, self.connect(network)).await else {
            // Only the event can be missing.
            if self.is_joined() {
                return Ok(());
            }
            // The driver still tries to join.
            self.leave().await;
            return Err("timeout".into());
        };
        result.map_err(|error| match error {
            ConnectionError::Failed(info) => format!("{:?}", info.reason),
            error => format!("{error:?}"),
        })
    }

    async fn connect(&mut self, network: &Network) -> Result<(), ConnectionError> {
        let authentication = match network.password() {
            // This is the weakest method that the radio accepts. It uses WPA3 when it can.
            Some(password) => AuthenticationMethodConfig::Wpa2Personal(password.try_into()?),
            None => AuthenticationMethodConfig::Open,
        };
        let config = StationConfig::default()
            .with_ssid(network.ssid().try_into()?)
            .with_authentication(authentication);
        self.0.set_config(&Config::Station(config))?;
        self.0.connect_async().await?;
        Ok(())
    }

    pub async fn leave(&mut self) {
        // Both errors mean that there is no network to leave.
        let _ = with_timeout(LEAVE_TIMEOUT, self.0.disconnect_async()).await;
    }

    pub fn is_joined(&self) -> bool {
        self.0.is_connected()
    }

    /// Returns the network that the radio is joined to.
    pub fn access_point(&self) -> Option<AccessPoint> {
        if !self.is_joined() {
            return None;
        }
        self.0.ap_info().ok().map(AccessPoint::from)
    }

    /// Waits until the radio is not joined to a network.
    pub async fn lost(&self) {
        while self.is_joined() {
            let event = with_timeout(LINK_CHECK_INTERVAL, self.0.wait_for_disconnect_async()).await;
            if let Ok(Ok(info)) = event {
                log::info!("lost {:?}: {:?}", info.ssid, info.reason);
            }
        }
    }
}
