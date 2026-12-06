// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

#[path = "k230-i2c-engine.rs"]
mod engine;

use core::ffi::{c_int, c_void};
use engine::{Error, Master, RegisterIo};

const I2C_M_RD: u16 = 0x0001;
const I2C_M_DMA_SAFE: u16 = 0x0200;
const EIO: c_int = -5;
const EAGAIN: c_int = -11;
const EINVAL: c_int = -22;
const EOPNOTSUPP: c_int = -95;
const ETIMEDOUT: c_int = -110;
const EREMOTEIO: c_int = -121;

#[repr(C)]
pub struct Message {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

struct Regmap(*mut c_void);

unsafe extern "C" {
    fn k230_i2c_reg_read(ctx: *mut c_void, register: u32, value: *mut u32) -> c_int;
    fn k230_i2c_reg_write(ctx: *mut c_void, register: u32, value: u32) -> c_int;
    fn k230_i2c_time_ns() -> u64;
    fn k230_i2c_pause();
}

impl RegisterIo for Regmap {
    fn read(&mut self, register: u32) -> Result<u32, i32> {
        let mut value = 0;
        // The C adapter keeps the context alive and runtime-resumed.
        let result = unsafe { k230_i2c_reg_read(self.0, register, &mut value) };
        if result < 0 {
            Err(result)
        } else {
            Ok(value)
        }
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), i32> {
        let result = unsafe { k230_i2c_reg_write(self.0, register, value) };
        if result < 0 {
            Err(result)
        } else {
            Ok(())
        }
    }

    fn now_ns(&mut self) -> u64 {
        unsafe { k230_i2c_time_ns() }
    }

    fn pause(&mut self) {
        unsafe { k230_i2c_pause() }
    }
}

/// # Safety
/// The C adapter must hold the bus lock and a runtime-PM reference. Linux
/// supplies a live msg array and valid buffers, exclusively writable for reads.
#[no_mangle]
pub unsafe extern "C" fn k230_i2c_rust_xfer(
    ctx: *mut c_void,
    messages: *const Message,
    count: c_int,
    rx_depth: u32,
    timeout_ns: u64,
) -> c_int {
    if ctx.is_null() || messages.is_null() || count <= 0 || rx_depth == 0 {
        return EINVAL;
    }
    let messages = unsafe { core::slice::from_raw_parts(messages, count as usize) };
    let Some(first) = messages.first() else {
        return EINVAL;
    };
    let address = first.addr;
    for msg in messages {
        if msg.addr != address
            || address > 0x7f
            || msg.len == 0
            || msg.flags & !(I2C_M_RD | I2C_M_DMA_SAFE) != 0
        {
            return EOPNOTSUPP;
        }
        if msg.buf.is_null() {
            return EINVAL;
        }
    }

    let mut regmap = Regmap(ctx);
    let result = Master::transaction(
        &mut regmap,
        address,
        rx_depth as usize,
        timeout_ns,
        |master| {
            for (index, msg) in messages.iter().enumerate() {
                let len = usize::from(msg.len);
                let restart = index != 0;
                let last = index + 1 == messages.len();
                if msg.flags & I2C_M_RD != 0 {
                    let bytes = unsafe { core::slice::from_raw_parts_mut(msg.buf, len) };
                    master.read_message(bytes, restart, last)?;
                } else {
                    let bytes = unsafe { core::slice::from_raw_parts(msg.buf, len) };
                    master.write_message(bytes, restart, last)?;
                }
            }
            Ok(())
        },
    );

    match result {
        Ok(()) => count,
        Err(Error::Io(code)) => code,
        Err(Error::Timeout) => ETIMEDOUT,
        Err(Error::Fifo) => EIO,
        Err(Error::Abort(source)) if source & 0x1f != 0 => EREMOTEIO,
        Err(Error::Abort(source)) if source & (1 << 12) != 0 => EAGAIN,
        Err(Error::Abort(source)) if source & (1 << 5) != 0 => EINVAL,
        Err(Error::Abort(_)) => EIO,
    }
}
