// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

use core::{ffi::c_void, ptr::null_mut};

const SLOTS: usize = 32;
const EINVAL: i32 = -22;
const EBUSY: i32 = -16;

#[repr(C)]
pub struct CaptureQueue {
    slots: [*mut c_void; SLOTS],
}

/// The C caller owns a live zero-initialized queue and holds the pad mutex.
#[no_mangle]
pub unsafe extern "C" fn k230_capture_insert(
    queue: *mut CaptureQueue,
    index: u32,
    buffer: *mut c_void,
) -> i32 {
    let queue = unsafe { &mut *queue };
    let Some(slot) = queue.slots.get_mut(index as usize) else {
        return EINVAL;
    };
    if buffer.is_null() {
        return EINVAL;
    }
    if !slot.is_null() {
        return EBUSY;
    }
    *slot = buffer;
    0
}

/// Moves one completed buffer out of the queue while holding the pad mutex.
#[no_mangle]
pub unsafe extern "C" fn k230_capture_take(queue: *mut CaptureQueue, index: u32) -> *mut c_void {
    let queue = unsafe { &mut *queue };
    queue
        .slots
        .get_mut(index as usize)
        .map_or(null_mut(), |slot| core::mem::replace(slot, null_mut()))
}

/// For stream-off/start failure. Videobuf2 still owns the individual buffers.
#[no_mangle]
pub unsafe extern "C" fn k230_capture_clear(queue: *mut CaptureQueue) {
    unsafe { &mut *queue }.slots.fill(null_mut());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_out_of_order_and_never_completes_a_slot_twice() {
        let mut q = CaptureQueue {
            slots: [null_mut(); SLOTS],
        };
        let mut a = 1u8;
        let mut b = 2u8;
        let a = core::ptr::addr_of_mut!(a).cast();
        let b = core::ptr::addr_of_mut!(b).cast();
        unsafe {
            assert_eq!(k230_capture_insert(&mut q, 0, a), 0);
            assert_eq!(k230_capture_insert(&mut q, 31, b), 0);
            assert_eq!(k230_capture_insert(&mut q, 0, b), EBUSY);
            assert_eq!(k230_capture_take(&mut q, 31), b);
            assert!(k230_capture_take(&mut q, 31).is_null());
            assert_eq!(k230_capture_take(&mut q, 0), a);
        }
    }

    #[test]
    fn rejects_invalid_indices_and_clears_for_restart() {
        let mut q = CaptureQueue {
            slots: [null_mut(); SLOTS],
        };
        let mut value = 1u8;
        let value = core::ptr::addr_of_mut!(value).cast();
        unsafe {
            assert_eq!(k230_capture_insert(&mut q, 32, value), EINVAL);
            assert_eq!(k230_capture_insert(&mut q, 1, value), 0);
            k230_capture_clear(&mut q);
            assert!(k230_capture_take(&mut q, 1).is_null());
            assert_eq!(k230_capture_insert(&mut q, 1, value), 0);
        }
    }
}
