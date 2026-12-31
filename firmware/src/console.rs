//! The configuration port: a USB serial port that takes commands.

use adapter_core::{
    command::Command,
    line::{Input, LineEditor},
};
use alloc::string::String;
use embassy_futures::select::{Either, select};
use embassy_usb::class::cdc_acm::device::{CdcAcmError, ControlChanged, Receiver, Sender};
use embedded_io_async::Write;
use esp_hal::usb::otg::embassy_usb_device::Driver;

use crate::manager::{COMMANDS, REPLIES};

/// The largest bulk packet, at High Speed.
const MAX_PACKET_LEN: usize = 512;

const PROMPT: &[u8] = b"> ";

pub struct Console {
    pub tx: Sender<'static, Driver<'static>>,
    pub rx: Receiver<'static, Driver<'static>>,
    pub control: ControlChanged<'static>,
}

impl Console {
    pub async fn run(&mut self) -> ! {
        loop {
            self.rx.wait_connection().await;
            if let Err(error) = self.session().await {
                log::info!("the configuration port closed: {error:?}");
            }
        }
    }

    async fn session(&mut self) -> Result<(), CdcAcmError> {
        let mut editor = LineEditor::default();
        let mut packet = [0; MAX_PACKET_LEN];
        loop {
            let read = self.rx.read_packet(&mut packet);
            let len = match select(read, self.control.control_changed()).await {
                Either::First(Ok(len)) => len,
                Either::First(Err(_)) => return Err(CdcAcmError::NotConnected),
                Either::Second(()) => {
                    // The terminal is closed. The next one must not see its unfinished line.
                    if !self.control.dtr() {
                        editor.take();
                    }
                    continue;
                }
            };
            for &byte in &packet[..len] {
                match editor.push(byte) {
                    Input::Added => self.tx.write_all(&[byte]).await?,
                    Input::Erased => self.tx.write_all(b"\x08 \x08").await?,
                    Input::Ended => {
                        let line = editor.take();
                        self.tx.write_all(b"\r\n").await?;
                        self.run_line(&line).await?;
                        self.tx.write_all(PROMPT).await?;
                    }
                    Input::Ignored => {}
                }
            }
            Write::flush(&mut self.tx).await?;
        }
    }

    async fn run_line(&mut self, line: &[u8]) -> Result<(), CdcAcmError> {
        let Ok(line) = str::from_utf8(line) else {
            return self.print("the line is not UTF-8").await;
        };
        match Command::parse(line) {
            Ok(Some(command)) => {
                COMMANDS.send(command).await;
                let reply: String = REPLIES.receive().await;
                self.print(&reply).await
            }
            Ok(None) => Ok(()),
            Err(error) => self.print(error.message()).await,
        }
    }

    async fn print(&mut self, text: &str) -> Result<(), CdcAcmError> {
        for line in text.lines() {
            self.tx.write_all(line.as_bytes()).await?;
            self.tx.write_all(b"\r\n").await?;
        }
        Ok(())
    }
}
