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
    fn k230_gnne_write64(regs: *mut c_void, offset: u32, value: u64);
}

fn acknowledge(write: impl FnOnce(u32, u64)) {
    // Keep the SDK's single 64-bit acknowledgment and its vendor mask.
    write(0x128, 0x0000_0004_0000_0004);
}

/// Called by the Linux IRQ handler with a powered, mapped GNNE register bank.
#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn k230_gnne_rust_irq(regs: *mut c_void) {
    IRQ.complete(|| acknowledge(|offset, value| unsafe { k230_gnne_write64(regs, offset, value) }));
}

#[no_mangle]
pub extern "C" fn k230_gnne_rust_take_irq() -> c_int {
    IRQ.take().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledges_before_poll_with_one_64_bit_access() {
        let irq = Completion::new();
        let mut writes = [(0, 0); 1];
        irq.complete(|| {
            acknowledge(|offset, value| writes[0] = (offset, value));
            assert!(!irq.take());
        });
        assert_eq!(writes, [(0x128, 0x0000_0004_0000_0004)]);
        assert!(irq.take());
        assert!(!irq.take());
    }
}
