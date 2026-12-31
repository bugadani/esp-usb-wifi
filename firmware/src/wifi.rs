//! The Wi-Fi station of the chip.

use adapter_core::networks::Network;
use alloc::{format, string::String, vec::Vec};
use esp_hal::peripherals::WIFI;
use esp_radio::wifi::{
    AuthenticationMethod, AuthenticationMethodConfig, Config, ConnectionError, ControllerConfig,
    Interface, WifiController, WifiError,
    scan::{AccessPointInfo, ScanConfig},
    sta::StationConfig,
};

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
        let found = self
            .0
            .scan_async(&ScanConfig::default())
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok(found.into_iter().map(AccessPoint::from).collect())
    }

    /// Leaves the current network and joins another one.
    pub async fn join(&mut self, network: &Network) -> Result<(), Reason> {
        self.leave().await;
        self.connect(network).await.map_err(|error| match error {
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
        // The only error is that there is no network to leave.
        let _ = self.0.disconnect_async().await;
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
        // The only error is that the radio is not joined.
        if let Ok(info) = self.0.wait_for_disconnect_async().await {
            log::info!("lost {:?}: {:?}", info.ssid, info.reason);
        }
    }
}
