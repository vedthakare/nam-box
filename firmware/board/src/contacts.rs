//! Plugs and footswitches, and the watchdog.

use core::cell::RefCell;
use core::sync::atomic::Ordering::Relaxed;

use embassy_rp::gpio::Input;
use embassy_rp::watchdog::Watchdog;
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use embassy_time::{Duration, Ticker};
use logic::jacks::Jacks;
use logic::midi::Scenes;

use crate::sound::TICKS;
use crate::{now_ms, tell};

pub static SCENES: Mutex<CriticalSectionRawMutex, RefCell<Scenes>> = Mutex::new(RefCell::new(Scenes::new()));

#[embassy_executor::task]
pub async fn run(jacks: [Input<'static>; 6], feet: [Input<'static>; 2], mut watchdog: Watchdog) -> ! {
    let mut plugged = Jacks::new([false; 6], 50);
    let mut pressed = Jacks::new([false; 2], 15);
    let mut last_tick = TICKS.load(Relaxed);
    let mut ticker = Ticker::every(Duration::from_millis(5));
    watchdog.start(Duration::from_millis(500));
    loop {
        ticker.next().await;
        let now = now_ms();
        // A plug opens its contact, which the pull-up then takes high. A footswitch pulls low.
        if let Some(n) = plugged.update(now, jacks.each_ref().map(Input::is_high)) {
            tell(|outbox| outbox.jack(n, plugged.state()[n]));
        }
        if let Some(n) = pressed.update(now, feet.each_ref().map(Input::is_low)) {
            if pressed.state()[n] {
                let scene = SCENES.lock(|scenes| scenes.borrow_mut().press(n));
                tell(|outbox| outbox.program(scene));
            }
        }

        // If either this task or the sound stops, restart, which mutes the outputs.
        let tick = TICKS.load(Relaxed);
        if tick != last_tick {
            last_tick = tick;
            watchdog.feed(Duration::from_millis(500));
        }
    }
}
