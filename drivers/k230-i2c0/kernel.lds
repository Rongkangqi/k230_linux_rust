/* SPDX-License-Identifier: GPL-2.0-or-later */
SECTIONS
{
	.text : { *(.text .text.*) }
	.rodata : { *(.rodata .rodata.* .srodata .srodata.*) }
	.data : { *(.data .data.* .sdata .sdata.*) }
	.bss : { *(.bss .bss.* .sbss .sbss.*) }
}
