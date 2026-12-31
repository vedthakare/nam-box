//! Runs the PIO program one instruction at a time and listens to its pins the way a converter does.

use logic::i2s::{pack, program, unpack, CYCLES_PER_BIT};
use pio::{Instruction, InstructionOperands as Op, SideSet};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pins {
    bck: bool,
    lrck: bool,
    data: [bool; 3],
}

/// Runs the program for `cycles`, taking words to play from `tx` and the ADC's line from `adc`,
/// which is told the pins on every cycle.
fn run(cycles: usize, tx: &[u32], mut adc: impl FnMut(Pins) -> bool) -> (Vec<Pins>, Vec<u32>) {
    let program = program();
    let side_set = SideSet::new(false, 2, false);
    let mut pins = Pins {
        bck: false,
        lrck: false,
        data: [false; 3],
    };
    let (mut pc, mut x, mut wait) = (0usize, 0u32, 0u8);
    let (mut osr, mut used) = (0u32, 24u8);
    let (mut isr, mut got) = (0u32, 0u8);
    let mut tx = tx.iter();
    let (mut seen, mut rx) = (Vec::new(), Vec::new());
    for _ in 0..cycles {
        if wait > 0 {
            wait -= 1;
        } else {
            let at = pc;
            let op = Instruction::decode(program.code[at], side_set).unwrap();
            let side = op.side_set.expect("every instruction sets the clocks");
            pins.bck = side & 1 != 0;
            pins.lrck = side & 2 != 0;
            wait = op.delay;
            pc = if at == program.wrap.source as usize {
                program.wrap.target as usize
            } else {
                at + 1
            };
            match op.operands {
                Op::OUT { bit_count: 3, .. } => {
                    if used >= 24 {
                        osr = *tx.next().expect("the program wants more words than were given");
                        used = 0;
                    }
                    for (n, pin) in pins.data.iter_mut().enumerate() {
                        *pin = osr >> (29 + n) & 1 != 0;
                    }
                    osr <<= 3;
                    used += 3;
                }
                Op::IN { bit_count: 1, .. } => {
                    isr = isr << 1 | u32::from(adc(pins));
                    got += 1;
                    if got == 32 {
                        rx.push(isr);
                        got = 0;
                    }
                }
                Op::SET { data, .. } => x = data.into(),
                Op::JMP { address, .. } => {
                    if x != 0 {
                        pc = address.into();
                    }
                    x = x.wrapping_sub(1);
                }
                other => panic!("not expected: {other:?}"),
            }
        }
        adc(pins);
        seen.push(pins);
    }
    (seen, rx)
}

/// What a converter hears: one 32-bit word for each half of LRCK, on one data pin. The most
/// significant bit is on the second rising edge after LRCK changes.
fn listen(seen: &[Pins], pin: usize) -> Vec<(bool, u32)> {
    let mut words = Vec::new();
    let rising: Vec<_> = seen
        .windows(2)
        .filter(|w| !w[0].bck && w[1].bck)
        .map(|w| w[1])
        .collect();
    let mut start = None;
    for i in 1..rising.len() {
        if rising[i].lrck != rising[i - 1].lrck {
            if let Some(start) = start {
                let bits: &[Pins] = &rising[start..=i];
                assert_eq!(bits.len(), 32, "a half frame must be 32 bits");
                words.push((
                    !rising[i].lrck,
                    bits.iter().fold(0, |w, p| w << 1 | u32::from(p.data[pin])),
                ));
            }
            start = Some(i + 1);
        }
    }
    words
}

const FRAMES: [[i32; 6]; 4] = [
    [0x123456, -0x123456, 0x7fffff, -0x800000, 1, -1],
    [-2, 2, 0x555555, -0x555556, 0x0f0f0f, 0],
    [0x400000, 0, -0x400000, 3, 0x111111, 0x222222],
    [7, 8, 9, 10, 11, 12],
];

fn words(frames: &[[i32; 6]]) -> Vec<u32> {
    frames.iter().flat_map(|f| pack(&f.map(|x| x << 8))).collect()
}

#[test]
fn each_dac_hears_its_own_two_channels() {
    let cycles = 4 * 64 * CYCLES_PER_BIT as usize;
    let (seen, _) = run(cycles, &words(&FRAMES), |_| false);
    // Line is channels 1 and 2 on the first pin, send 5 and 6 on the second, headphones 3 and 4.
    for (pin, left) in [(0, 0), (1, 4), (2, 2)] {
        let heard = listen(&seen, pin);
        // The very first half has no LRCK edge before it, so listening starts at a right channel.
        let sent: Vec<_> = FRAMES
            .iter()
            .flat_map(|f| [(false, (f[left] << 8) as u32), (true, (f[left + 1] << 8) as u32)])
            .skip(1)
            .take(heard.len())
            .collect();
        assert!(heard.len() >= 6);
        assert_eq!(heard, sent, "data pin {pin}");
    }
}

#[test]
fn clocks_are_steady() {
    let (seen, _) = run(2 * 64 * CYCLES_PER_BIT as usize, &words(&FRAMES), |_| false);
    let edges: Vec<_> = (1..seen.len())
        .filter(|&i| !seen[i - 1].bck && seen[i].bck)
        .collect();
    assert!(edges.windows(2).all(|w| w[1] - w[0] == CYCLES_PER_BIT as usize));
    for i in 1..seen.len() {
        let falling = seen[i - 1].bck && !seen[i].bck;
        if seen[i].lrck != seen[i - 1].lrck || seen[i].data != seen[i - 1].data {
            assert!(falling, "LRCK and data may only change as BCK falls, cycle {i}");
        }
    }
}

#[test]
fn the_adc_is_heard() {
    // An ADC that puts out its next bit as BCK falls, starting one bit after LRCK changes.
    let sent = [
        0xabcdef00u32,
        0x12345600,
        0x80000100,
        0x7fffff00,
        0xdeadbe00,
        0x00000100,
    ];
    let (mut was, mut bit, mut word, mut out, mut armed) = (None::<Pins>, 0, 0, false, false);
    let (_, rx) = run(4 * 64 * CYCLES_PER_BIT as usize, &words(&FRAMES), |p| {
        if let Some(w) = was {
            if w.bck && !p.bck {
                if armed {
                    (armed, bit) = (false, 0);
                    word += 1;
                }
                if word > 0 && bit < 32 {
                    out = sent.get(word - 1).is_some_and(|w| w << bit & 1 << 31 != 0);
                    bit += 1;
                }
                armed = p.lrck != w.lrck;
            }
        }
        was = Some(p);
        out
    });
    // The first word came before the first LRCK edge.
    assert_eq!(rx[1..6], sent[..5]);
}

#[test]
fn usb_bytes_and_adc_words_convert() {
    assert_eq!(unpack(&[0x56, 0x34, 0x12]), 0x12345600);
    assert_eq!(unpack(&[0xff, 0xff, 0xff]), -256);
}
