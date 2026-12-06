// SPDX-License-Identifier: GPL-2.0-only
#include <linux/delay.h>
#include <linux/dma-mapping.h>
#include <linux/slab.h>

#include "../../dma/virt-dma.h"
#include "k230-sdma-linux.h"

#define SDMA_CHANNELS	4
#define SDMA_DDR_END	0x80000000ULL

struct k230_sdma_node {
	__le32 word[6];
};
static_assert(sizeof(struct k230_sdma_node) == 24);

extern int k230_sdma_rust_prepare(struct k230_sdma_node *out, u64 src, u64 dst,
				 u64 len);
extern void k230_sdma_rust_submit(void __iomem *base, u32 chan,
				  struct k230_sdma_node *cpu, u32 dma,
				  const struct k230_sdma_node *node);
extern int k230_sdma_rust_irq(void __iomem *base, u32 chan);
extern void k230_sdma_rust_stop(void __iomem *base, u32 chan);
extern void k230_sdma_rust_retire(void __iomem *base, u32 chan);

struct k230_sdma_desc {
	struct virt_dma_desc vd;
	struct k230_sdma_node node;
};

struct k230_sdma_chan {
	struct virt_dma_chan vc;
	struct k230_sdma *sdma;
	struct k230_sdma_node *llt;
	dma_addr_t llt_dma;
	struct virt_dma_desc *active;
	unsigned int id;
};

struct k230_sdma {
	struct dma_device dma;
	struct k230_sdma_chan channels[SDMA_CHANNELS];
	void __iomem *base;
	spinlock_t *regs_lock;
};

static struct k230_sdma_chan *to_sdma_chan(struct dma_chan *chan)
{
	return container_of(chan, struct k230_sdma_chan, vc.chan);
}

static void k230_sdma_desc_free(struct virt_dma_desc *vd)
{
	kfree(container_of(vd, struct k230_sdma_desc, vd));
}

static struct dma_async_tx_descriptor *
k230_sdma_prep_memcpy(struct dma_chan *chan, dma_addr_t dst, dma_addr_t src,
		      size_t len, unsigned long flags)
{
	struct k230_sdma_chan *channel = to_sdma_chan(chan);
	struct k230_sdma_desc *desc;

	desc = kzalloc(sizeof(*desc), GFP_NOWAIT);
	if (!desc)
		return NULL;
	if (k230_sdma_rust_prepare(&desc->node, src, dst, len)) {
		kfree(desc);
		return NULL;
	}
	return vchan_tx_prep(&channel->vc, &desc->vd, flags);
}

static void k230_sdma_start_queued(struct k230_sdma_chan *channel)
{
	struct k230_sdma *sdma = channel->sdma;
	struct virt_dma_desc *vd;
	struct k230_sdma_desc *desc;

	lockdep_assert_held(&channel->vc.lock);
	if (channel->active)
		return;
	vd = vchan_next_desc(&channel->vc);
	if (!vd)
		return;

	desc = container_of(vd, struct k230_sdma_desc, vd);
	channel->active = vd;
	spin_lock(sdma->regs_lock);
	k230_sdma_rust_submit(sdma->base, channel->id, channel->llt,
			       lower_32_bits(channel->llt_dma), &desc->node);
	spin_unlock(sdma->regs_lock);
}

static void k230_sdma_issue_pending(struct dma_chan *chan)
{
	struct k230_sdma_chan *channel = to_sdma_chan(chan);
	unsigned long flags;

	spin_lock_irqsave(&channel->vc.lock, flags);
	if (vchan_issue_pending(&channel->vc))
		k230_sdma_start_queued(channel);
	spin_unlock_irqrestore(&channel->vc.lock, flags);
}

irqreturn_t k230_sdma_interrupt(struct k230_sdma *sdma)
{
	irqreturn_t handled = IRQ_NONE;
	unsigned int i;

	for (i = 0; i < SDMA_CHANNELS; i++) {
		struct k230_sdma_chan *channel = &sdma->channels[i];
		struct virt_dma_desc *vd;
		int event;

		spin_lock(&channel->vc.lock);
		event = k230_sdma_rust_irq(sdma->base, i);
		if (event)
			handled = IRQ_HANDLED;
		vd = channel->active;
		if (event == 2 && vd) {
			channel->active = NULL;
			spin_lock(sdma->regs_lock);
			k230_sdma_rust_retire(sdma->base, i);
			spin_unlock(sdma->regs_lock);
			list_del(&vd->node);
			vchan_cookie_complete(vd);
			k230_sdma_start_queued(channel);
		}
		spin_unlock(&channel->vc.lock);
	}
	return handled;
}

static int k230_sdma_terminate(struct dma_chan *chan)
{
	struct k230_sdma_chan *channel = to_sdma_chan(chan);
	struct k230_sdma *sdma = channel->sdma;
	unsigned long flags;
	LIST_HEAD(discard);

	spin_lock_irqsave(&channel->vc.lock, flags);
	if (channel->active) {
		spin_lock(sdma->regs_lock);
		k230_sdma_rust_stop(sdma->base, channel->id);
		spin_unlock(sdma->regs_lock);
		/* The final bus transaction can finish after STOP. */
		udelay(1000);
		spin_lock(sdma->regs_lock);
		k230_sdma_rust_retire(sdma->base, channel->id);
		spin_unlock(sdma->regs_lock);
		channel->active = NULL;
	}
	vchan_get_all_descriptors(&channel->vc, &discard);
	spin_unlock_irqrestore(&channel->vc.lock, flags);
	vchan_dma_desc_free_list(&channel->vc, &discard);
	return 0;
}

static void k230_sdma_synchronize(struct dma_chan *chan)
{
	vchan_synchronize(&to_sdma_chan(chan)->vc);
}

static void k230_sdma_free_resources(struct dma_chan *chan)
{
	k230_sdma_terminate(chan);
	k230_sdma_synchronize(chan);
	vchan_free_chan_resources(&to_sdma_chan(chan)->vc);
}

struct k230_sdma *k230_sdma_create(struct device *dev, void __iomem *base,
				  spinlock_t *regs_lock)
{
	struct k230_sdma *sdma;
	unsigned int i;

	sdma = devm_kzalloc(dev, sizeof(*sdma), GFP_KERNEL);
	if (!sdma)
		return ERR_PTR(-ENOMEM);
	sdma->base = base;
	sdma->regs_lock = regs_lock;
	sdma->dma.dev = dev;

	for (i = 0; i < SDMA_CHANNELS; i++) {
		struct k230_sdma_chan *channel = &sdma->channels[i];

		channel->id = i;
		channel->sdma = sdma;
		channel->llt = dmam_alloc_coherent(dev, sizeof(*channel->llt),
						   &channel->llt_dma, GFP_KERNEL);
		if (!channel->llt)
			return ERR_PTR(-ENOMEM);
		if (!IS_ALIGNED(channel->llt_dma, 8) ||
		    channel->llt_dma > SDMA_DDR_END - sizeof(*channel->llt))
			return ERR_PTR(-ERANGE);
	}

	INIT_LIST_HEAD(&sdma->dma.channels);
	dma_cap_set(DMA_MEMCPY, sdma->dma.cap_mask);
	sdma->dma.directions = BIT(DMA_MEM_TO_MEM);
	sdma->dma.residue_granularity = DMA_RESIDUE_GRANULARITY_DESCRIPTOR;
	sdma->dma.device_prep_dma_memcpy = k230_sdma_prep_memcpy;
	sdma->dma.device_issue_pending = k230_sdma_issue_pending;
	sdma->dma.device_tx_status = dma_cookie_status;
	sdma->dma.device_terminate_all = k230_sdma_terminate;
	sdma->dma.device_synchronize = k230_sdma_synchronize;
	sdma->dma.device_free_chan_resources = k230_sdma_free_resources;
	for (i = 0; i < SDMA_CHANNELS; i++) {
		struct virt_dma_chan *vc = &sdma->channels[i].vc;

		vc->desc_free = k230_sdma_desc_free;
		vchan_init(vc, &sdma->dma);
	}
	return sdma;
}

int k230_sdma_register(struct k230_sdma *sdma)
{
	int ret = dma_async_device_register(&sdma->dma);

	if (!ret)
		dev_info(sdma->dma.dev, "K230 Rust SDMA memcpy and IRQ active (4 channels)\n");
	return ret;
}

void k230_sdma_unregister(struct k230_sdma *sdma)
{
	unsigned int i;

	dma_async_device_unregister(&sdma->dma);
	for (i = 0; i < SDMA_CHANNELS; i++)
		k230_sdma_free_resources(&sdma->channels[i].vc.chan);
}
