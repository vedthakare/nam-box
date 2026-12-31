//! MIDI over USB, both ways.

use core::sync::atomic::Ordering::Relaxed;

use embassy_time::{with_timeout, Duration, Timer};
use embassy_usb::driver::{Driver, Endpoint, EndpointIn, EndpointOut};
use logic::midi::Change;

use crate::contacts::SCENES;
use crate::sound::PAD;
use crate::{now_ms, tell, UsbDriver, STREAMS};

#[embassy_executor::task]
pub async fn send(mut endpoint: <UsbDriver as Driver<'static>>::EndpointIn) -> ! {
    loop {
        endpoint.wait_enabled().await;
        let mut packet = [0; 64];
        let mut length = 0;
        if STREAMS.take_greeting() {
            tell(|outbox| outbox.connected());
        }
        tell(|outbox| length = outbox.fill(now_ms(), &mut packet));
        if length == 0 {
            Timer::after_millis(2).await;
            continue;
        }
        // If nobody is listening, do not keep old clicks for whoever listens next. Everything
        // else is said again, so nothing is lost.
        if with_timeout(Duration::from_millis(250), endpoint.write(&packet[..length]))
            .await
            .is_err()
        {
            tell(|outbox| outbox.connected());
        }
    }
}

#[embassy_executor::task]
pub async fn receive(mut endpoint: <UsbDriver as Driver<'static>>::EndpointOut) -> ! {
    loop {
        endpoint.wait_enabled().await;
        let mut packet = [0; 64];
        let Ok(length) = endpoint.read(&mut packet).await else {
            Timer::after_millis(2).await;
            continue;
        };
        for change in logic::midi::read(&packet[..length]) {
            match change {
                Change::Pad(on) => {
                    PAD.store(on, Relaxed);
                    tell(|outbox| outbox.pad(on));
                }
                Change::Scene(scene) => SCENES.lock(|scenes| scenes.borrow_mut().heard(scene)),
            }
        }
    }
}
