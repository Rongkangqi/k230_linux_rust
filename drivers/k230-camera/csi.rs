// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2024, Canaan Bright Sight Co., Ltd.
// PHY test-port sequence and mux field layout adapted from the vendor SDK.
// The original license notice is in LICENSE.canaan.
#![no_std]

use core::ffi::c_void;

unsafe extern "C" {
    fn k230_csi_test_writel(base: *mut c_void, offset: u32, value: u32);
    fn k230_csi_test_delay();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Clock(u32),
    Data(u32),
    Pause,
}

// Preserve vendor PHY test code ordering, including redundant writes and
// delays. The PHY2 test window uses the same protocol at a different offset.
fn program(address: u16, data: u8, mut apply: impl FnMut(Op)) {
    use Op::{Clock, Data, Pause};
    let [hi, lo] = address.to_be_bytes().map(u32::from);
    let en = 1 << 16;
    let clk = 1 << 1;
    for op in [
        Clock(0),
        Data(0),
        Pause,
        Data(en),
        Pause,
        Clock(clk),
        Data(en),
        Clock(0),
        Data(0),
        Data(hi),
        Clock(clk),
        Pause,
        Clock(0),
        Data(en | hi),
        Clock(clk),
        Data(en | lo),
        Pause,
        Clock(0),
        Data(lo),
        Data(u32::from(data)),
        Clock(0),
        Pause,
        Clock(clk),
        Pause,
        Clock(0),
    ] {
        apply(op);
    }
}

/// The passed MMIO window and offsets are owned by VVCAM. Caller serializes
/// hardware access and has already enabled/reset the receiver as appropriate.
#[no_mangle]
pub unsafe extern "C" fn k230_csi_rust_phy_write(
    base: *mut c_void,
    ctrl0: u32,
    ctrl1: u32,
    address: u16,
    data: u8,
) {
    program(address, data, |op| unsafe {
        match op {
            Op::Clock(value) => k230_csi_test_writel(base, ctrl0, value),
            Op::Data(value) => k230_csi_test_writel(base, ctrl1, value),
            Op::Pause => k230_csi_test_delay(),
        }
    });
}

fn route(old: u32, source: u32, port: u32) -> Option<u32> {
    if source > 4 || port > 2 {
        return None;
    }
    let shift = port * 3;
    Some((old & !(7 << shift)) | (source << shift))
}

/// Returns -1 for an invalid selector. Valid route words are written through out.
#[no_mangle]
pub unsafe extern "C" fn k230_csi_rust_route(
    old: u32,
    source: u32,
    port: u32,
    out: *mut u32,
) -> i32 {
    let Some(value) = route(old, source, port) else {
        return -1;
    };
    if out.is_null() {
        return -1;
    }
    unsafe { out.write(value) };
    0
}

#[cfg(test)]
mod tests {
    extern crate std;
    use self::std::vec::Vec;
    use super::*;

    #[test]
    fn writes_address_and_data_at_vendor_clock_edges() {
        use Op::{Clock, Data, Pause};
        let mut actual = Vec::new();
        program(0x0123, 0xab, |op| actual.push(op));
        assert_eq!(
            actual,
            [
                Clock(0),
                Data(0),
                Pause,
                Data(0x10000),
                Pause,
                Clock(2),
                Data(0x10000),
                Clock(0),
                Data(0),
                Data(1),
                Clock(2),
                Pause,
                Clock(0),
                Data(0x10001),
                Clock(2),
                Data(0x10023),
                Pause,
                Clock(0),
                Data(0x23),
                Data(0xab),
                Clock(0),
                Pause,
                Clock(2),
                Pause,
                Clock(0),
            ]
        );
    }

    #[test]
    fn preserves_other_ports_and_rejects_bad_indices() {
        assert_eq!(route(0xa5ff, 4, 1), Some(0xa5e7));
        assert_eq!(route(0, 5, 1), None);
        assert_eq!(route(0, 2, 3), None);
    }
}
