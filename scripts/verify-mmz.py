#!/usr/bin/env python3
"""Exercise the RV64 /dev/mmz ABI and cache sync on the K230."""
import errno
import fcntl
import mmap
import os
import struct


def command(direction, number, size):
    return direction << 30 | size << 16 | ord("g") << 8 | number


ALLOC = command(3, 1, 8)
FREE = command(3, 2, 8)
SYNC = command(1, 3, 16)
INFO = struct.Struct("<QQQQ")
RANGE = struct.Struct("<QQ")


def alloc(fd, size):
    info = bytearray(INFO.pack(0, 0, 0, size))
    fcntl.ioctl(fd, ALLOC, info)
    return info, INFO.unpack(info)[2]


def sync(fd, address, size):
    fcntl.ioctl(fd, SYNC, RANGE.pack(address, size))


def rejects(error, operation, *args):
    try:
        operation(*args)
    except OSError as exc:
        if exc.errno == error:
            return
        raise
    raise RuntimeError(f"{operation.__name__} unexpectedly accepted the request")


def main():
    size = mmap.PAGESIZE + 67
    with open("/dev/mmz", "r+b", buffering=0) as mmz, open(
        "/dev/mmz", "r+b", buffering=0
    ) as other:
        fd = mmz.fileno()
        rejects(errno.EINVAL, alloc, fd, 0)
        info, dma = alloc(fd, size)
        with mmap.mmap(fd, size, offset=dma) as mapped:
            pattern = bytes((offset * 17 + 3) & 255 for offset in range(size))
            mapped[:] = pattern
            sync(fd, dma + 3, size - 3)
            rejects(errno.EINVAL, sync, fd, dma, size + 1)
            rejects(errno.EINVAL, sync, other.fileno(), dma, size)
            rejects(errno.EPERM, mmap.mmap, other.fileno(), size, mmap.MAP_SHARED,
                    mmap.PROT_READ, mmap.ACCESS_DEFAULT, dma)

            # Keep the VMA while the file relinquishes ownership. The pages
            # remain pinned until its last mapping is closed.
            fcntl.ioctl(fd, FREE, info)
            rejects(errno.EINVAL, sync, fd, dma, size)
            rejects(errno.EINVAL, fcntl.ioctl, fd, FREE, info)
            fresh_info, fresh_dma = alloc(fd, size)
            try:
                if fresh_dma == dma or mapped[:] != pattern:
                    raise RuntimeError("MMZ reused pages still mapped by the CPU")
            finally:
                fcntl.ioctl(fd, FREE, fresh_info)

    print(f"MMZ allocation, mapping pins, cache sync and per-fd bounds passed ({size} bytes)")


if __name__ == "__main__":
    main()
