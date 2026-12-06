// SPDX-License-Identifier: GPL-2.0-only
use core::sync::atomic::{AtomicU32, Ordering};

/// The vendor poll ABI has one pending bit per device. Consecutive IRQs
/// coalesce until poll consumes it. Registering the wait queue stays in C.
pub(crate) struct Completion(AtomicU32);

impl Completion {
    pub(crate) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    pub(crate) fn complete(&self, acknowledge: impl FnOnce()) {
        acknowledge();
        self.0.store(1, Ordering::Release);
    }

    pub(crate) fn take(&self) -> bool {
        self.0.swap(0, Ordering::AcqRel) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledges_before_publishing() {
        let irq = Completion::new();
        irq.complete(|| assert!(!irq.take()));
        assert!(irq.take());
        assert!(!irq.take());
    }

    #[test]
    fn multiple_irqs_coalesce_into_one_event() {
        let irq = Completion::new();
        irq.complete(|| {});
        irq.complete(|| {});
        assert!(irq.take());
        assert!(!irq.take());
    }
}
