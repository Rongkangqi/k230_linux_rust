/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef K230_SDMA_LINUX_H
#define K230_SDMA_LINUX_H

#include <linux/interrupt.h>
#include <linux/spinlock.h>

struct device;
struct k230_sdma;

struct k230_sdma *k230_sdma_create(struct device *dev, void __iomem *base,
				  spinlock_t *regs_lock);
int k230_sdma_register(struct k230_sdma *sdma);
void k230_sdma_unregister(struct k230_sdma *sdma);
irqreturn_t k230_sdma_interrupt(struct k230_sdma *sdma);

#endif
