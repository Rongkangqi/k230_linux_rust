// SPDX-License-Identifier: GPL-2.0-only
#![no_std]

use core::ffi::c_int;
#[cfg(not(test))]
use core::ffi::c_void;

#[cfg_attr(test, path = "completion.rs")]
#[cfg_attr(not(test), path = "../k230-ai-irq.rs")]
mod completion;

use completion::Completion;

static IRQ: Completion = Completion::new();

#[cfg(not(test))]
extern "C" {
    fn k230_ai2d_write32(regs: *mut c_void, offset: u32, value: u32);
}

fn acknowledge(mut write: impl FnMut(u32, u32)) {
    // Keep the vendor hardware sequence, including the three zero writes.
    write(0xa0, 1);
    write(0xa4, 0);
    write(0xa8, 0);
    write(0xac, 0);
}

/// Called by the Linux IRQ handler while the AI2D register bank is mapped
/// and powered. The C accessor supplies Linux's ordered MMIO semantics.
#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_ai2d_rust_irq(regs: *mut c_void) {
    IRQ.complete(|| acknowledge(|offset, value| unsafe { k230_ai2d_write32(regs, offset, value) }));
}

#[no_mangle]
pub extern "C" fn k230_ai2d_rust_take_irq() -> c_int {
    IRQ.take().into()
}

#[no_mangle]
pub extern "C" fn k230_ai2d_rust_dma_in_ddr(addr: u64, size: u64, ddr_end: u64) -> c_int {
    if addr == 0 && size == 0 {
        return 1;
    }
    // The SDK's DDR-only predicate uses a strict upper bound on addr+size.
    let Some(end) = addr.checked_add(size) else {
        return 0;
    };
    (addr <= u64::from(u32::MAX) && end.wrapping_sub(1) <= u64::from(u32::MAX) && end < ddr_end)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledges_all_registers_in_order() {
        let mut writes = [(0, 0); 4];
        let mut index = 0;
        acknowledge(|offset, value| {
            writes[index] = (offset, value);
            index += 1;
        });
        assert_eq!(writes, [(0xa0, 1), (0xa4, 0), (0xa8, 0), (0xac, 0)]);
    }

    #[test]
    fn keeps_the_vendor_ddr_aperture() {
        const DDR_END: u64 = 0x8000_0000;
        let allowed = |addr, size| k230_ai2d_rust_dma_in_ddr(addr, size, DDR_END) != 0;
        assert!(allowed(0, 0));
        assert!(allowed(0x1000, 0x1000));
        assert!(allowed(DDR_END - 2, 1));
        assert!(!allowed(DDR_END - 1, 1));
        assert!(!allowed(DDR_END, 1));
        assert!(!allowed(0x1_0000_0000, 4096));
        assert!(!allowed(u64::MAX - 3, 8));
    }
}
