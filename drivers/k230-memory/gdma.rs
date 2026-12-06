// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

#[cfg(not(test))]
use core::ffi::c_void;

const EINVAL: i32 = -22;
const ERANGE: i32 = -34;
const ROTATE_MASK: u32 = 0x0f;
const REFLECT_MASK: u32 = 0x30;
const DDR_END: u64 = 0x8000_0000;

const CHANNEL_ENABLE: u32 = 0x00;
const INTERRUPT_MASK: u32 = 0x04;
const INTERRUPT_STATUS: u32 = 0x08;
const CONFIG: u32 = 0x0c;
const CONTROL: u32 = 0x10;
const LIST_BASE: u32 = 0x14;
const WEIGHT: u32 = 0x48;
const ENABLE_GDMA: u32 = 1 << 4;
const DONE: u32 = 1 << 18;
const GDMA_INTERRUPTS: u32 = 7 << 16;

#[repr(C)]
pub struct Frame {
    addr: [u64; 3],
    pitch: [u32; 3],
    width: u32,
    height: u32,
    fourcc: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Plane {
    pixel_bits: u8,
    width: u16,
    height: u16,
}

#[repr(C)]
pub struct Format {
    plane_count: u8,
    planes: [Plane; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct Node([u32; 6]);

const NODE_SIZE: usize = core::mem::size_of::<Node>();
const MAX_NODES: usize = 3;

fn validate_plane(addr: u64, pitch: u32, plane: &Plane) -> Result<(), i32> {
    let bytes_per_pixel = match plane.pixel_bits {
        0..=3 => u32::from(plane.pixel_bits) + 1,
        _ => return Err(EINVAL),
    };
    if plane.width == 0
        || plane.height == 0
        || pitch < u32::from(plane.width) * bytes_per_pixel
        || pitch > u32::from(u16::MAX)
    {
        return Err(EINVAL);
    }
    let length = u64::from(pitch) * u64::from(plane.height);
    match addr.checked_add(length) {
        Some(end) if end < DDR_END => Ok(()),
        _ => Err(ERANGE),
    }
}

fn descriptor_list(
    src: &Frame,
    dst: &Frame,
    src_fmt: &Format,
    dst_fmt: &Format,
    rotation: u32,
    list_dma: u64,
) -> Result<[Node; MAX_NODES], i32> {
    let rotate = rotation & ROTATE_MASK;
    let rotate_hw = match rotate {
        1 => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => return Err(EINVAL),
    };
    let expected = if rotate == 2 || rotate == 8 {
        (src.height, src.width)
    } else {
        (src.width, src.height)
    };
    let count = usize::from(src_fmt.plane_count);
    if rotation & !(ROTATE_MASK | REFLECT_MASK) != 0
        || src.fourcc != dst.fourcc
        || expected != (dst.width, dst.height)
        || src.width == 0
        || src.height == 0
        || src.width > u32::from(u16::MAX)
        || src.height > u32::from(u16::MAX)
        || !(1..=MAX_NODES).contains(&count)
        || src_fmt.plane_count != dst_fmt.plane_count
    {
        return Err(EINVAL);
    }
    if list_dma & 3 != 0
        || !matches!(list_dma.checked_add((count * NODE_SIZE) as u64), Some(end) if end < DDR_END)
    {
        return Err(ERANGE);
    }

    let input = src_fmt
        .planes
        .iter()
        .zip(src.addr.into_iter().zip(src.pitch));
    let output = dst_fmt
        .planes
        .iter()
        .zip(dst.addr.into_iter().zip(dst.pitch));
    let mut list = [Node([0; 6]); MAX_NODES];
    for (index, (node, ((src_plane, (saddr, spitch)), (dst_plane, (daddr, dpitch))))) in list
        .iter_mut()
        .zip(input.zip(output))
        .take(count)
        .enumerate()
    {
        validate_plane(saddr, spitch, src_plane)?;
        validate_plane(daddr, dpitch, dst_plane)?;
        let last = index + 1 == count;
        let flags = rotate_hw
            | ((rotation & REFLECT_MASK) >> 2)
            | (u32::from(src_plane.pixel_bits) << 8)
            | (u32::from(last) << 30);
        let dims = u32::from(src_plane.width) | (u32::from(src_plane.height) << 16);
        let strides = spitch | (dpitch << 16);
        let next = if last {
            0
        } else {
            (list_dma + ((index + 1) * NODE_SIZE) as u64) as u32
        };
        *node = Node([flags, saddr as u32, dims, strides, daddr as u32, next].map(u32::to_le));
    }
    Ok(list)
}

trait Io {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
    fn dma_publish(&mut self);
}

fn enable(io: &mut impl Io, enabled: bool) {
    let bits = io.read(CHANNEL_ENABLE) & !ENABLE_GDMA;
    io.write(CHANNEL_ENABLE, bits | (u32::from(enabled) << 4));
}

fn configure(io: &mut impl Io) {
    io.write(INTERRUPT_MASK, u32::MAX);
    io.write(INTERRUPT_STATUS, GDMA_INTERRUPTS);
    enable(io, true);
    io.write(CONFIG, (7 << 8) | 0xff);
    io.write(WEIGHT, 0x444210);
    io.write(INTERRUPT_MASK, !DONE);
}

fn submit(io: &mut impl Io, list_dma: u32) {
    io.write(INTERRUPT_STATUS, GDMA_INTERRUPTS);
    io.dma_publish();
    io.write(LIST_BASE, list_dma);
    io.write(CONTROL, 1);
}

fn irq(io: &mut impl Io) -> i32 {
    let pending = io.read(INTERRUPT_STATUS) & GDMA_INTERRUPTS;
    if pending == 0 {
        return 0;
    }
    io.write(INTERRUPT_STATUS, pending);
    if pending & DONE != 0 {
        2
    } else {
        1
    }
}

fn stop(io: &mut impl Io) {
    enable(io, false);
    io.write(INTERRUPT_STATUS, GDMA_INTERRUPTS);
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

    fn dma_publish(&mut self) {
        unsafe { k230_gdma_dma_publish() }
    }
}

// C serializes rotate calls, passes validated kernel pointers and owns the
// coherent descriptor buffer, Linux completion, and MMIO mapping.
#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_gdma_rust_prepare(
    list: *mut [Node; MAX_NODES],
    dma: u64,
    src: *const Frame,
    dst: *const Frame,
    src_fmt: *const Format,
    dst_fmt: *const Format,
    rotation: u32,
) -> i32 {
    match descriptor_list(&*src, &*dst, &*src_fmt, &*dst_fmt, rotation, dma) {
        Ok(nodes) => {
            list.write(nodes);
            0
        }
        Err(error) => error,
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_gdma_rust_configure(regs: *mut c_void) {
    configure(&mut Registers(regs));
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_gdma_rust_submit(regs: *mut c_void, dma: u32) {
    submit(&mut Registers(regs), dma);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_gdma_rust_irq(regs: *mut c_void) -> i32 {
    irq(&mut Registers(regs))
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_gdma_rust_abort(regs: *mut c_void) {
    let mut io = Registers(regs);
    stop(&mut io);
    enable(&mut io, true);
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_gdma_rust_shutdown(regs: *mut c_void) {
    let mut io = Registers(regs);
    io.write(INTERRUPT_MASK, u32::MAX);
    stop(&mut io);
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    const fn planes(width: u16, height: u16) -> Format {
        Format {
            plane_count: 2,
            planes: [
                Plane {
                    pixel_bits: 0,
                    width,
                    height,
                },
                Plane {
                    pixel_bits: 1,
                    width: width / 2,
                    height: height / 2,
                },
                Plane {
                    pixel_bits: 0,
                    width: 0,
                    height: 0,
                },
            ],
        }
    }

    #[test]
    fn nv12_rotation_chains_two_little_endian_nodes() {
        let src = Frame {
            addr: [0x1000, 0x8000, 0],
            pitch: [128, 128, 0],
            width: 128,
            height: 64,
            fourcc: 0x3231564e,
        };
        let mut dst = Frame {
            addr: [0x10000, 0x18000, 0],
            pitch: [64, 64, 0],
            width: 64,
            height: 128,
            fourcc: src.fourcc,
        };
        let chain =
            descriptor_list(&src, &dst, &planes(128, 64), &planes(64, 128), 2, 0x20000).unwrap();
        assert_eq!(
            chain[0].0,
            [1, 0x1000, 0x400080, 0x400080, 0x10000, 0x20018]
        );
        assert_eq!(
            chain[1].0,
            [0x40000101, 0x8000, 0x200040, 0x400080, 0x18000, 0]
        );
        assert_eq!(chain[2], Node([0; 6]));
        dst.addr[0] = DDR_END - 4096;
        assert_eq!(
            descriptor_list(&src, &dst, &planes(128, 64), &planes(64, 128), 2, 0x20000),
            Err(ERANGE)
        );
    }

    struct Mock {
        status: u32,
        writes: Vec<(u32, u32)>,
    }

    impl Io for Mock {
        fn read(&mut self, _: u32) -> u32 {
            self.status
        }
        fn write(&mut self, offset: u32, value: u32) {
            self.writes.push((offset, value));
        }
        fn dma_publish(&mut self) {
            self.writes.push((u32::MAX, 0));
        }
    }

    #[test]
    fn initialization_unmasks_only_transfer_done() {
        let mut io = Mock {
            status: 0,
            writes: vec![],
        };
        configure(&mut io);
        assert_eq!(io.writes.first(), Some(&(INTERRUPT_MASK, u32::MAX)));
        assert_eq!(io.writes.last(), Some(&(INTERRUPT_MASK, !DONE)));
        stop(&mut io);
        assert_eq!(io.writes.last(), Some(&(INTERRUPT_STATUS, GDMA_INTERRUPTS)));
    }

    #[test]
    fn publishes_before_start_and_acks_only_gdma() {
        let mut io = Mock {
            status: DONE | (1 << 17) | 1,
            writes: vec![],
        };
        submit(&mut io, 0x20000);
        assert_eq!(irq(&mut io), 2);
        assert_eq!(
            io.writes,
            vec![
                (INTERRUPT_STATUS, GDMA_INTERRUPTS),
                (u32::MAX, 0),
                (LIST_BASE, 0x20000),
                (CONTROL, 1),
                (INTERRUPT_STATUS, DONE | (1 << 17))
            ]
        );
        io.status = 1 << 17;
        assert_eq!(irq(&mut io), 1);
        io.status = 1;
        assert_eq!(irq(&mut io), 0);
    }
}
