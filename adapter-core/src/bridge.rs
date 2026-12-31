//! Forwards Ethernet frames between two network drivers.

use core::{
    future::poll_fn,
    task::{Context, Poll},
};

use xarxa::Pool;
use xarxa_driver::{Driver, LinkState};

/// Forwards frames between `a` and `b` forever.
///
/// Frames for a driver whose link is down are dropped. When a driver has no room to transmit, the
/// frames wait in the receive queue of the other one.
///
/// `pool` must hold more buffers than the two drivers can own together. Nothing wakes the bridge
/// when a buffer returns to an empty pool.
///
/// # Panics
///
/// Panics if a driver can't register a waker.
pub async fn run(mut a: impl Driver, mut b: impl Driver, pool: &'static impl Pool) -> ! {
    poll_fn(|cx| poll(&mut a, &mut b, pool, cx)).await
}

fn poll<T>(
    a: &mut impl Driver,
    b: &mut impl Driver,
    pool: &'static impl Pool,
    cx: &mut Context<'_>,
) -> Poll<T> {
    // An event between the last check of a queue and the registration would be lost, so the
    // registration comes first.
    a.register_waker(cx.waker())
        .expect("the driver supports wakers");
    b.register_waker(cx.waker())
        .expect("the driver supports wakers");

    forward(a, b, pool);
    forward(b, a, pool);

    Poll::Pending
}

fn forward(from: &mut impl Driver, to: &mut impl Driver, pool: &'static impl Pool) {
    loop {
        for _ in 0..from.rx_wanted().count {
            let Some(buffer) = pool.alloc() else { break };
            from.rx_give(buffer);
        }

        let link = to.link_state();
        if link == LinkState::Up && !to.can_transmit() {
            return;
        }
        let Some(frame) = from.receive() else { return };
        if link == LinkState::Up {
            // A frame comes back when the link went down after the check. It is lost, as on a
            // cable.
            drop(to.transmit(frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::{Wake, Waker},
    };

    use xarxa::StaticPool;
    use xarxa_driver::{Capabilities, DriverBuf, HardwareAddress, NotSupported, RxWanted};

    use super::*;

    struct FakeDriver {
        link: LinkState,
        empty: Vec<DriverBuf>,
        incoming: VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
        room: usize,
        waker: Option<Waker>,
    }

    impl FakeDriver {
        fn new(incoming: &[&[u8]]) -> Self {
            Self {
                link: LinkState::Up,
                empty: Vec::new(),
                incoming: incoming.iter().map(|frame| frame.to_vec()).collect(),
                sent: Vec::new(),
                room: usize::MAX,
                waker: None,
            }
        }
    }

    impl Driver for FakeDriver {
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }

        fn hardware_address(&self) -> HardwareAddress {
            HardwareAddress::Ethernet([2, 0, 0, 0, 0, 1])
        }

        fn link_state(&mut self) -> LinkState {
            self.link
        }

        fn register_waker(&mut self, waker: &Waker) -> Result<(), NotSupported> {
            self.waker = Some(waker.clone());
            Ok(())
        }

        fn rx_wanted(&mut self) -> RxWanted {
            RxWanted {
                count: 2 - self.empty.len(),
                starved: self.empty.is_empty(),
            }
        }

        fn rx_give(&mut self, buffer: DriverBuf) {
            self.empty.push(buffer);
        }

        fn receive(&mut self) -> Option<DriverBuf> {
            if self.empty.is_empty() {
                return None;
            }
            let frame = self.incoming.pop_front()?;
            let mut buffer = self.empty.pop()?;
            buffer.set_len(frame.len());
            buffer.copy_from_slice(&frame);
            Some(buffer)
        }

        fn can_transmit(&mut self) -> bool {
            self.room > 0
        }

        fn transmit(&mut self, buffer: DriverBuf) -> Result<(), DriverBuf> {
            self.room -= 1;
            self.sent.push(buffer.to_vec());
            Ok(())
        }
    }

    #[derive(Default)]
    struct CountWakes(AtomicUsize);

    impl Wake for CountWakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn pool() -> &'static StaticPool<1514, 8> {
        Box::leak(Box::new(StaticPool::new()))
    }

    fn poll_once(a: &mut FakeDriver, b: &mut FakeDriver, pool: &'static StaticPool<1514, 8>) {
        let mut cx = Context::from_waker(Waker::noop());
        assert!(poll::<()>(a, b, pool, &mut cx).is_pending());
    }

    #[test]
    fn frames_pass_in_both_directions_in_order() {
        let mut a = FakeDriver::new(&[b"one", b"two", b"three"]);
        let mut b = FakeDriver::new(&[b"four", b"five"]);

        poll_once(&mut a, &mut b, pool());

        assert_eq!(
            b.sent,
            [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
        assert_eq!(a.sent, [b"four".to_vec(), b"five".to_vec()]);
    }

    #[test]
    fn frames_wait_until_the_other_driver_has_room() {
        let mut a = FakeDriver::new(&[b"one", b"two"]);
        let mut b = FakeDriver::new(&[]);
        let pool = pool();

        b.room = 1;
        poll_once(&mut a, &mut b, pool);
        assert_eq!(b.sent, [b"one".to_vec()]);

        b.room = 1;
        poll_once(&mut a, &mut b, pool);
        assert_eq!(b.sent, [b"one".to_vec(), b"two".to_vec()]);
    }

    #[test]
    fn frames_for_a_link_that_is_down_are_dropped() {
        let mut a = FakeDriver::new(&[b"one", b"two"]);
        let mut b = FakeDriver::new(&[]);
        b.link = LinkState::Down;
        b.room = 0;

        poll_once(&mut a, &mut b, pool());

        assert!(a.incoming.is_empty());
        assert!(b.sent.is_empty());
    }

    #[test]
    fn more_frames_than_the_pool_holds_pass() {
        let frames = [b"frame".as_slice(); 100];
        let mut a = FakeDriver::new(&frames);
        let mut b = FakeDriver::new(&[]);

        poll_once(&mut a, &mut b, pool());

        assert_eq!(b.sent.len(), frames.len());
    }

    #[test]
    fn both_drivers_can_wake_the_bridge() {
        let mut a = FakeDriver::new(&[]);
        let mut b = FakeDriver::new(&[]);
        let wakes = Arc::new(CountWakes::default());
        let waker = Waker::from(wakes.clone());

        assert!(poll::<()>(&mut a, &mut b, pool(), &mut Context::from_waker(&waker)).is_pending());
        a.waker.unwrap().wake();
        b.waker.unwrap().wake();

        assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
    }
}
