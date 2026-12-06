// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const TRIM: u32 = 0x00;
const CONFIG: u32 = 0x04;
const MODE: u32 = 0x08;
const DATA: u32 = 0x14;
const ENABLE: u32 = 1;
const TRIM_START: u32 = 1 << 20;
const START: u32 = 1 << 4;
const BUSY: u32 = 1 << 8;
const DONE: u32 = 1 << 16;
const START_ATTEMPTS: u32 = 4;

trait Adc {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
    fn sleep_us(&mut self, usec: u32);
}

fn init(io: &mut impl Adc) {
    let trim = io.read(TRIM) & !ENABLE;
    io.write(TRIM, trim);
    io.write(TRIM, trim | ENABLE | TRIM_START);
    io.sleep_us(1000);
    io.write(TRIM, (trim | ENABLE) & !TRIM_START);
    io.write(MODE, 0);
}

fn sample(io: &mut impl Adc, channel: u32, polls: u32) -> i32 {
    if channel >= 6 {
        return -22;
    }
    for _ in 0..START_ATTEMPTS {
        io.write(CONFIG, channel);
        io.sleep_us(2);
        io.write(CONFIG, channel | START);
        for _ in 0..polls {
            if io.read(CONFIG) & (BUSY | DONE) == DONE {
                return (io.read(DATA + channel * 4) & 0x0fff) as i32;
            }
            io.sleep_us(1);
        }
        let status = io.read(CONFIG);
        if status & BUSY != 0 {
            break;
        }
        if status & DONE != 0 {
            return (io.read(DATA + channel * 4) & 0x0fff) as i32;
        }
        // A missed start leaves both bits clear. Rearm only while idle.
    }
    -110
}

#[cfg(not(test))]
extern "C" {
    fn k230_adc_read32(base: *mut c_void, offset: u32) -> u32;
    fn k230_adc_write32(base: *mut c_void, offset: u32, value: u32);
    fn k230_adc_sleep_us(delay: u32);
}

#[cfg(not(test))]
struct Mmio(*mut c_void);

#[cfg(not(test))]
impl Adc for Mmio {
    fn read(&mut self, offset: u32) -> u32 {
        unsafe { k230_adc_read32(self.0, offset) }
    }
    fn write(&mut self, offset: u32, value: u32) {
        unsafe { k230_adc_write32(self.0, offset, value) }
    }
    fn sleep_us(&mut self, usec: u32) {
        unsafe { k230_adc_sleep_us(usec) }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_adc_rust_init(base: *mut c_void) {
    init(&mut Mmio(base));
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_adc_rust_sample(base: *mut c_void, channel: u32) -> i32 {
    sample(&mut Mmio(base), channel, 1000)
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[derive(Default)]
    struct Registers {
        reads: u32,
        ready_after: u32,
        ignored_starts: u32,
        starts: u32,
        writes: Vec<(u32, u32)>,
    }
    impl Adc for Registers {
        fn read(&mut self, offset: u32) -> u32 {
            if offset == CONFIG {
                self.reads += 1;
                if self.starts <= self.ignored_starts {
                    0
                } else if self.reads > self.ready_after {
                    DONE
                } else {
                    BUSY
                }
            } else if offset == DATA + 5 * 4 {
                0x1234
            } else {
                1 << 7
            }
        }
        fn write(&mut self, offset: u32, value: u32) {
            self.writes.push((offset, value));
            if offset == CONFIG && value & START != 0 {
                self.starts += 1;
                self.reads = 0;
            }
        }
        fn sleep_us(&mut self, _: u32) {}
    }

    #[test]
    fn initialization_preserves_calibration_and_single_shot() {
        let mut io = Registers::default();
        init(&mut io);
        assert_eq!(
            io.writes,
            [(TRIM, 0x80), (TRIM, 0x100081), (TRIM, 0x81), (MODE, 0)]
        );
    }

    #[test]
    fn timeout_and_channel_bounds() {
        let mut io = Registers {
            ready_after: 3,
            ..Registers::default()
        };
        assert_eq!(sample(&mut io, 6, 3), -22);
        assert!(io.writes.is_empty());
        assert_eq!(sample(&mut io, 5, 2), -110);
        assert_eq!(sample(&mut io, 5, 4), 0x234);
        assert_eq!(
            io.writes,
            [(CONFIG, 5), (CONFIG, 0x15), (CONFIG, 5), (CONFIG, 0x15)]
        );
    }

    #[test]
    fn idle_attempts_rearm_and_have_a_finite_limit() {
        let mut io = Registers {
            ignored_starts: 1,
            ..Registers::default()
        };
        assert_eq!(sample(&mut io, 5, 2), 0x234);
        assert_eq!(io.starts, 2);
        io.ignored_starts = u32::MAX;
        assert_eq!(sample(&mut io, 5, 2), -110);
        assert_eq!(io.starts, 2 + START_ATTEMPTS);
    }
}
