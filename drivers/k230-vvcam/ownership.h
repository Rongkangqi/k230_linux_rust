/* SPDX-License-Identifier: GPL-2.0-or-later */
#ifndef K230_VVCAM_OWNERSHIP_H
#define K230_VVCAM_OWNERSHIP_H

#include <linux/types.h>

#define K230_CAPTURE_SLOTS 32

struct k230_capture_queue {
	void *slots[K230_CAPTURE_SLOTS];
};

/* All operations are serialized by the ISP pad mutex. */
int k230_capture_insert(struct k230_capture_queue *queue, u32 index, void *buffer);
void *k230_capture_take(struct k230_capture_queue *queue, u32 index);
void k230_capture_clear(struct k230_capture_queue *queue);

struct k230_dma_buffer {
	struct k230_dma_buffer *next;
	void *owner;
	u64 dma;
	size_t size;
	size_t backing;
};

/* The VVCAM device mutex serializes registry access. */
int k230_vvcam_dma_alloc(struct k230_dma_buffer **head, void *dev, void *owner,
			size_t size, size_t page, const char *name, unsigned long *address);
struct k230_dma_buffer *k230_vvcam_dma_mapping(struct k230_dma_buffer *head,
			void *owner, u64 address, size_t size);
struct k230_dma_buffer *k230_vvcam_dma_sync_range(struct k230_dma_buffer *head,
			void *owner, u64 address, size_t size);
int k230_vvcam_dma_free(struct k230_dma_buffer **head, void *owner, u64 address);
void k230_vvcam_dma_free_all(struct k230_dma_buffer **head, void *owner);

/* Linux DMA and refcount callbacks used by the Rust registry. */
struct k230_dma_buffer *k230_dma_new(void *dev, size_t backing, const char *name);
void k230_dma_put(struct k230_dma_buffer *node);

#endif
