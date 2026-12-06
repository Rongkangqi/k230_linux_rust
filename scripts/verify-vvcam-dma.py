#!/usr/bin/env python3
"""Check allocate, map and retire using one private buffer on the K230 Linux board."""

import argparse
import errno
import fcntl
import mmap
import os
import struct
from contextlib import contextmanager


# Native K230 VVCAM ABI: unsigned long address and size, void *mapped, char name[32].
RECORD = struct.Struct("@LLP32s")


def request(number):
    return (3 << 30) | (RECORD.size << 16) | (ord("v") << 8) | number


@contextmanager
def open_dma(path):
    fd = os.open(path, os.O_RDWR)
    try:
        yield fd
    finally:
        os.close(fd)


def map_buffer(fd, address, length):
    return mmap.mmap(fd, length, flags=mmap.MAP_SHARED, offset=address)


def expect_rejected(fd, address, length):
    try:
        mapping = map_buffer(fd, address, length)
    except OSError as exc:
        if exc.errno == errno.EINVAL:
            return
        raise
    mapping.close()
    raise RuntimeError("VVCAM accepted a mapping outside the live allocation contract")


def verify(path):
    page = mmap.PAGESIZE
    allocation = bytearray(RECORD.pack(0, page, 0, b"rust-vvcam-check"))
    with open_dma(path) as fd, open_dma(path) as other:
        fcntl.ioctl(fd, request(1), allocation, True)
        address, actual, _, _ = RECORD.unpack(allocation)
        if not address or actual != page:
            raise RuntimeError("unexpected VVCAM allocation")
        with map_buffer(fd, address, page) as mapping:
            marker = b"vvcam lifetime check"
            mapping[:len(marker)] = marker
            expect_rejected(other, address, page)
            expect_rejected(fd, address, page * 2)
            fcntl.ioctl(fd, request(2), allocation, True)
            expect_rejected(fd, address, page)
            if mapping[:len(marker)] != marker:
                raise RuntimeError("a live VMA lost its buffer after FREE")
        print("VVCAM DMA OK: owner, bounds, retire, mapped lifetime")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--device", default="/dev/vvcam-vb")
    args = parser.parse_args()
    verify(args.device)


if __name__ == "__main__":
    main()
