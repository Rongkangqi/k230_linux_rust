#!/usr/bin/env bash
set -euo pipefail
sdk="$(realpath "${1:?Usage: build-app.sh SDK_DIR [CARGO_TARGET_DIR]}")"
repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
board=k230_canmv_dongshanpi_lpddr4_defconfig
out="$sdk/output/$board"
export CARGO_TARGET_DIR="${2:-"$out/rust-target"}"
# Buildroot's merged sysroot may retain the prior static archive after a
# per-package rebuild. Link the producer's staged archive in SDK builds.
if [[ -z "${K230_STAGING:-}" && -z "${K230_MMZ_ARCHIVE:-}" ]]; then
    for archive in "$out"/per-package/libmmz/host/*/sysroot/usr/lib/libmmz.a; do
        if [[ -f "$archive" ]]; then
            export K230_MMZ_ARCHIVE="$archive"
            break
        fi
    done
fi
export K230_STAGING="${K230_STAGING:-"$out/staging"}"
toolchain=/opt/toolchain/Xuantie-900-gcc-linux-6.6.0-glibc-x86_64-V3.0.2/bin
export K230_CXX="${K230_CXX:-"$toolchain/riscv64-unknown-linux-gnu-g++"}"
export CARGO_TARGET_RISCV64GC_UNKNOWN_LINUX_GNU_LINKER="${CARGO_TARGET_RISCV64GC_UNKNOWN_LINUX_GNU_LINKER:-"$toolchain/riscv64-unknown-linux-gnu-gcc"}"

cd "$repo/apps/yolov8"
cargo build --locked --offline --release --features board --target riscv64gc-unknown-linux-gnu
cargo build --locked --offline --release --target riscv64gc-unknown-linux-gnu \
    --manifest-path "$repo/labs/gc2093-probe/Cargo.toml"
overlay="$sdk/buildroot-overlay/board/canaan/k230-soc/rootfs_overlay/usr/bin"
install -Dm755 "$CARGO_TARGET_DIR/riscv64gc-unknown-linux-gnu/release/k230-yolov8" "$overlay/k230-yolov8"
install -Dm755 "$CARGO_TARGET_DIR/riscv64gc-unknown-linux-gnu/release/gc2093-probe" "$overlay/gc2093-probe"
