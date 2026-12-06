// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

use core::ffi::{c_int, c_ulong};

const I2C_RDWR: c_ulong = 0x0707;
const I2C_M_RD: u16 = 1;
const GC2093_ID: u16 = 0x2093;
const ADDRESSES: [u8; 2] = [0x7e, 0x37];

#[repr(C)]
struct Message {
    address: u16,
    flags: u16,
    length: u16,
    buffer: *mut u8,
}

#[repr(C)]
struct Transfer {
    messages: *mut Message,
    count: u32,
}

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

fn exchange(fd: c_int, messages: &mut [Message]) -> bool {
    let mut transfer = Transfer {
        messages: messages.as_mut_ptr(),
        count: messages.len() as u32,
    };
    // These descriptors and their buffers remain live for the synchronous ioctl.
    let completed = unsafe { ioctl(fd, I2C_RDWR, &mut transfer as *mut Transfer) };
    completed == transfer.count as c_int
}

fn read(fd: c_int, address: u8, register: u16) -> Option<u8> {
    let mut selector = register.to_be_bytes();
    let mut byte = 0;
    let mut messages = [
        Message {
            address: u16::from(address),
            flags: 0,
            length: 2,
            buffer: selector.as_mut_ptr(),
        },
        Message {
            address: u16::from(address),
            flags: I2C_M_RD,
            length: 1,
            buffer: &mut byte,
        },
    ];
    exchange(fd, &mut messages).then_some(byte)
}

fn probe(mut read: impl FnMut(u8, u16) -> Option<u8>) -> Option<u8> {
    ADDRESSES.into_iter().find(|&address| {
        let Some(high) = read(address, 0x03f0) else {
            return false;
        };
        let Some(low) = read(address, 0x03f1) else {
            return false;
        };
        u16::from_be_bytes([high, low]) == GC2093_ID
    })
}

/// Returns the responding 7-bit address, or -1 if neither candidate returns
/// the GC2093 chip ID. The caller retains ownership of fd.
#[no_mangle]
pub extern "C" fn k230_gc2093_probe(fd: c_int) -> c_int {
    probe(|address, register| read(fd, address, register)).map_or(-1, i32::from)
}

/// The caller supplies a writable single-byte output.
#[no_mangle]
pub unsafe extern "C" fn k230_gc2093_read(
    fd: c_int,
    address: u8,
    register: u16,
    out: *mut u8,
) -> c_int {
    if out.is_null() || !ADDRESSES.contains(&address) {
        return -1;
    }
    let Some(value) = read(fd, address, register) else {
        return -1;
    };
    unsafe { out.write(value) };
    0
}

#[no_mangle]
pub extern "C" fn k230_gc2093_write(fd: c_int, address: u8, register: u16, value: u8) -> c_int {
    if !ADDRESSES.contains(&address) {
        return -1;
    }
    let [high, low] = register.to_be_bytes();
    let mut bytes = [high, low, value];
    let mut messages = [Message {
        address: u16::from(address),
        flags: 0,
        length: 3,
        buffer: bytes.as_mut_ptr(),
    }];
    if exchange(fd, &mut messages) {
        0
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aimaix_address_wins_with_correct_id() {
        let mut count = 0;
        let address = probe(|addr, reg| {
            assert_eq!(addr, 0x7e);
            count += 1;
            Some(if reg == 0x03f0 { 0x20 } else { 0x93 })
        });
        assert_eq!(address, Some(0x7e));
        assert_eq!(count, 2);
    }

    #[test]
    fn fallback_requires_actual_id() {
        assert_eq!(
            probe(|addr, reg| match (addr, reg) {
                (0x37, 0x03f0) => Some(0x20),
                (0x37, 0x03f1) => Some(0x93),
                _ => None,
            }),
            Some(0x37)
        );
        assert_eq!(probe(|_, _| Some(0)), None);
    }
}
