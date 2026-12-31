//! The Wi-Fi station, on the radio of the chip or on a co-processor.

use alloc::string::String;
use embassy_time::Duration;

#[cfg_attr(feature = "esp32s3", path = "wifi/native.rs")]
#[cfg_attr(feature = "esp32p4", path = "wifi/hosted.rs")]
mod radio;

pub use radio::*;

// The radio can lose the event that ends an operation, so each wait has a limit.
const SCAN_TIMEOUT: Duration = Duration::from_secs(15);
const JOIN_TIMEOUT: Duration = Duration::from_secs(20);
const LEAVE_TIMEOUT: Duration = Duration::from_secs(2);

pub struct AccessPoint {
    pub ssid: String,
    pub signal_dbm: i8,
    pub open: bool,
}

/// Why the radio did not do what it was asked, for the user.
pub type Reason = String;
