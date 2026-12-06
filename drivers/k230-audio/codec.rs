// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

// The Inno register numbers are word indices in a 32-bit MMIO aperture.
const RESET: u32 = 0x00;
const TX_FORMAT: u32 = 0x02;
const TX_CONTROL: u32 = 0x03;
const RX_FORMAT: u32 = 0x04;
const BIAS: u32 = 0x20;
const VREF: u32 = 0x21;
const ADC_PATH: (u32, u32) = (0x23, 0x26);
const ADC_MIC: (u32, u32) = (0x24, 0x27);
const ADC_ZERO_CROSS: (u32, u32) = (0x25, 0x28);
const DAC_PATH: (u32, u32) = (0x29, 0x2c);
const DAC_OUTPUT: (u32, u32) = (0x2a, 0x2d);
const DIGITAL_RESET: u32 = 1 << 1;
const MIC_BIAS: u32 = 1 << 3;

trait Codec {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
    fn delay_ms(&mut self, delay: u32);
}

fn update(io: &mut impl Codec, index: u32, mask: u32, bits: u32, delay: u32) {
    let offset = index * 4;
    let current = io.read(offset);
    io.write(offset, (current & !mask) | (bits & mask));
    io.delay_ms(delay);
}

fn set_pair(io: &mut impl Codec, pair: (u32, u32), mask: u32, bits: u32, delay: u32) {
    update(io, pair.0, mask, bits, delay);
    update(io, pair.1, mask, bits, delay);
}

fn power_up(io: &mut impl Codec) {
    update(io, RESET, 3, 0, 1);
    update(io, RESET, 1, 1, 1);
    set_pair(io, DAC_PATH, 0x30, 0x10, 1);
    update(io, VREF, 0xff, 1, 1);
    update(io, BIAS, 1 << 6, 1 << 6, 1);
    for width in 1..=8 {
        update(io, VREF, 0xff, (1 << width) - 1, 20);
    }
    update(io, VREF, 0xff, 2, 1);
}

fn interface(io: &mut impl Codec, register: u32, mode: u32, bits: u32) {
    let width = match bits {
        16 => Some(0),
        24 => Some(2),
        32 => Some(3),
        _ => None,
    };
    let framing = match mode {
        1 => Some(2), // I2S
        2 => Some(0), // Right justified
        4 => Some(1), // Left justified
        _ => None,
    };
    if let Some(width) = width {
        update(io, register, 0x60, width << 5, 1);
    }
    if let Some(framing) = framing {
        update(io, register, 0x18, framing << 3, 1);
    }
}

fn prepare_adc(io: &mut impl Codec, mode: u32, bits: u32) {
    set_pair(io, ADC_MIC, 0x80, 0x80, 10);
    update(io, BIAS, 0x20 | MIC_BIAS, 0x20 | MIC_BIAS, 10);
    // Reference buffer, microphone amplifier, ALC, clock, then ADC.
    for bit in [7, 6, 5, 4, 3] {
        set_pair(io, ADC_PATH, 1 << bit, 1 << bit, 1);
    }
    interface(io, RX_FORMAT, mode, bits);
    for bit in [2, 1, 0] {
        set_pair(io, ADC_PATH, 1 << bit, 1 << bit, 1);
    }
}

fn prepare_dac(io: &mut impl Codec, mode: u32, bits: u32) {
    update(io, BIAS, 0x10, 0x10, 10);
    set_pair(io, DAC_PATH, 0x40, 0x40, 1);
    set_pair(io, DAC_PATH, 0x30, 0x20, 1);
    set_pair(io, DAC_OUTPUT, 0x20, 0x20, 1);
    set_pair(io, DAC_OUTPUT, 0x10, 0x10, 1);
    // DAC reference, clock and then converter.
    for bit in [3, 2, 1] {
        set_pair(io, DAC_PATH, 1 << bit, 1 << bit, 1);
    }
    interface(io, TX_FORMAT, mode, bits);
    update(io, TX_CONTROL, 0x0c, 0x0c, 1);
    set_pair(io, DAC_PATH, 1, 1, 1);
    set_pair(io, DAC_PATH, 0x80, 0x80, 1);
}

fn finish(io: &mut impl Codec, capture: bool) {
    if capture {
        set_pair(io, ADC_ZERO_CROSS, 2, 2, 1);
    }
    update(io, RESET, DIGITAL_RESET, DIGITAL_RESET, 1);
    if capture {
        update(io, BIAS, MIC_BIAS, 0, 100);
        update(io, BIAS, MIC_BIAS, MIC_BIAS, 0);
    }
}

#[no_mangle]
pub extern "C" fn k230_codec_rust_mclk(sample_rate: u32) -> u32 {
    sample_rate.checked_mul(256).unwrap_or(0)
}

#[cfg(not(test))]
extern "C" {
    fn k230_codec_read32(base: *mut c_void, offset: u32) -> u32;
    fn k230_codec_write32(base: *mut c_void, offset: u32, value: u32);
    fn k230_codec_delay_ms(delay: u32);
}

#[cfg(not(test))]
struct Mmio(*mut c_void);

#[cfg(not(test))]
impl Codec for Mmio {
    fn read(&mut self, offset: u32) -> u32 {
        unsafe { k230_codec_read32(self.0, offset) }
    }
    fn write(&mut self, offset: u32, value: u32) {
        unsafe { k230_codec_write32(self.0, offset, value) }
    }
    fn delay_ms(&mut self, delay: u32) {
        if delay != 0 {
            unsafe { k230_codec_delay_ms(delay) }
        }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_codec_rust_power_up(base: *mut c_void) {
    power_up(&mut Mmio(base));
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_codec_rust_prepare(base: *mut c_void, capture: bool, mode: u32, bits: u32) {
    let mut io = Mmio(base);
    if capture {
        prepare_adc(&mut io, mode, bits);
    } else {
        prepare_dac(&mut io, mode, bits);
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_codec_rust_finish(base: *mut c_void, capture: bool) {
    finish(&mut Mmio(base), capture);
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    struct Bus {
        regs: [u32; 64],
        trace: Vec<(u32, u32)>,
    }
    impl Codec for Bus {
        fn read(&mut self, offset: u32) -> u32 {
            self.regs[(offset / 4) as usize]
        }
        fn write(&mut self, offset: u32, value: u32) {
            self.regs[(offset / 4) as usize] = value;
            self.trace.push((offset, value));
        }
        fn delay_ms(&mut self, delay: u32) {
            self.trace.push((u32::MAX, delay));
        }
    }

    #[test]
    fn preserves_vref_ramp_and_pop_suppression() {
        let mut bus = Bus {
            regs: [0; 64],
            trace: Vec::new(),
        };
        power_up(&mut bus);
        let vref: Vec<_> = bus
            .trace
            .iter()
            .filter(|(offset, _)| *offset == 0x84)
            .map(|(_, value)| *value)
            .collect();
        assert_eq!(vref, [1, 1, 3, 7, 15, 31, 63, 127, 255, 2]);
        assert_eq!(bus.regs[0x29], 0x10);
        assert_eq!(
            bus.trace
                .iter()
                .filter(|item| **item == (u32::MAX, 20))
                .count(),
            8
        );
    }

    #[test]
    fn capture_and_playback_update_their_formats_independently() {
        let mut bus = Bus {
            regs: [0; 64],
            trace: Vec::new(),
        };
        bus.regs[0x04] = 0x80000080;
        prepare_adc(&mut bus, 1, 24);
        finish(&mut bus, true);
        prepare_dac(&mut bus, 1, 16);
        finish(&mut bus, false);
        assert_eq!(bus.regs[0x04], 0x800000d0);
        assert_eq!(bus.regs[0x02], 0x10);
        assert_eq!(bus.regs[0x23], 0xff);
        assert_eq!(bus.regs[0x20], 0x38);
        assert_eq!(bus.regs[0x29], 0xef);
        assert_eq!(k230_codec_rust_mclk(44_100), 11_289_600);
        assert_eq!(k230_codec_rust_mclk(48_000), 12_288_000);
    }
}
