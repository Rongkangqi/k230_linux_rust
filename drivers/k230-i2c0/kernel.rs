// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

#[path = "k230-i2c-engine.rs"]
mod engine;

use core::ffi::{c_int, c_ulong, c_void};
use engine::{Error, Event, MessageInfo, Messages, RegisterIo, Transfer};

const I2C_M_RD: u16 = 0x0001;
const I2C_M_DMA_SAFE: u16 = 0x0200;
const EIO: c_int = -5;
const EAGAIN: c_int = -11;
const EINVAL: c_int = -22;
const EOPNOTSUPP: c_int = -95;
const EREMOTEIO: c_int = -121;

#[repr(C)]
pub struct Message {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

struct Request<'a> {
    transfer: Transfer,
    messages: LinuxMessages<'a>,
    result: c_int,
}

struct LinuxMessages<'a>(&'a [Message]);

impl Messages for LinuxMessages<'_> {
    fn info(&self, index: usize) -> Option<MessageInfo> {
        let message = self.0.get(index)?;
        Some(MessageInfo {
            len: usize::from(message.len),
            read: message.flags & I2C_M_RD != 0,
        })
    }

    fn output(&self, index: usize, offset: usize) -> Option<u8> {
        let message = self.0.get(index)?;
        if offset >= usize::from(message.len) || message.flags & I2C_M_RD != 0 {
            return None;
        }
        // The kernel keeps the checked buffer live during this synchronous transfer.
        Some(unsafe { message.buf.add(offset).read() })
    }

    fn input(&mut self, index: usize, offset: usize, value: u8) -> bool {
        let Some(message) = self.0.get(index) else {
            return false;
        };
        if offset >= usize::from(message.len) || message.flags & I2C_M_RD == 0 {
            return false;
        }
        unsafe { message.buf.add(offset).write(value) };
        true
    }
}

struct Regmap(*mut c_void);

unsafe extern "C" {
    fn k230_i2c_reg_read(ctx: *mut c_void, register: u32, value: *mut u32) -> c_int;
    fn k230_i2c_reg_write(ctx: *mut c_void, register: u32, value: u32) -> c_int;
    fn k230_i2c_arm_wait(
        ctx: *mut c_void,
        request: *mut c_void,
        mask: u32,
        timeout: c_ulong,
    ) -> c_int;
}

impl RegisterIo for Regmap {
    fn read(&mut self, register: u32) -> Result<u32, i32> {
        let mut value = 0;
        let status = unsafe { k230_i2c_reg_read(self.0, register, &mut value) };
        if status < 0 {
            Err(status)
        } else {
            Ok(value)
        }
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), i32> {
        let status = unsafe { k230_i2c_reg_write(self.0, register, value) };
        if status < 0 {
            Err(status)
        } else {
            Ok(())
        }
    }
}

/// The kernel supplies live messages and buffers, holds runtime PM and
/// serializes master_xfer. The controller starts and ends disabled.
#[no_mangle]
pub unsafe extern "C" fn k230_i2c_rust_xfer(
    ctx: *mut c_void,
    messages: *const Message,
    count: c_int,
    tx_depth: u32,
    rx_depth: u32,
    timeout: c_ulong,
) -> c_int {
    if ctx.is_null() || messages.is_null() || count <= 0 || tx_depth == 0 || rx_depth == 0 {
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

    let mut io = Regmap(ctx);
    let setup = io
        .write(engine::IC_INTR_MASK, 0)
        .and_then(|()| io.read(engine::IC_CLR_INTR))
        .and_then(|_| io.write(engine::IC_TAR, u32::from(address)))
        .and_then(|()| io.write(engine::IC_ENABLE, 1));
    if let Err(code) = setup {
        return code;
    }

    let mut request = Request {
        transfer: Transfer::new(tx_depth as usize, rx_depth as usize),
        messages: LinuxMessages(messages),
        result: EIO,
    };
    // The C waiter masks and synchronizes the IRQ before releasing this stack
    // address or allowing the caller to free the buffers.
    let status = unsafe {
        k230_i2c_arm_wait(
            ctx,
            core::ptr::addr_of_mut!(request).cast(),
            engine::INITIAL_MASK,
            timeout,
        )
    };
    if status < 0 {
        return status;
    }
    if request.result == 0 {
        count
    } else {
        request.result
    }
}

/// Called by the serialized Linux hard IRQ while its opaque request is live.
/// Returns zero for IRQ_NONE, one for progress and two to mask and complete.
#[no_mangle]
pub unsafe extern "C" fn k230_i2c_rust_irq(ctx: *mut c_void, request: *mut c_void) -> c_int {
    let request = unsafe { &mut *request.cast::<Request<'_>>() };
    match request
        .transfer
        .interrupt(&mut Regmap(ctx), &mut request.messages)
    {
        Event::Unclaimed => 0,
        Event::InProgress => 1,
        Event::Finished(result) => {
            request.result = match result {
                Ok(()) => 0,
                Err(Error::Io(code)) => code,
                Err(Error::Abort(source)) if source & 0x1f != 0 => EREMOTEIO,
                Err(Error::Abort(source)) if source & (1 << 12) != 0 => EAGAIN,
                Err(Error::Abort(source)) if source & (1 << 5) != 0 => EINVAL,
                Err(_) => EIO,
            };
            2
        }
    }
}
