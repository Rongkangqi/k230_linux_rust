// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const CONTROL: u32 = 0x00;
const CIC: u32 = 0x04;
const CHANNELS: u32 = 0xbc;
const AGC: u32 = 0x21c;
const CLOCK_SPIKE: u32 = 0x240;
const CHANNEL_SPIKE: u32 = 0x244;
const BYPASS: u32 = 0x248;

trait Registers {
    fn read(&mut self, register: u32) -> u32;
    fn write(&mut self, register: u32, value: u32);
}

fn update(regs: &mut impl Registers, register: u32, mask: u32, bits: u32) {
    let previous = regs.read(register);
    regs.write(register, (previous & !mask) | (bits & mask));
}

fn configure(
    regs: &mut impl Registers,
    oversample: u32,
    count: u32,
    edge: u32,
    align: u32,
    threshold: u32,
) {
    update(regs, AGC, 1, 1);
    update(regs, CHANNELS, 0x3f, (count & 0xf) | ((edge & 3) << 4));
    update(regs, CLOCK_SPIKE, 0xf, 0);
    update(regs, CHANNEL_SPIKE, 0xf, 0);

    let hbf = oversample != 0;
    update(regs, CIC, 1, u32::from(oversample == 2));
    update(regs, BYPASS, 1, u32::from(!hbf));

    let enable = if count == 0 { 1 << 4 } else { 3 };
    let next = ((threshold & 31) << 8) | ((align & 1) << 3) | (u32::from(hbf) << 2) | enable;
    // Bits 5-7 are shared with I2S route selection.
    update(regs, CONTROL, 0x1f1f, next);
}

#[cfg(not(test))]
extern "C" {
    fn k230_pdm_hw_read32(base: *mut c_void, offset: u32) -> u32;
    fn k230_pdm_hw_write32(base: *mut c_void, offset: u32, value: u32);
}

#[cfg(not(test))]
struct Mmio(*mut c_void);

#[cfg(not(test))]
impl Registers for Mmio {
    fn read(&mut self, register: u32) -> u32 {
        unsafe { k230_pdm_hw_read32(self.0, register) }
    }

    fn write(&mut self, register: u32, value: u32) {
        unsafe { k230_pdm_hw_write32(self.0, register, value) }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_pdm_rust_configure(
    base: *mut c_void,
    oversample: u32,
    count: u32,
    edge: u32,
    align: u32,
    threshold: u32,
) {
    configure(&mut Mmio(base), oversample, count, edge, align, threshold);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory([u32; 150]);
    impl Registers for Memory {
        fn read(&mut self, register: u32) -> u32 {
            self.0[(register / 4) as usize]
        }
        fn write(&mut self, register: u32, value: u32) {
            self.0[(register / 4) as usize] = value;
        }
    }

    #[test]
    fn stop_clears_fifo_without_changing_i2s_route() {
        let mut regs = Memory([0; 150]);
        regs.0[0] = 0xa0;
        configure(&mut regs, 1, 2, 0, 1, 7);
        assert_eq!(regs.0[0], 0x7af);
        assert_eq!(regs.read(CHANNELS), 2);
        configure(&mut regs, 0, 0, 0, 1, 7);
        assert_eq!(regs.0[0], 0x7b8);
        assert_eq!(regs.read(BYPASS), 1);
    }
}
