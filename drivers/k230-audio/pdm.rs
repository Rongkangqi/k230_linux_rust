// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const MAX_CHANNELS: u32 = 8;

#[repr(C)]
pub struct Framer {
    samples: [u32; MAX_CHANNELS as usize],
    next: u32,
    hunting: u32,
    desyncs: usize,
}

impl Framer {
    fn ingest(&mut self, word: u32, channels: u32, tag_shift: u32) -> bool {
        let channel = (word >> (tag_shift & 31)) & 0xf;
        if channel >= channels || channel != self.next {
            if self.hunting == 0 {
                self.desyncs += 1;
            }
            if channel >= channels || channel != 0 {
                self.hunting = 1;
                self.next = 0;
                return false;
            }
        }
        // Channel tags are bounded by the configured channel count (1..=8).
        let Some(sample) = self.samples.get_mut(channel as usize) else {
            return false;
        };
        *sample = word;
        self.hunting = 0;
        self.next = channel + 1;
        if self.next == channels {
            self.next = 0;
            return true;
        }
        false
    }
}

fn pcm(word: u32, tag_shift: u32, requested: u32) -> u32 {
    let payload = if tag_shift == 24 { word } else { word >> 4 } & 0x00ff_ffff;
    match requested {
        32 => payload << 8,
        24 => payload,
        _ => payload >> 8,
    }
}

#[no_mangle]
pub extern "C" fn k230_pdm_rust_clock(rate: u32, oversample: u32) -> u32 {
    let decimation = match oversample {
        0 => 32,
        1 => 64,
        2 => 128,
        _ => return 0,
    };
    rate.checked_mul(decimation).unwrap_or(0)
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_pdm_rust_word(
    state: *mut Framer,
    value: u32,
    channels: u32,
    tag_shift: u32,
    dst: *mut c_void,
    width: u32,
) -> bool {
    let framer = &mut *state;
    if !framer.ingest(value, channels, tag_shift) {
        return false;
    }
    let words = framer.samples.iter().take(channels as usize);
    if width == 16 {
        let dst = dst.cast::<u16>();
        for (index, raw) in words.enumerate() {
            dst.add(index)
                .write((pcm(*raw, tag_shift, width) as u16).to_le());
        }
    } else {
        let dst = dst.cast::<u32>();
        for (index, raw) in words.enumerate() {
            dst.add(index).write(pcm(*raw, tag_shift, width).to_le());
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_resynchronize_on_channel_zero() {
        let mut framer = Framer {
            samples: [0; 8],
            next: 0,
            hunting: 1,
            desyncs: 0,
        };
        assert!(!framer.ingest(0x01000044, 2, 24));
        assert!(!framer.ingest(0x00000055, 2, 24));
        assert!(!framer.ingest(0x04000000, 2, 24));
        assert_eq!(framer.desyncs, 1);
        assert!(!framer.ingest(0x00000066, 2, 24));
        assert!(framer.ingest(0x01000077, 2, 24));
        assert_eq!(&framer.samples[..2], &[0x66, 0x01000077]);
    }

    #[test]
    fn pcm_width_and_decimation_do_not_include_channel_tag() {
        assert_eq!(pcm(0x03ff_8000, 24, 16), 0xff80);
        assert_eq!(pcm(0x03ff_8000, 24, 24), 0x00ff_8000);
        assert_eq!(pcm(0x3ff8_0000, 28, 32), 0xff80_0000);
        assert_eq!(k230_pdm_rust_clock(48000, 1), 3072000);
        assert_eq!(k230_pdm_rust_clock(48000, 3), 0);
    }
}
