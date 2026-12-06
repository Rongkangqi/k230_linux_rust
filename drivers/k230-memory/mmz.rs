// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

use core::{ffi::c_void, mem::size_of, ptr};

const EINVAL: i32 = -22;
const ENOMEM: i32 = -12;

#[repr(C)]
pub struct Info {
    user_virt: *mut c_void,
    kernel_virt: *mut c_void,
    dma: usize,
    length: usize,
}

pub struct Allocation {
    next: *mut Allocation,
    cpu: *mut c_void,
    dma: usize,
    length: usize,
    mapped_length: usize,
    vmas: usize,
    linked: bool,
}

// All entry points are called with the same Linux mutex held. The C VM
// callbacks keep one pin for each VMA; the fd owns the linked-list membership.
#[cfg_attr(test, allow(dead_code))]
extern "C" {
    fn k230_mmz_metadata_alloc(size: usize) -> *mut c_void;
    fn k230_mmz_metadata_free(node: *mut c_void);
    fn k230_mmz_dma_alloc(size: usize, dma: *mut usize) -> *mut c_void;
    fn k230_mmz_dma_free(size: usize, cpu: *mut c_void, dma: usize);
    fn k230_mmz_cache_flush(dma: usize, size: usize);
}

fn contains(base: usize, length: usize, addr: usize, size: usize) -> bool {
    match (base.checked_add(length), addr.checked_add(size)) {
        (Some(limit), Some(end)) => addr >= base && end <= limit,
        _ => false,
    }
}

fn rounded_length(length: usize, page_size: usize) -> Option<usize> {
    if length == 0 || !page_size.is_power_of_two() {
        return None;
    }
    let mask = page_size - 1;
    length.checked_add(mask).map(|rounded| rounded & !mask)
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_alloc(
    head: *mut *mut Allocation,
    info: *mut Info,
    page_size: usize,
) -> i32 {
    let length = (*info).length;
    let Some(mapped_length) = rounded_length(length, page_size) else {
        return EINVAL;
    };
    let node = k230_mmz_metadata_alloc(size_of::<Allocation>()).cast::<Allocation>();
    if node.is_null() {
        return ENOMEM;
    }
    let mut dma = 0;
    let cpu = k230_mmz_dma_alloc(length, &mut dma);
    if cpu.is_null() {
        k230_mmz_metadata_free(node.cast());
        return ENOMEM;
    }
    node.write(Allocation {
        next: *head,
        cpu,
        dma,
        length,
        mapped_length,
        vmas: 0,
        linked: true,
    });
    *head = node;
    (*info).dma = dma;
    (*info).kernel_virt = cpu;
    0
}

#[cfg(not(test))]
unsafe fn release_unreferenced(node: *mut Allocation) {
    if !(*node).linked && (*node).vmas == 0 {
        k230_mmz_dma_free((*node).length, (*node).cpu, (*node).dma);
        k230_mmz_metadata_free(node.cast());
    }
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_free(
    mut link: *mut *mut Allocation,
    dma: usize,
    length: usize,
) -> i32 {
    while !(*link).is_null() {
        let node = *link;
        if (*node).dma == dma && (*node).length == length {
            *link = (*node).next;
            (*node).linked = false;
            release_unreferenced(node);
            return 0;
        }
        link = ptr::addr_of_mut!((*node).next);
    }
    EINVAL
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_free_all(head: *mut *mut Allocation) {
    let mut node = *head;
    *head = ptr::null_mut();
    while !node.is_null() {
        let next = (*node).next;
        (*node).linked = false;
        release_unreferenced(node);
        node = next;
    }
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_find_mapping(
    mut node: *mut Allocation,
    dma: usize,
    size: usize,
) -> *mut Allocation {
    while !node.is_null() {
        if contains((*node).dma, (*node).mapped_length, dma, size) {
            return node;
        }
        node = (*node).next;
    }
    ptr::null_mut()
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_pin(node: *mut Allocation) {
    (*node).vmas += 1;
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_unpin(node: *mut Allocation) {
    (*node).vmas -= 1;
    release_unreferenced(node);
}

#[cfg(not(test))]
#[no_mangle]
pub unsafe extern "C" fn k230_mmz_rust_sync(
    mut node: *mut Allocation,
    dma: usize,
    size: usize,
) -> i32 {
    if size == 0 {
        return 0;
    }
    while !node.is_null() {
        if contains((*node).dma, (*node).length, dma, size) {
            k230_mmz_cache_flush(dma, size);
            return 0;
        }
        node = (*node).next;
    }
    EINVAL
}

#[cfg(test)]
mod tests {
    use super::{contains, rounded_length};

    #[test]
    fn allocation_rounds_only_mapping_extent() {
        assert_eq!(rounded_length(4097, 4096), Some(8192));
        assert_eq!(rounded_length(4096, 4096), Some(4096));
        assert_eq!(rounded_length(0, 4096), None);
        assert_eq!(rounded_length(usize::MAX, 4096), None);
    }

    #[test]
    fn cache_sync_requires_entire_owned_range() {
        assert!(contains(4096, 4097, 8192, 1));
        assert!(!contains(4096, 4097, 8192, 2));
        assert!(!contains(4096, 4097, 4095, 1));
        assert!(!contains(4096, 4097, usize::MAX, 16));
        assert!(!contains(usize::MAX, 2, usize::MAX, 1));
    }
}
