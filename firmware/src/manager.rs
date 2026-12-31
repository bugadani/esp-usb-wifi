//! Keeps the radio on a known network and carries out the commands of the user.

use adapter_core::{
    command::{Command, HELP},
    networks::{KnownNetworks, Network},
};
use alloc::{
    format,
    string::{String, ToString},
};
use core::fmt::Write;
use embassy_futures::select::{Either, select};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, watch::Watch};
use embassy_time::{Duration, Instant, Timer};

use crate::{storage::Storage, wifi::Radio};

/// The pause between two rounds through the known networks.
const RETRY_INTERVAL: Duration = Duration::from_secs(10);

pub static COMMANDS: Channel<CriticalSectionRawMutex, Command, 1> = Channel::new();
/// Gets one reply to each command, in order.
pub static REPLIES: Channel<CriticalSectionRawMutex, String, 1> = Channel::new();
/// Whether the radio is joined to a network.
pub static JOINED: Watch<CriticalSectionRawMutex, bool, 1> = Watch::new_with(false);

pub struct Manager {
    radio: Radio,
    storage: Option<Storage>,
    known: KnownNetworks,
    /// Whether the storage has the current `known`.
    saved: bool,
}

impl Manager {
    /// Without a `storage`, the networks are lost at a reset.
    pub async fn new(radio: Radio, mut storage: Option<Storage>) -> Self {
        let known = match &mut storage {
            Some(storage) => storage.load().await.unwrap_or_else(|error| {
                log::error!("can't load the networks: {error:?}");
                KnownNetworks::default()
            }),
            None => KnownNetworks::default(),
        };
        let saved = storage.is_some();
        Self {
            radio,
            storage,
            known,
            saved,
        }
    }

    pub async fn run(&mut self) -> ! {
        let mut next_round = Instant::now();
        loop {
            let mut joined = self.radio.is_joined().await;
            if !joined && Instant::now() >= next_round {
                self.join_known().await;
                next_round = Instant::now() + RETRY_INTERVAL;
                joined = self.radio.is_joined().await;
            }

            JOINED.sender().send(joined);
            let change = async {
                if joined {
                    self.radio.link_event().await;
                } else {
                    Timer::at(next_round).await;
                }
            };
            if let Either::First(command) = select(COMMANDS.receive(), change).await {
                let reply = self.handle(command).await;
                REPLIES.send(reply).await;
            }
        }
    }

    async fn join_known(&mut self) {
        for network in self.known.clone().iter() {
            if !COMMANDS.is_empty() {
                return;
            }
            match self.radio.join(network).await {
                Ok(()) => {
                    log::info!("joined {:?}", network.ssid());
                    self.remember(network.clone()).await;
                    return;
                }
                Err(reason) => log::info!("can't join {:?}: {reason}", network.ssid()),
            }
        }
    }

    async fn handle(&mut self, command: Command) -> String {
        match command {
            Command::Help => HELP.to_string(),
            Command::Scan => self.scan().await,
            Command::Join(network) => self.join(network).await,
            Command::Status => match self.radio.access_point().await {
                Some(joined) => format!("joined {:?}, {} dBm", joined.ssid, joined.signal_dbm),
                None => "not joined".to_string(),
            },
            Command::Known => {
                let mut reply = String::new();
                for network in self.known.iter() {
                    let _ = writeln!(reply, "{:?}", network.ssid());
                }
                reply
            }
            Command::Forget(ssid) => self.forget(&ssid).await,
        }
    }

    async fn scan(&mut self) -> String {
        let mut found = match self.radio.scan().await {
            Ok(found) => found,
            Err(reason) => return format!("can't scan: {reason}"),
        };
        found.sort_unstable_by_key(|network| core::cmp::Reverse(network.signal_dbm));

        let mut reply = String::new();
        for network in found {
            let security = if network.open { "open  " } else { "secure" };
            let _ = writeln!(
                reply,
                "{:4} dBm  {security}  {:?}",
                network.signal_dbm, network.ssid
            );
        }
        reply
    }

    async fn join(&mut self, network: Network) -> String {
        if let Err(reason) = self.radio.join(&network).await {
            return format!("can't join: {reason}");
        }
        if self.remember(network).await {
            "joined".to_string()
        } else {
            "joined, but the network is not saved".to_string()
        }
    }

    async fn forget(&mut self, ssid: &str) -> String {
        if !self.known.forget(ssid) {
            return "this network is not known".to_string();
        }
        let saved = self.save().await;
        if self
            .radio
            .access_point()
            .await
            .is_some_and(|joined| joined.ssid == ssid)
        {
            self.radio.leave().await;
        }
        if saved {
            "forgotten".to_string()
        } else {
            "forgotten until the next reset, the change is not saved".to_string()
        }
    }

    /// Returns whether the network is in the storage.
    async fn remember(&mut self, network: Network) -> bool {
        if self.known.iter().next() != Some(&network) {
            self.known.remember(network);
            self.saved = false;
        }
        self.saved || self.save().await
    }

    async fn save(&mut self) -> bool {
        let result = match &mut self.storage {
            Some(storage) => storage.save(&self.known).await,
            None => return false,
        };
        if let Err(error) = &result {
            log::error!("can't save the networks: {error:?}");
        }
        self.saved = result.is_ok();
        self.saved
    }
}
