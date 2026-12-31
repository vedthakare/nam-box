//! What to say to the chips on the I2C bus.

/// PCM1863 converter, TCA9555 knob reader and TLC59116 light driver.
pub const ADC: u8 = 0x4a;
pub const KNOBS: u8 = 0x20;
pub const LIGHTS: u8 = 0x60;

/// Return the ADC to its power-on state. Allow it a moment afterwards.
pub const ADC_RESET: [u8; 2] = [0x00, 0xfe];

/// The ADC finds its clocks by itself, from BCK, so only its inputs and format need setting.
pub const ADC_SETUP: [[u8; 2]; 4] = [
    [0x00, 0x00], // register page 0
    [0x06, 0x50], // left: VIN1P and VIN1M as a pair, not inverted (GUITAR)
    [0x07, 0x50], // right: VIN2P and VIN2M as a pair, not inverted (RETURN)
    [0x0b, 0x44], // I2S, 24 bits
];

/// Seven registers from here say how the ADC is: power state, sample rate, clock ratio, clock
/// errors, and supplies three further on.
pub const ADC_STATUS: u8 = 0x72;

/// Whether the ADC is running with good clocks, from the first four status registers.
pub fn adc_running(status: [u8; 4]) -> bool {
    status[0] & 0x0f == 0x0f && status[3] == 0
}

/// Start the light driver's oscillator, then let each light follow its own brightness register.
pub const LIGHTS_SETUP: [&[u8]; 2] = [&[0x00, 0x00], &[0x94, 0xaa, 0xaa, 0xaa, 0x02]];

/// Out of 255.
const BRIGHTNESS: u8 = 80;

/// Light the lights whose bits are set.
pub fn bar_bytes(lit: u16) -> [u8; 14] {
    let mut bytes = [0; 14];
    bytes[0] = 0xa2; // from the first brightness register, stepping through those only
    for (n, byte) in bytes[1..].iter_mut().enumerate() {
        *byte = if lit >> n & 1 != 0 { BRIGHTNESS } else { 0 };
    }
    bytes
}
