#!/usr/bin/env bash
set -euo pipefail

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
sdk="$(realpath -m "${1:?usage: build-image.sh WSL_SDK_DIR [JOBS]}")"
jobs="${2:-$(nproc)}"
commit=7db6f7aa91dc922550f43fc3063317b25f10714e
conf=k230_canmv_dongshanpi_lpddr4_defconfig
panel_commit=af781f14b8b559eeec1a9821a485bd001a014a65
panel_sha=39498cd1215cd92c0cad1fc42a2ab204f38e5bdce9ddb2ed767064d6c8f3fb7e

case "$sdk" in
    /mnt/[a-z]/*|*" "*) echo "Use a Linux filesystem path without spaces for the SDK." >&2; exit 2 ;;
esac
[[ "$jobs" =~ ^[1-9][0-9]*$ ]] || { echo "JOBS must be positive." >&2; exit 2; }

cargo="$(command -v cargo || true)"
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
if [[ "$cargo" == /* && "$cargo" != /mnt/[a-z]/* && "$cargo" != *" "* ]]; then
    export PATH="$(dirname -- "$cargo"):$PATH"
else
    export PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null
target_libdir="$(rustc --target riscv64imac-unknown-none-elf --print target-libdir)"
compgen -G "$target_libdir/libcore-*.rlib" >/dev/null || {
    echo "Install the kernel Rust target: rustup target add riscv64imac-unknown-none-elf" >&2
    exit 2
}
export BR2_PRIMARY_SITE="${BR2_PRIMARY_SITE:-https://download.kendryte.com/k230/downloads/dl}"

if [[ ! -e "$sdk" ]]; then
    git init "$sdk"
    git -C "$sdk" remote add origin https://github.com/kendryte/k230_linux_sdk.git
    git -C "$sdk" fetch --depth=1 origin "$commit"
    git -C "$sdk" switch --detach FETCH_HEAD
fi
[[ -d "$sdk/.git" && "$(git -C "$sdk" rev-parse HEAD)" == "$commit" ]] || {
    echo "Use a dedicated Kendryte SDK checkout at $commit." >&2
    exit 2
}

mkdir -p "$sdk/dl"
panel="$sdk/dl/mipi_aml020t-$panel_commit.c"
if ! printf '%s  %s\n' "$panel_sha" "$panel" | sha256sum --check --status -; then
    download="$(mktemp "$panel.XXXXXX")"
    trap 'rm -f -- "$download"' EXIT
    curl --fail --silent --show-error --location --connect-timeout 10 --max-time 45 --retry 2 \
        "https://raw.githubusercontent.com/canmv-k230/mpp/$panel_commit/kernel/connector/src/panels/mipi_aml020t.c" \
        --output "$download"
    printf '%s  %s\n' "$panel_sha" "$download" | sha256sum --check -
    mv -- "$download" "$panel"
    trap - EXIT
fi
python3 "$repo/boards/aimaix/prepare-sdk.py" "$sdk" "$panel"

cd "$sdk"
make "$conf"
make -j"$jobs"
bash "$repo/scripts/build-app.sh" "$sdk"
make -j"$jobs"
images="$sdk/output/$conf/images"
target="$sdk/output/$conf/target"
if ! grep -aFq 'canaan,k230-i2c-rust' "$images/k230-canmv-dongshanpi-lpddr4.dtb" ||
   ! grep -Eq '[[:space:]]k230_i2c_rust_irq$' "$sdk/output/$conf/build"/linux-*/System.map; then
    echo "The built kernel or DTB lacks IRQ-driven Rust I2C0. Use a fresh SDK build or rebuild its kernel from the prepared patches." >&2
    exit 2
fi
if ! grep -aFq 'canaan,k230-aml020t' "$images/k230-canmv-dongshanpi-lpddr4.dtb" ||
   ! grep -Eq '[[:space:]]k230_dsi_aml020t_write$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_vo_finish_commit$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -aFq 'K230 CSI Rust PHY test-port' "$target/lib/modules/"*/updates/vvcam_mipi.ko ||
   ! grep -aFq 'K230 Rust VVCAM DMA registry active' "$target/lib/modules/"*/updates/vvcam_vb.ko ||
   ! grep -aFq 'K230 Rust ISP capture queue active' "$target/lib/modules/"*/updates/v4l2/isp/vvcam_isp_subdev.ko ||
   ! grep -aFq 'gc2093: Rust probe ok' "$target/usr/lib/libvvcam.so"; then
    echo "The built image lacks the Rust camera or display components. Rebuild the kernel and VVCAM from the prepared patches." >&2
    exit 2
fi
if ! grep -Eq '[[:space:]]k230_ai2d_rust_irq$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_gnne_rust_irq$' "$sdk/output/$conf/build"/linux-*/System.map; then
    echo "The built kernel lacks the Rust AI2D or GNNE completion path. Rebuild it from the prepared patches." >&2
    exit 2
fi
if ! grep -Eq '[[:space:]]k230_mmz_rust_sync$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_gdma_rust_submit$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_gdma_rust_irq$' "$sdk/output/$conf/build"/linux-*/System.map; then
    echo "The built kernel lacks Rust MMZ synchronization or GDMA submission. Rebuild it from the prepared patches." >&2
    exit 2
fi
if ! grep -Eq '[[:space:]]k230_pdma_rust_irq$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_sdma_rust_submit$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_sdma_rust_irq$' "$sdk/output/$conf/build"/linux-*/System.map; then
    echo "The built kernel lacks the Rust PDMA or SDMA path. Rebuild it from the prepared patches." >&2
    exit 2
fi
if ! grep -Eq '[[:space:]]k230_i2s_rust_trigger$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_codec_rust_prepare$' "$sdk/output/$conf/build"/linux-*/System.map; then
    echo "The built kernel lacks the Rust K230 I2S or codec path. Rebuild it from the prepared patches." >&2
    exit 2
fi
if ! grep -Eq '[[:space:]]k230_pdm_rust_configure$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_pdm_rust_word$' "$sdk/output/$conf/build"/linux-*/System.map ||
   ! grep -Eq '[[:space:]]k230_adc_rust_sample$' "$sdk/output/$conf/build"/linux-*/System.map; then
    echo "The built kernel lacks the Rust K230 PDM or SARADC path. Rebuild it from the prepared patches." >&2
    exit 2
fi
cd "$images"
sha256sum sysimage-sdcard.img sysimage-sdcard.img.gz > SHA256SUMS
printf 'Images: %s\n' "$images"
