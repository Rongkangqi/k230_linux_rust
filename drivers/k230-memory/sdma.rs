// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const DDR_END: u64 = 0x8000_0000;
const ENABLE: u32 = 0x00;
const IRQ_MASK: u32 = 0x04;
const IRQ_STATUS: u32 = 0x08;
const CHANNEL_BASE: u32 = 0x50;
const CHANNEL_STEP: u32 = 0x30;
const CHANNEL_EVENTS: u32 = 0x111;

#[repr(transparent)]
#[derive(Debug, Eq, PartialEq)]
pub struct Node([u32; 6]);

fn linear_node(src: u64, dst: u64, bytes: u64) -> Option<Node> {
    if bytes == 0 {
        return None;
    }
    let src_end = src.checked_add(bytes)?;
    let dst_end = dst.checked_add(bytes)?;
    if src_end > DDR_END || dst_end > DDR_END || (src < dst_end && dst < src_end) {
        return None;
    }

    // Line mode bit 28 is zero. A zero next pointer terminates the list.
    Some(Node(
        [0, src as u32, bytes as u32, 0, dst as u32, 0].map(u32::to_le),
    ))
}

trait Io {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
    fn publish(&mut self);
}

fn start(io: &mut impl Io, channel: u32, list_dma: u32) {
    let base = CHANNEL_BASE + CHANNEL_STEP * channel;
    let pending = CHANNEL_EVENTS << channel;
    let done = 1 << channel;
    io.write(IRQ_STATUS, pending);
    let mask = io.read(IRQ_MASK);
    io.write(IRQ_MASK, (mask | pending) & !done);
    let enabled = io.read(ENABLE);
    io.write(ENABLE, enabled | done);
    // Increment both addresses, no decompression, normal memory copy.
    io.write(base + 8, 0);
    io.publish();
    io.write(base + 0x10, list_dma);
    io.write(base, 1);
}

fn acknowledge(io: &mut impl Io, channel: u32) -> i32 {
    let seen = io.read(IRQ_STATUS) & (CHANNEL_EVENTS << channel);
    if seen == 0 {
        return 0;
    }
    io.write(IRQ_STATUS, seen);
    if seen & (1 << channel) != 0 {
        2
    } else {
        1
    }
}

fn stop(io: &mut impl Io, channel: u32) {
    let mask = io.read(IRQ_MASK);
    io.write(IRQ_MASK, mask | (CHANNEL_EVENTS << channel));
    io.write(CHANNEL_BASE + CHANNEL_STEP * channel, 2);
}

fn retire(io: &mut impl Io, channel: u32) {
    let mask = io.read(IRQ_MASK);
    let bits = CHANNEL_EVENTS << channel;
    io.write(IRQ_MASK, mask | bits);
    let enabled = io.read(ENABLE);
    io.write(ENABLE, enabled & !(1 << channel));
    io.write(IRQ_STATUS, bits);
}

#[cfg(not(test))]
extern "C" {
    fn k230_gdma_read32(regs: *mut c_void, offset: u32) -> u32;
    fn k230_gdma_write32(regs: *mut c_void, offset: u32, value: u32);
    fn k230_gdma_dma_publish();
}

#[cfg(not(test))]
struct Registers(*mut c_void);

#[cfg(not(test))]
impl Io for Registers {
    fn read(&mut self, offset: u32) -> u32 {
        unsafe { k230_gdma_read32(self.0, offset) }
    }
    fn write(&mut self, offset: u32, value: u32) {
        unsafe { k230_gdma_write32(self.0, offset, value) }
    }
    fn publish(&mut self) {
        unsafe { k230_gdma_dma_publish() }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_sdma_rust_prepare(
    out: *mut Node,
    src: u64,
    dst: u64,
    len: u64,
) -> i32 {
    let Some(node) = linear_node(src, dst, len) else {
        return -22;
    };
    out.write(node);
    0
}

// The shared GSDMA register lock serializes start, stop and retire with GDMA
// reset. The channel lock also serializes its IRQ ack against descriptor reuse.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_sdma_rust_submit(
    regs: *mut c_void,
    chan: u32,
    cpu: *mut Node,
    dma: u32,
    node: *const Node,
) {
    cpu.write(node.read());
    start(&mut Registers(regs), chan, dma);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_sdma_rust_irq(regs: *mut c_void, chan: u32) -> i32 {
    acknowledge(&mut Registers(regs), chan)
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_sdma_rust_stop(regs: *mut c_void, chan: u32) {
    stop(&mut Registers(regs), chan);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_sdma_rust_retire(regs: *mut c_void, chan: u32) {
    retire(&mut Registers(regs), chan);
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    #[test]
    fn line_mode_layout_and_bounds() {
        assert_eq!(
            linear_node(0x1001, 0x8007, 0x110),
            Some(Node([0, 0x1001, 0x110, 0, 0x8007, 0]))
        );
        assert_eq!(linear_node(0x1000, 0x1001, 0x10), None);
        assert_eq!(linear_node(0x1000, 0x8000, 0), None);
        assert_eq!(linear_node(0x1000, DDR_END - 8, 16), None);
        assert_eq!(linear_node(u64::MAX, 0x8000, 16), None);
    }

    struct Bank {
        irq: u32,
        writes: Vec<(u32, u32)>,
    }
    impl Io for Bank {
        fn read(&mut self, offset: u32) -> u32 {
            match offset {
                IRQ_STATUS => self.irq,
                IRQ_MASK => !(1 << 18),
                _ => 1 << 4,
            }
        }
        fn write(&mut self, offset: u32, value: u32) {
            self.writes.push((offset, value));
        }
        fn publish(&mut self) {
            self.writes.push((u32::MAX, 0));
        }
    }

    #[test]
    fn start_orders_the_node_and_preserves_gdma() {
        let mut bank = Bank {
            irq: 0,
            writes: vec![],
        };
        start(&mut bank, 3, 0x4008);
        assert_eq!(
            &bank.writes[..],
            &[
                (IRQ_STATUS, 0x888),
                (IRQ_MASK, !(0x40008)),
                (ENABLE, 0x18),
                (0xe8, 0),
                (u32::MAX, 0),
                (0xf0, 0x4008),
                (0xe0, 1)
            ]
        );
        stop(&mut bank, 3);
        assert_eq!(bank.writes.last(), Some(&(0xe0, 2)));
        retire(&mut bank, 3);
        assert_eq!(bank.writes.last(), Some(&(IRQ_STATUS, 0x888)));
    }

    #[test]
    fn irq_does_not_acknowledge_another_channel_or_complete_on_a_node_event() {
        let mut bank = Bank {
            irq: (1 << 18) | 0x23,
            writes: vec![],
        };
        assert_eq!(acknowledge(&mut bank, 1), 2);
        assert_eq!(bank.writes.as_slice(), &[(IRQ_STATUS, 0x22)]);
        bank.irq = 0x20;
        assert_eq!(acknowledge(&mut bank, 1), 1);
        assert_eq!(acknowledge(&mut bank, 0), 0);
    }
}
