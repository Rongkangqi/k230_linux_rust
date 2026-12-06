use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::raw::{c_int, c_ulong};

const SENSOR_ADDRESS: u16 = 0x7e;
const I2C_RDWR: c_ulong = 0x0707;
const I2C_M_RD: u16 = 1;

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cTransfer {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

unsafe extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

fn read_id_register(bus: &File, register: u16) -> io::Result<u8> {
    let mut selector = register.to_be_bytes();
    let mut value = [0u8];
    let mut messages = [
        I2cMsg {
            addr: SENSOR_ADDRESS,
            flags: 0,
            len: 2,
            buf: selector.as_mut_ptr(),
        },
        I2cMsg {
            addr: SENSOR_ADDRESS,
            flags: I2C_M_RD,
            len: 1,
            buf: value.as_mut_ptr(),
        },
    ];
    let mut transfer = I2cTransfer {
        msgs: messages.as_mut_ptr(),
        nmsgs: messages.len() as u32,
    };

    // These layouts match Linux UAPI. All buffers stay live and writable for the
    // synchronous ioctl, and neither message can access beyond its buffer.
    let completed = unsafe { ioctl(bus.as_raw_fd(), I2C_RDWR, &mut transfer as *mut I2cTransfer) };
    match completed {
        2 => Ok(value[0]),
        -1 => Err(io::Error::last_os_error()),
        _ => Err(io::Error::other("incomplete I2C transfer")),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bus = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/i2c-0")?;
    let id = u16::from_be_bytes([
        read_id_register(&bus, 0x03f0)?,
        read_id_register(&bus, 0x03f1)?,
    ]);
    if id != 0x2093 {
        return Err(format!("unexpected GC2093 chip ID: 0x{id:04x}").into());
    }
    println!("/dev/i2c-0 address 0x{SENSOR_ADDRESS:02x}: GC2093 chip ID 0x{id:04x}");
    Ok(())
}
