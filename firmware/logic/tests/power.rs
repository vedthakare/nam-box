use logic::power::{Pins, Power};
use logic::ticks;

fn run(power: &mut Power, ms: u32, on: bool, playing: bool) -> Vec<Pins> {
    (0..ticks(ms)).map(|_| power.tick(on, playing)).collect()
}

const fn pins(analog: bool, clocks: bool, dacs: bool, headphones: bool) -> Pins {
    Pins {
        analog,
        clocks,
        dacs,
        headphones,
    }
}

fn order(seen: &[Pins]) -> Vec<Pins> {
    let mut order = seen.to_vec();
    order.dedup();
    order
}

const OFF: Pins = pins(false, false, false, false);
const RAILS: Pins = pins(true, false, false, false);
const READY: Pins = pins(true, true, false, false);
const DACS: Pins = pins(true, true, true, false);
const ALL: Pins = pins(true, true, true, true);

#[test]
fn turns_on_and_off_in_order() {
    let mut power = Power::new();
    assert_eq!(order(&run(&mut power, 500, false, true)), [OFF]);
    let up = run(&mut power, 1000, true, true);
    assert_eq!(order(&up), [RAILS, READY, DACS, ALL]);
    assert!(up.iter().filter(|p| **p == RAILS).count() >= ticks(50) as usize);
    assert_eq!(
        order(&run(&mut power, 1000, false, false)),
        [DACS, READY, RAILS, OFF]
    );
}

#[test]
fn outputs_are_quiet_unless_something_plays() {
    let mut power = Power::new();
    assert_eq!(order(&run(&mut power, 1000, true, false)), [RAILS, READY]);
    assert_eq!(order(&run(&mut power, 100, true, true)), [READY, DACS, ALL]);
    assert_eq!(order(&run(&mut power, 100, true, false)), [DACS, READY]);
}

#[test]
fn clocks_never_stop_under_live_outputs() {
    let mut power = Power::new();
    let mut seed = 1u32;
    for _ in 0..200_000 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let ms = seed >> 28;
        for p in run(&mut power, ms, seed & 0x700000 != 0, seed & 0x3000000 != 0) {
            assert!(!p.headphones || p.dacs);
            assert!(!p.dacs || p.clocks);
            assert!(!p.clocks || p.analog);
        }
    }
}
