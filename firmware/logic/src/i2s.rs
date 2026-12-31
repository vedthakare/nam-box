//! The digital sound link to the converters. One PIO state machine makes both clocks, plays to
//! all three DACs and listens to the ADC, so they can never drift apart.

/// State machine cycles for each bit clock.
pub const CYCLES_PER_BIT: u32 = 5;

/// 32-bit words the state machine takes for each frame, and gives back for each frame.
pub const TX_WORDS: usize = 8;
pub const RX_WORDS: usize = 2;

/// What the computer sends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    /// The same sound on LEFT and RIGHT and in the headphones, with SEND silent.
    Stereo,
    /// LEFT, RIGHT, headphones left, headphones right, SEND, unused.
    Six,
}

impl Layout {
    pub const fn channels(self) -> usize {
        match self {
            Layout::Stereo => 2,
            Layout::Six => 6,
        }
    }

    /// Read one frame of 24-bit samples.
    pub fn frame(self, bytes: &[u8]) -> [i32; 6] {
        let at = |n: usize| unpack(&bytes[n * 3..]);
        match self {
            Layout::Stereo => [at(0), at(1), at(0), at(1), 0, 0],
            Layout::Six => [at(0), at(1), at(2), at(3), at(4), at(5)],
        }
    }
}

/// Side-set pins are BCK then LRCK. Out pins are the line, send and headphone DACs. The in pin is
/// the ADC. Samples start one bit after LRCK changes, most significant bit first, and everything
/// changes as BCK falls. The ADC is read as BCK rises, when its bit has been out for two cycles.
///
/// Shift left, pull automatically at 24 bits and push automatically at 32.
pub fn program() -> pio::Program<32> {
    pio::pio_asm!(
        ".side_set 2",
        "    set x, 30        side 0b00",
        ".wrap_target",
        "left:",
        "    out pins, 3      side 0b00 [1]",
        "    in pins, 1       side 0b01 [1]",
        "    jmp x-- left     side 0b01",
        "    out pins, 3      side 0b10 [1]",
        "    in pins, 1       side 0b11 [1]",
        "    set x, 30        side 0b11",
        "right:",
        "    out pins, 3      side 0b10 [1]",
        "    in pins, 1       side 0b11 [1]",
        "    jmp x-- right    side 0b11",
        "    out pins, 3      side 0b00 [1]",
        "    in pins, 1       side 0b01 [1]",
        "    set x, 30        side 0b01",
        ".wrap",
    )
    .program
}

/// Each byte's bits spread out to every third bit, from bit 29 down.
static SPREAD: [u32; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut bit = 0;
        while bit < 8 {
            if byte >> bit & 1 != 0 {
                table[byte] |= 1 << (8 + 3 * bit);
            }
            bit += 1;
        }
        byte += 1;
    }
    table
};

/// Weave six samples, each in the top 24 bits, into the order the three data pins need.
#[inline]
pub fn pack(frame: &[i32; 6]) -> [u32; TX_WORDS] {
    let [left, right, phones_left, phones_right, send, spare] = *frame;
    let mut words = [0; TX_WORDS];
    let (first, second) = words.split_at_mut(4);
    for (words, pins) in [
        (first, [left, send, phones_left]),
        (second, [right, spare, phones_right]),
    ] {
        for (n, word) in words.iter_mut().enumerate() {
            for (pin, sample) in pins.iter().enumerate() {
                *word |= SPREAD[(sample >> (24 - 8 * n)) as usize & 0xff] << pin;
            }
        }
    }
    words
}

/// Read a 24-bit sample into the top of 32 bits.
#[inline]
pub fn unpack(bytes: &[u8]) -> i32 {
    i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]])
}
