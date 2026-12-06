// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

use core::ffi::c_void;

const EINVAL: i32 = -22;

#[derive(Clone, Copy)]
struct Packet<'a> {
    delay_ms: u8,
    payload: &'a [u8],
}

fn next(bytes: &[u8]) -> Option<(Packet<'_>, &[u8])> {
    let ([kind, delay, length], tail) = bytes.split_first_chunk::<3>()?;
    let length = usize::from(*length);
    match (*kind, length) {
        (0x05, 1) | (0x15, 2) | (0x39, 3..) => {}
        _ => return None,
    }
    let (payload, remaining) = tail.split_at_checked(length)?;
    Some((
        Packet {
            delay_ms: *delay,
            payload,
        },
        remaining,
    ))
}

fn run(mut blob: &[u8], mut send: impl FnMut(Packet<'_>) -> i32) -> i32 {
    if blob.is_empty() {
        return EINVAL;
    }
    while !blob.is_empty() {
        let Some((packet, rest)) = next(blob) else {
            return EINVAL;
        };
        let status = send(packet);
        if status < 0 {
            return status;
        }
        blob = rest;
    }
    0
}

unsafe extern "C" {
    fn k230_aml_dcs_write(ctx: *mut c_void, data: *const u8, size: usize) -> i32;
    fn k230_aml_sleep_ms(ms: u32);
}

/// Blob is an immutable device-tree property held by the DRM bridge.
#[no_mangle]
pub unsafe extern "C" fn k230_aml020t_validate(data: *const u8, size: usize) -> i32 {
    if data.is_null() || size > isize::MAX as usize {
        return EINVAL;
    }
    run(unsafe { core::slice::from_raw_parts(data, size) }, |_| 0)
}

/// Runs the validated DCS list in DRM panel process context.
#[no_mangle]
pub unsafe extern "C" fn k230_aml020t_prepare(
    ctx: *mut c_void,
    data: *const u8,
    size: usize,
) -> i32 {
    if ctx.is_null() || data.is_null() || size > isize::MAX as usize {
        return EINVAL;
    }
    let blob = unsafe { core::slice::from_raw_parts(data, size) };
    // Validate the entire list before sending the first command.
    if run(blob, |_| 0) != 0 {
        return EINVAL;
    }
    run(blob, |cmd| unsafe {
        let result = k230_aml_dcs_write(ctx, cmd.payload.as_ptr(), cmd.payload.len());
        if result >= 0 && cmd.delay_ms != 0 {
            k230_aml_sleep_ms(u32::from(cmd.delay_ms));
        }
        result
    })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use self::std::vec::Vec;
    use super::*;

    #[test]
    fn preserves_sleep_out_and_display_on_delays() {
        let mut observed = Vec::new();
        let result = run(&[0x05, 120, 1, 0x11, 0x05, 20, 1, 0x29], |p| {
            observed.extend_from_slice(p.payload);
            observed.push(p.delay_ms);
            0
        });
        assert_eq!(result, 0);
        assert_eq!(observed, [0x11, 120, 0x29, 20]);
    }

    #[test]
    fn rejects_truncation_and_wrong_packet_shape() {
        assert_eq!(run(&[0x39, 0, 3, 0xff, 0x77], |_| 0), EINVAL);
        assert_eq!(run(&[0x15, 0, 1, 0xf0], |_| 0), EINVAL);
        assert_eq!(run(&[], |_| 0), EINVAL);
    }

    #[test]
    fn returns_transport_error() {
        assert_eq!(run(&[0x05, 0, 1, 0x11], |_| -5), -5);
    }
}
