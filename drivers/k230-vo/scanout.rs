// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

use core::ffi::c_void;

const EINVAL: i32 = -22;
const REG_LOAD_CTL: u32 = 0x04;
const IRQ_STATUS: u32 = 0x3ec;

fn base_registers(layer: u32, offset: u32, luma: u64, chroma: u64) -> Option<[(u32, u32); 4]> {
    // Keep both hardware slots identical and use the vendor write order.
    let a = u32::try_from(luma).ok()?;
    let b = u32::try_from(chroma).ok()?;
    let entries = match layer {
        0 => [(0x04, a), (0x0c, a), (0x08, b), (0x10, b)], // video 2/3
        1 => [(0x0c, a), (0x14, a), (0x10, b), (0x18, b)], // RDMA video 1
        2 => [(0x08, a), (0x0c, a), (0x10, a), (0x14, a)], // OSD
        _ => return None,
    };
    offset.checked_add(0x18)?;
    Some(entries.map(|(reg, value)| (offset + reg, value)))
}

#[derive(Debug, PartialEq, Eq)]
enum Vblank {
    None,
    InFrontPorch(u64),
    AtFrameStart,
}

fn irq(status: u32, enabled: bool, delay_ns: u64) -> (u32, Vblank) {
    let action = match (status & 1 != 0 && enabled, delay_ns) {
        (false, _) => Vblank::None,
        (true, 0) => Vblank::AtFrameStart,
        (true, ns) => Vblank::InFrontPorch(ns),
    };
    (status & 7, action)
}

#[derive(Debug, PartialEq, Eq)]
enum CommitEvent {
    None,
    Arm,
    Send,
}

fn event_delivery(has_event: bool, mut get_vblank: impl FnMut() -> i32) -> CommitEvent {
    if !has_event {
        CommitEvent::None
    } else if get_vblank() == 0 {
        CommitEvent::Arm
    } else {
        CommitEvent::Send
    }
}

unsafe extern "C" {
    fn k230_vo_write(vo: *mut c_void, offset: u32, value: u32);
    fn k230_vo_schedule_vblank(vo: *mut c_void, delay_ns: u64);
    fn k230_vo_report_frame_start(vo: *mut c_void);
    fn k230_vo_get_vblank(crtc: *mut c_void) -> i32;
    fn k230_vo_arm_event(crtc: *mut c_void, event: *mut c_void);
    fn k230_vo_send_event(crtc: *mut c_void, event: *mut c_void);
}

/// Called from the plane update with a live mapped VO device.
#[no_mangle]
pub unsafe extern "C" fn k230_vo_program_base(
    vo: *mut c_void,
    layer: u32,
    offset: u32,
    luma: u64,
    chroma: u64,
) -> i32 {
    let Some(regs) = base_registers(layer, offset, luma, chroma) else {
        return EINVAL;
    };
    for (offset, value) in regs {
        unsafe { k230_vo_write(vo, offset, value) };
    }
    0
}

/// Check the GEM DMA base plus plane offset before converting to VO's 32-bit bus address.
#[no_mangle]
pub unsafe extern "C" fn k230_vo_scanout_address(base: u64, offset: u32, address: *mut u64) -> i32 {
    let Some(dma) = base
        .checked_add(u64::from(offset))
        .filter(|&dma| dma <= u64::from(u32::MAX))
    else {
        return EINVAL;
    };
    unsafe { address.write(dma) };
    0
}

/// The active region ends at vtotal - vfp lines after the frame-start IRQ.
#[no_mangle]
pub extern "C" fn k230_vo_vfp_delay_ns(clock_khz: u32, htotal: u32, vtotal: u32, vfp: u32) -> u64 {
    let Some(active_end) = vtotal.checked_sub(vfp) else {
        return 0;
    };
    u64::from(active_end)
        .checked_mul(u64::from(htotal))
        .and_then(|pixels| pixels.checked_mul(1_000_000_000))
        .and_then(|scaled| scaled.checked_div(u64::from(clock_khz) * 1000))
        .unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn k230_vo_rust_irq(
    vo: *mut c_void,
    status: u32,
    vblank_enabled: u32,
    delay_ns: u64,
) -> i32 {
    let (pending, action) = irq(status, vblank_enabled != 0, delay_ns);
    if pending == 0 {
        return 0;
    }
    unsafe {
        k230_vo_write(vo, IRQ_STATUS, pending);
        match action {
            Vblank::None => {}
            Vblank::InFrontPorch(ns) => k230_vo_schedule_vblank(vo, ns),
            Vblank::AtFrameStart => k230_vo_report_frame_start(vo),
        }
    }
    1
}

/// The caller hands over the atomic state's pending event. Linux's locked
/// helpers retain ownership of the event and of the vblank reference.
#[no_mangle]
pub unsafe extern "C" fn k230_vo_finish_commit(
    vo: *mut c_void,
    crtc: *mut c_void,
    event: *mut c_void,
) {
    unsafe { k230_vo_write(vo, REG_LOAD_CTL, 0x11) };
    match event_delivery(!event.is_null(), || unsafe { k230_vo_get_vblank(crtc) }) {
        CommitEvent::None => {}
        CommitEvent::Arm => unsafe { k230_vo_arm_event(crtc, event) },
        CommitEvent::Send => unsafe { k230_vo_send_event(crtc, event) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_both_base_slots_for_all_layer_types() {
        assert_eq!(
            base_registers(0, 0x100, 0x2000, 0x3000),
            Some([
                (0x104, 0x2000),
                (0x10c, 0x2000),
                (0x108, 0x3000),
                (0x110, 0x3000)
            ])
        );
        assert_eq!(
            base_registers(1, 0x100, 0x2000, 0x3000),
            Some([
                (0x10c, 0x2000),
                (0x114, 0x2000),
                (0x110, 0x3000),
                (0x118, 0x3000)
            ])
        );
        assert_eq!(
            base_registers(2, 0x100, 0x2000, 0x3000),
            Some([
                (0x108, 0x2000),
                (0x10c, 0x2000),
                (0x110, 0x2000),
                (0x114, 0x2000)
            ])
        );
        assert_eq!(base_registers(2, 0, u64::from(u32::MAX) + 1, 0), None);
        assert_eq!(base_registers(3, 0, 1, 2), None);
    }

    #[test]
    fn reports_vblank_only_for_subscribed_vsync_and_masks_irq_bits() {
        assert_eq!(irq(0x87, true, 500), (7, Vblank::InFrontPorch(500)));
        assert_eq!(irq(1, true, 0), (1, Vblank::AtFrameStart));
        assert_eq!(irq(1, false, 500), (1, Vblank::None));
        assert_eq!(irq(4, true, 500), (4, Vblank::None));
        assert_eq!(irq(0x80, true, 500), (0, Vblank::None));
    }

    #[test]
    fn calculates_aml020t_front_porch_and_rejects_invalid_timing() {
        assert_eq!(k230_vo_vfp_delay_ns(12375, 600, 413, 25), 18_812_121);
        assert_eq!(k230_vo_vfp_delay_ns(0, 600, 413, 25), 0);
        assert_eq!(k230_vo_vfp_delay_ns(12375, 600, 413, 414), 0);
    }

    #[test]
    fn event_is_armed_only_when_vblank_reference_was_acquired() {
        assert_eq!(event_delivery(false, || panic!()), CommitEvent::None);
        assert_eq!(event_delivery(true, || 0), CommitEvent::Arm);
        assert_eq!(event_delivery(true, || -22), CommitEvent::Send);
    }
}
