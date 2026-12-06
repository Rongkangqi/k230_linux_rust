// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

use core::{
    ffi::{c_char, c_void},
    ptr::null_mut,
};

const EINVAL: i32 = -22;
const ENOMEM: i32 = -12;
const ENOENT: i32 = -2;

#[repr(C)]
pub struct Buffer {
    next: *mut Buffer,
    owner: *mut c_void,
    dma: u64,
    size: usize,
    backing: usize,
}

unsafe extern "C" {
    fn k230_dma_new(dev: *mut c_void, backing: usize, name: *const c_char) -> *mut Buffer;
    fn k230_dma_put(node: *mut Buffer);
}

fn page_aligned(size: usize, page: usize) -> Option<usize> {
    if size == 0 || !page.is_power_of_two() {
        return None;
    }
    size.checked_add(page - 1).map(|value| value & !(page - 1))
}

/// Linux holds the registry mutex. The returned record owns one reference.
#[no_mangle]
pub unsafe extern "C" fn k230_vvcam_dma_alloc(
    head: *mut *mut Buffer,
    dev: *mut c_void,
    owner: *mut c_void,
    size: usize,
    page: usize,
    name: *const c_char,
    address: *mut usize,
) -> i32 {
    let Some(backing) = page_aligned(size, page) else {
        return EINVAL;
    };
    let node = unsafe { k230_dma_new(dev, backing, name) };
    if node.is_null() {
        return ENOMEM;
    }
    unsafe {
        (*node).next = *head;
        (*node).owner = owner;
        (*node).size = size;
        *address = (*node).dma as usize;
        *head = node;
    }
    0
}

unsafe fn find(
    mut node: *mut Buffer,
    owner: *mut c_void,
    contains: impl Fn(&Buffer) -> bool,
) -> *mut Buffer {
    while let Some(record) = unsafe { node.as_ref() } {
        if record.owner == owner && contains(record) {
            return node;
        }
        node = record.next;
    }
    null_mut()
}

/// Match exactly the base of a caller-owned buffer; include its allocated page padding.
#[no_mangle]
pub unsafe extern "C" fn k230_vvcam_dma_mapping(
    head: *mut Buffer,
    owner: *mut c_void,
    address: u64,
    size: usize,
) -> *mut Buffer {
    unsafe {
        find(head, owner, |b| {
            size != 0 && b.dma == address && size <= b.backing
        })
    }
}

/// Check a cache maintenance range without adding client-controlled addresses.
#[no_mangle]
pub unsafe extern "C" fn k230_vvcam_dma_sync_range(
    head: *mut Buffer,
    owner: *mut c_void,
    address: u64,
    size: usize,
) -> *mut Buffer {
    unsafe {
        find(head, owner, |b| {
            size != 0
                && address.checked_sub(b.dma).is_some_and(|offset| {
                    (offset as usize)
                        .checked_add(size)
                        .is_some_and(|end| end <= b.size)
                })
        })
    }
}

unsafe fn detach(link: *mut *mut Buffer) -> *mut Buffer {
    let node = unsafe { *link };
    unsafe {
        *link = (*node).next;
        (*node).next = null_mut();
    }
    node
}

#[no_mangle]
pub unsafe extern "C" fn k230_vvcam_dma_free(
    mut link: *mut *mut Buffer,
    owner: *mut c_void,
    address: u64,
) -> i32 {
    while let Some(record) = unsafe { (*link).as_mut() } {
        if record.owner == owner && record.dma == address {
            unsafe { k230_dma_put(detach(link)) };
            return 0;
        }
        link = core::ptr::addr_of_mut!(record.next);
    }
    ENOENT
}

#[no_mangle]
pub unsafe extern "C" fn k230_vvcam_dma_free_all(mut link: *mut *mut Buffer, owner: *mut c_void) {
    while let Some(record) = unsafe { (*link).as_mut() } {
        if record.owner == owner {
            unsafe { k230_dma_put(detach(link)) };
        } else {
            link = core::ptr::addr_of_mut!(record.next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_backing_and_checks_overflow() {
        assert_eq!(page_aligned(4100, 4096), Some(8192));
        assert_eq!(page_aligned(0, 4096), None);
        assert_eq!(page_aligned(usize::MAX, 4096), None);
    }

    #[test]
    fn separates_mapping_extent_owner_and_logical_sync_extent() {
        let mut token = 1u8;
        let owner = core::ptr::addr_of_mut!(token).cast();
        let mut node = Buffer {
            next: null_mut(),
            owner,
            dma: 0x20000000,
            size: 4100,
            backing: 8192,
        };
        let head = core::ptr::addr_of_mut!(node);
        unsafe {
            assert_eq!(k230_vvcam_dma_mapping(head, owner, node.dma, 8192), head);
            assert!(k230_vvcam_dma_mapping(head, owner, node.dma + 4096, 4096).is_null());
            assert!(k230_vvcam_dma_mapping(head, null_mut(), node.dma, 4096).is_null());
            assert_eq!(
                k230_vvcam_dma_sync_range(head, owner, node.dma + 4096, 4),
                head
            );
            assert!(k230_vvcam_dma_sync_range(head, owner, node.dma + 4096, 5).is_null());
            assert!(k230_vvcam_dma_sync_range(head, owner, u64::MAX, 16).is_null());
        }
    }

    #[test]
    fn detaching_record_keeps_following_allocation() {
        let mut second = Buffer {
            next: null_mut(),
            owner: null_mut(),
            dma: 2,
            size: 1,
            backing: 1,
        };
        let mut first = Buffer {
            next: &mut second,
            owner: null_mut(),
            dma: 1,
            size: 1,
            backing: 1,
        };
        let mut head = core::ptr::addr_of_mut!(first);
        let retired = unsafe { detach(&mut head) };
        assert_eq!(retired, core::ptr::addr_of_mut!(first));
        assert_eq!(head, core::ptr::addr_of_mut!(second));
        assert!(first.next.is_null());
    }
}
