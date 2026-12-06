// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

use core::ffi::c_void;

const EINVAL: i32 = -22;
const SHORT: u8 = 0x05;
const SHORT_PARAM: u8 = 0x15;
const LONG: u8 = 0x39;

unsafe extern "C" {
    fn k230_dsi_payload(ctx: *mut c_void, word: u32) -> i32;
    fn k230_dsi_header(ctx: *mut c_void, word: u32) -> i32;
}

fn packet(
    kind: u8,
    channel: u8,
    bytes: &[u8],
    mut write_payload: impl FnMut(u32) -> i32,
) -> Result<u32, i32> {
    if channel > 3 {
        return Err(EINVAL);
    }
    let vc = u32::from(channel) << 6;
    match (kind, bytes) {
        (SHORT, [command]) => return Ok(u32::from(SHORT) | vc | (u32::from(*command) << 8)),
        (SHORT_PARAM, [_, _]) | (LONG, [_, _, _, ..]) => {}
        _ => return Err(EINVAL),
    }
    let count = u16::try_from(bytes.len()).map_err(|_| EINVAL)?;
    for chunk in bytes.chunks(4) {
        let mut word = 0;
        for (&byte, shift) in chunk.iter().zip([0, 8, 16, 24]) {
            word |= u32::from(byte) << shift;
        }
        let result = write_payload(word);
        if result < 0 {
            return Err(result);
        }
    }
    // Keep the vendor host's long-packet transport for two-byte DCS commands.
    Ok(u32::from(LONG) | vc | (u32::from(count) << 8))
}

/// Byte-clock divisor layout for the K230 DW DSI CLKMGR_CFG register.
#[no_mangle]
pub extern "C" fn k230_dsi_lp_dividers(phy_khz: u32, esc_mhz: u32) -> u32 {
    let byte_mhz = phy_khz / 1000 / 8;
    let esc = byte_mhz.div_ceil(esc_mhz.clamp(1, 20)).clamp(2, 255);
    let to = byte_mhz.clamp(1, 255);
    (to << 8) | esc
}

/// Called from the registered AML020T DRM DSI host write callback.
#[no_mangle]
pub unsafe extern "C" fn k230_dsi_aml020t_write(
    ctx: *mut c_void,
    kind: u8,
    channel: u8,
    tx: *const u8,
    size: usize,
) -> i32 {
    if ctx.is_null() || tx.is_null() || size > u16::MAX as usize {
        return EINVAL;
    }
    let data = unsafe { core::slice::from_raw_parts(tx, size) };
    match packet(kind, channel, data, |word| unsafe {
        k230_dsi_payload(ctx, word)
    }) {
        Ok(word) => unsafe { k230_dsi_header(ctx, word) },
        Err(status) => status,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use self::std::vec::Vec;
    use super::*;

    #[test]
    fn aml020t_clock_dividers_match_byte_clock() {
        assert_eq!(k230_dsi_lp_dividers(480_000, 10), 0x3c06);
        assert_eq!(k230_dsi_lp_dividers(80_000, 20), 0x0a02);
    }

    #[test]
    fn short_command_has_no_payload_write() {
        assert_eq!(packet(0x05, 0, &[0x29], |_| panic!()), Ok(0x2905));
    }

    #[test]
    fn long_words_are_little_endian_and_tail_is_zero_filled() {
        let mut words = Vec::new();
        assert_eq!(
            packet(0x39, 1, &[0xff, 0x77, 1, 0, 0, 0x13], |word| {
                words.push(word);
                0
            }),
            Ok(0x0679)
        );
        assert_eq!(words, [0x000177ff, 0x00001300]);
    }

    #[test]
    fn two_byte_command_keeps_vendor_long_packet_and_propagates_timeout() {
        assert_eq!(packet(0x15, 0, &[0xef, 8], |_| 0), Ok(0x0239));
        assert_eq!(packet(0x15, 0, &[0xef, 8], |_| -110), Err(-110));
    }
}
