// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const CHANNELS: u32 = 8;
const CHANNEL_ENABLE: u32 = 0;
const IRQ_MASK: u32 = 4;
const IRQ_STATUS: u32 = 8;
const CHANNEL_BASE: u32 = 0x20;
const CHANNEL_STRIDE: u32 = 0x20;
const REQUEST_BASE: u32 = 0x120;
const ALL_EVENTS: u32 = 0x0101_0101;
const DDR_END: u64 = 0x8000_0000;
const AUDIO_BASE: u64 = 0x9140_f000;
const AUDIO_END: u64 = 0x9141_0000;
const I2S_RX: u64 = 0x9140_f1c0;
const I2S_TX: u64 = 0x9140_f1c8;
const PDM_RX: u64 = 0x9140_f4c0;
const LINE_MAX: u64 = 0x3fff_ffff;

#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
pub struct Transfer {
    config: u32,
    node: [u32; 4],
}

fn configuration(
    direction: u32,
    width: u32,
    burst: u32,
    priority: u32,
    timeout: u32,
    endian: u32,
) -> Option<u32> {
    let width = match width {
        1 => 0,
        2 => 1,
        4 => 2,
        _ => return None,
    };
    if direction > 1 || priority > 15 || timeout > 0xfff || endian > 3 {
        return None;
    }
    let burst = if burst == 0 { 8 } else { burst.min(8) };
    Some(
        direction
            | (width << 1)
            | (endian << 4)
            | ((burst - 1) << 8)
            | (priority << 12)
            | (timeout << 16),
    )
}

fn node(direction: u32, src: u64, dst: u64, size: u64) -> Option<[u32; 4]> {
    if size == 0 || size > LINE_MAX {
        return None;
    }
    let (memory, device, fifo) = match direction {
        0 => (src, dst, dst == I2S_TX),
        1 => (dst, src, src == I2S_RX || src == PDM_RX),
        _ => return None,
    };
    let valid_memory = matches!(memory.checked_add(size), Some(end) if end < DDR_END);
    let valid_device = fifo
        || (device >= AUDIO_BASE
            && matches!(device.checked_add(size), Some(end) if end < AUDIO_END));
    if !valid_memory || !valid_device {
        return None;
    }
    Some([size as u32, src as u32, dst as u32, 0].map(u32::to_le))
}

fn events(status: u32, channel: u32) -> u32 {
    let bits = status >> channel;
    (bits & 1) | ((bits >> 7) & 2) | ((bits >> 14) & 4) | ((bits >> 21) & 8)
}

trait Io {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
}

fn channel_enable(io: &mut impl Io, channel: u32, enable: bool) {
    let mask = ALL_EVENTS << channel;
    let chan = 1 << channel;
    if enable {
        let current = io.read(IRQ_MASK);
        io.write(IRQ_MASK, current & !mask);
        let current = io.read(CHANNEL_ENABLE);
        io.write(CHANNEL_ENABLE, current | chan);
    } else {
        let current = io.read(CHANNEL_ENABLE);
        io.write(CHANNEL_ENABLE, current & !chan);
        let current = io.read(IRQ_MASK);
        io.write(IRQ_MASK, current | mask);
    }
}

#[cfg(not(test))]
extern "C" {
    fn k230_pdma_read32(regs: *mut c_void, offset: u32) -> u32;
    fn k230_pdma_write32(regs: *mut c_void, offset: u32, value: u32);
    fn k230_pdma_dma_publish();
}

#[cfg(not(test))]
struct Registers(*mut c_void);

#[cfg(not(test))]
impl Io for Registers {
    fn read(&mut self, offset: u32) -> u32 {
        unsafe { k230_pdma_read32(self.0, offset) }
    }
    fn write(&mut self, offset: u32, value: u32) {
        unsafe { k230_pdma_write32(self.0, offset, value) }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_pdma_rust_prepare(
    out: *mut Transfer,
    dir: u32,
    width: u32,
    burst: u32,
    priority: u32,
    timeout: u32,
    endian: u32,
    src: u64,
    dst: u64,
    len: u64,
) -> i32 {
    let Some(config) = configuration(dir, width, burst, priority, timeout, endian) else {
        return -22;
    };
    let Some(node) = node(dir, src, dst, len) else {
        return -34;
    };
    out.write(Transfer { config, node });
    0
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_pdma_rust_program(
    regs: *mut c_void,
    channel: u32,
    request: u32,
    xfer: *const Transfer,
    cpu: *mut [u32; 4],
    dma: u32,
) {
    let mut io = Registers(regs);
    let base = CHANNEL_BASE + CHANNEL_STRIDE * channel;
    cpu.write((*xfer).node);
    k230_pdma_dma_publish();
    io.write(base + 8, (*xfer).config);
    io.write(REQUEST_BASE + channel * 4, request);
    io.write(base + 12, dma);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_pdma_rust_channel(regs: *mut c_void, channel: u32, enable: bool) {
    channel_enable(&mut Registers(regs), channel, enable);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_pdma_rust_control(regs: *mut c_void, channel: u32, command: u32) {
    Registers(regs).write(CHANNEL_BASE + CHANNEL_STRIDE * channel, command);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_pdma_rust_clear(regs: *mut c_void, channel: u32) {
    Registers(regs).write(IRQ_STATUS, ALL_EVENTS << channel);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_pdma_rust_init(regs: *mut c_void, channels: u32) {
    let mut io = Registers(regs);
    io.write(CHANNEL_ENABLE, 0);
    io.write(IRQ_MASK, u32::MAX);
    io.write(IRQ_STATUS, u32::MAX);
    for channel in 0..channels.min(CHANNELS) {
        io.write(CHANNEL_BASE + CHANNEL_STRIDE * channel, 2);
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_pdma_rust_irq(regs: *mut c_void) -> u32 {
    let mut io = Registers(regs);
    let pending = io.read(IRQ_STATUS);
    if pending != 0 {
        io.write(IRQ_STATUS, pending);
    }
    pending
}

#[no_mangle]
pub extern "C" fn k230_pdma_rust_events(status: u32, channel: u32) -> u32 {
    if channel < CHANNELS {
        events(status, channel)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_matches_i2s_and_pdm_bursts() {
        assert_eq!(configuration(0, 4, 4, 1, 0xfff, 0), Some(0x0fff_1304));
        assert_eq!(configuration(1, 4, 1, 1, 0xfff, 0), Some(0x0fff_1005));
        assert_eq!(configuration(0, 4, 0, 1, 0xfff, 0), Some(0x0fff_1704));
        assert_eq!(configuration(0, 8, 4, 1, 0xfff, 0), None);
    }

    #[test]
    fn fifo_is_fixed_and_memory_uses_checked_extents() {
        assert_eq!(
            node(0, 0x1200, I2S_TX, 0x10000),
            Some([0x10000, 0x1200, I2S_TX as u32, 0])
        );
        assert_eq!(
            node(1, PDM_RX, 0x1200, 4096),
            Some([4096, PDM_RX as u32, 0x1200, 0])
        );
        assert_eq!(node(1, I2S_RX, DDR_END - 8, 16), None);
        assert_eq!(node(0, u64::MAX, I2S_TX, 16), None);
        assert_eq!(node(0, 0x1200, I2S_TX, 0), None);
    }

    struct Bank {
        enable: u32,
        mask: u32,
    }
    impl Io for Bank {
        fn read(&mut self, offset: u32) -> u32 {
            if offset == IRQ_MASK {
                self.mask
            } else {
                self.enable
            }
        }
        fn write(&mut self, offset: u32, value: u32) {
            if offset == IRQ_MASK {
                self.mask = value;
            } else {
                self.enable = value;
            }
        }
    }

    #[test]
    fn masks_and_decodes_each_channel_independently() {
        let mut bank = Bank {
            enable: 1,
            mask: !ALL_EVENTS,
        };
        channel_enable(&mut bank, 3, true);
        assert_eq!(bank.enable, 9);
        assert_eq!(bank.mask, !(ALL_EVENTS | (ALL_EVENTS << 3)));
        channel_enable(&mut bank, 3, false);
        assert_eq!((bank.enable, bank.mask), (1, !ALL_EVENTS));
        let status = 0x0800_0108;
        assert_eq!(k230_pdma_rust_events(status, 0), 2);
        assert_eq!(k230_pdma_rust_events(status, 3), 9);
        assert_eq!(k230_pdma_rust_events(status, 8), 0);
    }
}
