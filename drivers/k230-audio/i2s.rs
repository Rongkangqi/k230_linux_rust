// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const IER: u32 = 0x00;
const IRER: u32 = 0x04;
const ITER: u32 = 0x08;
const CER: u32 = 0x0c;
const GROUP_STRIDE: u32 = 0x40;
const DMACR: u32 = 0x200;

#[repr(C)]
#[derive(Debug, Eq, PartialEq)]
pub struct Format {
    slot_bits: u32,
    resolution: u32,
    dma_bytes: u32,
    clock_control: u32,
}

fn pcm_format(sample_bits: u32) -> Option<Format> {
    let (resolution, dma_bytes) = match sample_bits {
        16 => (2, 2),
        24 => (4, 4),
        32 => (5, 4),
        _ => return None,
    };
    Some(Format {
        slot_bits: 32,
        resolution,
        dma_bytes,
        // 32-bit SCLK slots, I2S framing and the two DMA-capable blocks.
        clock_control: 0x330,
    })
}

trait Registers {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
}

#[derive(Clone, Copy)]
struct Stream {
    global_enable: u32,
    group_enable: u32,
    resolution: u32,
    fifo_threshold: u32,
    clear_overrun: u32,
    irq_mask: u32,
    dma_bit: u32,
    reset_dma: u32,
}

impl Stream {
    const TX: Self = Self {
        global_enable: ITER,
        group_enable: 0x2c,
        resolution: 0x34,
        fifo_threshold: 0x4c,
        clear_overrun: 0x44,
        irq_mask: 0x30,
        dma_bit: 1 << 17,
        reset_dma: 0x1cc,
    };
    const RX: Self = Self {
        global_enable: IRER,
        group_enable: 0x28,
        resolution: 0x30,
        fifo_threshold: 0x48,
        clear_overrun: 0x40,
        irq_mask: 0x03,
        dma_bit: 1 << 16,
        reset_dma: 0x1c4,
    };
    #[cfg(not(test))]
    fn from_capture(capture: bool) -> Self {
        if capture {
            Self::RX
        } else {
            Self::TX
        }
    }
}

fn configure(
    io: &mut impl Registers,
    stream: Stream,
    channels: u32,
    resolution: u32,
    fifo: u32,
    slots: u32,
) {
    for offset in (0..4).map(|group| group * GROUP_STRIDE) {
        io.write(stream.group_enable + offset, 0);
    }
    for offset in (0..(channels / 2).min(4)).map(|group| group * GROUP_STRIDE) {
        io.write(stream.resolution + offset, resolution);
        io.write(stream.fifo_threshold + offset, fifo.saturating_sub(1));
        io.write(stream.group_enable + offset, 1 | (slots << 8));
    }
}

fn clear_overruns(io: &mut impl Registers, stream: Stream) {
    for group in 0..4 {
        io.read(stream.clear_overrun + group * GROUP_STRIDE);
    }
}

fn start(
    io: &mut impl Registers,
    stream: Stream,
    irq_mode: bool,
    channels: u32,
    tdm_slots: u32,
    frame_offset: u32,
) {
    let mut ier = 1;
    if tdm_slots != 0 {
        ier |= (tdm_slots - 1) << 8 | 2 | frame_offset << 5;
    }
    io.write(IER, ier);
    io.write(stream.global_enable, 1);

    if irq_mode {
        for group in 0..channels / 2 {
            let addr = 0x3c + group * GROUP_STRIDE;
            let old = io.read(addr);
            io.write(addr, old & !stream.irq_mask);
        }
    } else {
        let old = io.read(DMACR);
        io.write(DMACR, old | stream.dma_bit);
    }
    io.write(CER, 1);
}

fn stop(io: &mut impl Registers, stream: Stream, irq_mode: bool, last_stream: bool) {
    clear_overruns(io, stream);
    io.write(stream.global_enable, 0);
    if irq_mode {
        for group in 0..4 {
            let addr = 0x3c + group * GROUP_STRIDE;
            let old = io.read(addr);
            io.write(addr, old | stream.irq_mask);
        }
    } else {
        let old = io.read(DMACR);
        io.write(stream.reset_dma, 1);
        io.write(DMACR, old & !stream.dma_bit);
    }
    if last_stream {
        io.write(CER, 0);
        io.write(IER, 0);
    }
}

#[cfg(not(test))]
extern "C" {
    fn k230_i2s_read32(base: *mut c_void, offset: u32) -> u32;
    fn k230_i2s_write32(base: *mut c_void, offset: u32, value: u32);
}

#[cfg(not(test))]
struct Mmio(*mut c_void);

#[cfg(not(test))]
impl Registers for Mmio {
    fn read(&mut self, offset: u32) -> u32 {
        unsafe { k230_i2s_read32(self.0, offset) }
    }

    fn write(&mut self, offset: u32, value: u32) {
        unsafe { k230_i2s_write32(self.0, offset, value) }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_i2s_rust_format(bits: u32, out: *mut Format) -> i32 {
    let Some(format) = pcm_format(bits) else {
        return -22;
    };
    out.write(format);
    0
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_i2s_rust_configure(
    base: *mut c_void,
    capture: bool,
    channels: u32,
    resolution: u32,
    fifo: u32,
    slots: u32,
) {
    configure(
        &mut Mmio(base),
        Stream::from_capture(capture),
        channels,
        resolution,
        fifo,
        slots,
    );
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_i2s_rust_clear_overruns(base: *mut c_void, capture: bool) {
    clear_overruns(&mut Mmio(base), Stream::from_capture(capture));
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_i2s_rust_trigger(
    base: *mut c_void,
    capture: bool,
    enable: bool,
    last: bool,
    irq_mode: bool,
    channels: u32,
    tdm_slots: u32,
    frame_offset: u32,
) {
    let stream = Stream::from_capture(capture);
    let mut io = Mmio(base);
    if enable {
        start(&mut io, stream, irq_mode, channels, tdm_slots, frame_offset);
    } else {
        stop(&mut io, stream, irq_mode, last);
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    struct Bus {
        dma: u32,
        writes: Vec<(u32, u32)>,
    }
    impl Registers for Bus {
        fn read(&mut self, offset: u32) -> u32 {
            if offset == DMACR {
                self.dma
            } else {
                0
            }
        }
        fn write(&mut self, offset: u32, value: u32) {
            if offset == DMACR {
                self.dma = value;
            }
            self.writes.push((offset, value));
        }
    }

    #[test]
    fn configuration_preserves_format_and_fifo_layout() {
        let mut bus = Bus {
            dma: 0,
            writes: vec![],
        };
        let format = pcm_format(24).unwrap();
        assert_eq!((format.slot_bits, format.dma_bytes), (32, 4));
        assert_eq!(format.clock_control, 0x330);
        configure(&mut bus, Stream::RX, 4, format.resolution, 8, 0);
        assert_eq!(
            bus.writes,
            vec![
                (0x28, 0),
                (0x68, 0),
                (0xa8, 0),
                (0xe8, 0),
                (0x30, 4),
                (0x48, 7),
                (0x28, 1),
                (0x70, 4),
                (0x88, 7),
                (0x68, 1)
            ]
        );
        assert!(pcm_format(20).is_none());
    }

    #[test]
    fn stopping_capture_preserves_playback_until_its_stop() {
        let mut bus = Bus {
            dma: 0,
            writes: vec![],
        };
        start(&mut bus, Stream::TX, false, 2, 0, 0);
        start(&mut bus, Stream::RX, false, 2, 0, 0);
        assert_eq!(bus.dma, 0x30000);
        bus.writes.clear();
        stop(&mut bus, Stream::RX, false, false);
        assert_eq!(bus.writes, vec![(IRER, 0), (0x1c4, 1), (DMACR, 0x20000)]);
        stop(&mut bus, Stream::TX, false, true);
        assert_eq!(bus.dma, 0);
        assert_eq!(&bus.writes[bus.writes.len() - 2..], &[(CER, 0), (IER, 0)]);
    }
}
