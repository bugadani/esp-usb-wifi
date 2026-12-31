//! The parts of the USB Wi-Fi adapter that do not depend on a chip.

#![cfg_attr(not(test), no_std)]

pub mod bridge;
pub mod command;
pub mod line;
pub mod networks;
pub mod store;
