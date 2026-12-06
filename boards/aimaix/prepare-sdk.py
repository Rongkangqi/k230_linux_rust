#!/usr/bin/env python3
"""Create a separate Buildroot and U-Boot configuration for this board."""
import difflib
import re
import shutil
import subprocess
import sys
from pathlib import Path

sdk = Path(sys.argv[1]).resolve(strict=True)
panel_file = Path(sys.argv[2])
overlay = sdk / "buildroot-overlay"
board = "k230_canmv_dongshanpi_lpddr4"

panel = panel_file.read_text()
raw = panel.split("const k_u8 init_cmds[] = {", 1)[1].split("};", 1)[0]
raw = re.sub(r"//[^\n]*|/\*.*?\*/", "", raw, flags=re.S)
commands = bytes(int(x, 16) for x in re.findall(r"0x([0-9a-fA-F]{2})\b", raw))
sequence = []
offset = 0
while offset < len(commands):
    kind, delay, size = commands[offset:offset+3]
    if kind not in (0x05, 0x15, 0x39) or not size or offset + 3 + size > len(commands):
        raise ValueError(f"invalid DCS packet at {offset}")
    sequence.append(commands[offset:offset+3+size].hex(" "))
    offset += 3 + size
if not sequence or sequence[-1] != "05 14 01 29":
    raise ValueError("unexpected AML020T command sequence")

vendor_notice = panel[:panel.index("#include")].strip()
packets = "\n".join("\t\t" + command for command in sequence)
dts = f"""// SPDX-License-Identifier: GPL-2.0 OR MIT
{vendor_notice}

#include "k230-canmv-dongshanpi.dts"

/ {{
	model = "DongshanPi K230 LPDDR4 with AML020T";
	aliases {{
		i2c0 = &i2c0;
		i2c1 = &i2c1;
		i2c3 = &i2c3;
		i2c4 = &i2c4;
	}};
}};

&mmc_sd0 {{ non-removable; }};

&lcd {{
	compatible = "canaan,k230-aml020t", "canaan,universal";
	panel-dsi-lane = <2>;
	canaan,lane-rate-mbps = <480>;
	canaan,esc-clock-mhz = <10>;
	panel-init-sequence = [
{packets}
	];
	display-timings {{
		timing-0 {{
			clock-frequency = <12375000>;
			hactive = <480>;
			vactive = <360>;
			hfront-porch = <80>;
			hback-porch = <20>;
			hsync-len = <20>;
			vfront-porch = <25>;
			vback-porch = <20>;
			vsync-len = <8>;
		}};
	}};
}};
"""

# J1 CAM_RST is routed through an unpopulated R7. PWDN is wired directly.
# The module supplies its own 24 MHz clock.
dts += """
&i2c0 {
	compatible = "canaan,k230-i2c-rust", "snps,designware-i2c";
	status = "okay";
	clock-frequency = <100000>;
	pinctrl-names = "default";
	pinctrl-0 = <&aimaix_cam_scl &aimaix_cam_sda>;
};

&mipi0 {
	status = "okay";
	id = <0>;
	reg = <0x0 0x90009800 0x0 0x800>;
	interrupts = <115 IRQ_TYPE_LEVEL_HIGH>;
	resets = <&sysctl_reset K230_RESET_CSI0_REG_OFFSET K230_RESET_CSI0_TYPE
		  K230_RESET_CSI0_DONE_BIT K230_RESET_CSI0_ASSERT_BIT>,
		 <&sysctl_reset K230_RESET_M0_REG_OFFSET K230_RESET_M0_TYPE
		  K230_RESET_M0_DONE_BIT K230_RESET_M0_ASSERT_BIT>;
	/delete-property/ reset-gpios;
	pinctrl-names = "default";
	pinctrl-0 = <&aimaix_cam_pwdn>;
	/* This module responds when the carrier drives GPIO11 high. */
	powerdown-gpios = <&gpio0_ports 11 GPIO_ACTIVE_LOW>;
};

&v4l2isp {
	dev0-sensor-name = "gc2093";
	dev0-sensor-mode = <0>;
	dev0-sensor-i2c-bus = <0>;
	dev0-sensor-mclk-id = <0>;
	dev0-sensor-use-chip-clk = <0>;
};

&iomux {
	aimaix_cam_scl: aimaix-cam-scl {
		pins = K230_IO48;
		function = K230_IO48_I2C0_SCL;
		bias-pull-up;
		input-enable;
	};
	aimaix_cam_sda: aimaix-cam-sda {
		pins = K230_IO49;
		function = K230_IO49_I2C0_SDA;
		bias-pull-up;
		input-enable;
	};
	aimaix_cam_pwdn: aimaix-cam-pwdn {
		pins = K230_IO11;
		function = K230_IO11_GPIO11;
	};
};
"""

path = "arch/riscv/boot/dts/canaan/k230-canmv-dongshanpi-lpddr4.dts"

def new_kernel_file(path, contents):
    header = f"diff --git a/{path} b/{path}\nnew file mode 100644\n"
    return header + "".join(difflib.unified_diff(
        [], contents.splitlines(keepends=True), "/dev/null", f"b/{path}"
    ))


kernel_patches = overlay / "linux"
(kernel_patches / "0060-dongshanpi-lpddr4-gc2093-aml020t.patch").write_text(
    new_kernel_file(path, dts)
)
shutil.copyfile(Path(__file__).with_name("0061-canaan-dsi-panel-clock.patch"),
                kernel_patches / "0061-canaan-dsi-panel-clock.patch")
shutil.copyfile(Path(__file__).with_name("0063-k230-rust-i2c0.patch"),
                kernel_patches / "0063-k230-rust-i2c0.patch")

driver = Path(__file__).resolve().parents[2] / "drivers/k230-i2c0"
rust_sources = (
    ("k230-i2c-engine.rs", driver / "engine.rs"),
    ("k230-i2c-rust.rs", driver / "kernel.rs"),
    ("k230-i2c-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0064-k230-rust-i2c0-source.patch").write_text("".join(
    new_kernel_file(f"drivers/i2c/busses/{name}", source.read_text(encoding="utf-8"))
    for name, source in rust_sources
))

shutil.copyfile(Path(__file__).with_name("0066-aml020t-rust-drm.patch"),
                kernel_patches / "0066-aml020t-rust-drm.patch")
display = driver.parent / "k230-display"
drm_sources = (
    ("panel/k230-aml020t-rust.rs", display / "aml020t.rs"),
    ("canaan/k230-dsi-rust.rs", display / "dsi.rs"),
    ("panel/k230-media-rust.lds", driver / "kernel.lds"),
    ("canaan/k230-media-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0067-aml020t-rust-drm-source.patch").write_text("".join(
    new_kernel_file(f"drivers/gpu/drm/{name}", source.read_text(encoding="utf-8"))
    for name, source in drm_sources
))

shutil.copyfile(Path(__file__).with_name("0069-drm-vo-rust-scanout.patch"),
                kernel_patches / "0069-drm-vo-rust-scanout.patch")
vo = driver.parent / "k230-vo" / "scanout.rs"
(kernel_patches / "0070-drm-vo-rust-source.patch").write_text(
    new_kernel_file("drivers/gpu/drm/canaan/k230-vo-rust.rs", vo.read_text(encoding="utf-8"))
)

shutil.copyfile(Path(__file__).with_name("0071-k230-ai2d-rust.patch"),
                kernel_patches / "0071-k230-ai2d-rust.patch")
inference = driver.parent / "k230-inference"
ai2d_sources = (
    ("k230-ai-irq.rs", inference / "completion.rs"),
    ("ai2d/k230-ai2d-rust.rs", inference / "ai2d.rs"),
    ("ai2d/k230-ai2d-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0072-k230-ai2d-rust-source.patch").write_text("".join(
    new_kernel_file(f"drivers/misc/canaan/{name}", source.read_text(encoding="utf-8"))
    for name, source in ai2d_sources
))
shutil.copyfile(Path(__file__).with_name("0073-k230-gnne-rust.patch"),
                kernel_patches / "0073-k230-gnne-rust.patch")
gnne_sources = (
    ("k230-gnne-rust.rs", inference / "gnne.rs"),
    ("k230-gnne-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0074-k230-gnne-rust-source.patch").write_text("".join(
    new_kernel_file(f"drivers/misc/canaan/gnne/{name}", source.read_text(encoding="utf-8"))
    for name, source in gnne_sources
))

shutil.copyfile(Path(__file__).with_name("0075-k230-mmz-rust.patch"),
                kernel_patches / "0075-k230-mmz-rust.patch")
memory = driver.parent / "k230-memory"
mmz_sources = (
    ("k230-mmz-rust.rs", memory / "mmz.rs"),
    ("k230-mmz-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0076-k230-mmz-rust-source.patch").write_text("".join(
    new_kernel_file(f"drivers/misc/canaan/mmz/{name}", source.read_text(encoding="utf-8"))
    for name, source in mmz_sources
))
shutil.copyfile(Path(__file__).with_name("0078-k230-gdma-rust.patch"),
                kernel_patches / "0078-k230-gdma-rust.patch")
gdma_sources = (
    ("k230-gdma-rust.rs", memory / "gdma.rs"),
    ("k230-gdma-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0079-k230-gdma-rust-source.patch").write_text("".join(
    new_kernel_file(f"drivers/soc/canaan/{name}", source.read_text(encoding="utf-8"))
    for name, source in gdma_sources
))


shutil.copyfile(Path(__file__).with_name("0080-k230-pdma-rust.patch"),
                kernel_patches / "0080-k230-pdma-rust.patch")
pdma_sources = (
    ("k230-pdma-rust.rs", memory / "pdma.rs"),
    ("k230-pdma-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0081-k230-pdma-rust-source.patch").write_text("".join(
    new_kernel_file(f"drivers/dma/{name}", source.read_text(encoding="utf-8"))
    for name, source in pdma_sources
))


shutil.copyfile(Path(__file__).with_name("0082-k230-sdma-rust.patch"),
                kernel_patches / "0082-k230-sdma-rust.patch")
sdma_sources = (
    ("k230-sdma-rust.rs", memory / "sdma.rs"),
    ("k230-sdma-linux.c", memory / "sdma-linux.c"),
    ("k230-sdma-linux.h", memory / "sdma-linux.h"),
)
(kernel_patches / "0083-k230-sdma-rust-source.patch").write_text("".join(
    new_kernel_file(f"drivers/soc/canaan/{name}", source.read_text(encoding="utf-8"))
    for name, source in sdma_sources
))


shutil.copyfile(Path(__file__).with_name("0084-k230-i2s-codec-rust.patch"),
                kernel_patches / "0084-k230-i2s-codec-rust.patch")
audio = driver.parent / "k230-audio"
audio_sources = (
    ("dwc_canaan/k230-i2s-rust.rs", audio / "i2s.rs"),
    ("dwc_canaan/k230-audio-rust.lds", driver / "kernel.lds"),
    ("codecs/k230-codec-rust.rs", audio / "codec.rs"),
    ("codecs/k230-audio-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0085-k230-i2s-codec-rust-source.patch").write_text("".join(
    new_kernel_file(f"sound/soc/{name}", source.read_text(encoding="utf-8"))
    for name, source in audio_sources
))

shutil.copyfile(Path(__file__).with_name("0086-k230-pdm-adc-rust.patch"),
                kernel_patches / "0086-k230-pdm-adc-rust.patch")
capture_sources = (
    ("sound/soc/canaan/k230-pdm_hw-rust.rs", audio / "pdm-hw.rs"),
    ("sound/soc/canaan/k230-pdm-rust.rs", audio / "pdm.rs"),
    ("sound/soc/canaan/k230-audio-rust.lds", driver / "kernel.lds"),
    ("drivers/iio/adc/k230-adc-rust.rs", audio / "adc.rs"),
    ("drivers/iio/adc/k230-audio-rust.lds", driver / "kernel.lds"),
)
(kernel_patches / "0087-k230-pdm-adc-rust-source.patch").write_text("".join(
    new_kernel_file(name, source.read_text(encoding="utf-8"))
    for name, source in capture_sources
))


def patch_applied(patch):
    return subprocess.run(["git", "apply", "--reverse", "--check", str(patch)],
                          cwd=sdk, capture_output=True).returncode == 0


mmz_library_patch = Path(__file__).with_name("0077-mmz-lib-sync.patch")
if not patch_applied(mmz_library_patch):
    subprocess.run(["git", "apply", str(mmz_library_patch.resolve())], cwd=sdk, check=True)


legacy_sensor_patch = Path(__file__).with_name("0062-vvcam-gc2093-aimaix.patch")
rust_camera_patch = Path(__file__).with_name("0065-vvcam-rust-camera.patch")
vvcam_ownership_patch = Path(__file__).with_name("0068-vvcam-rust-buffer-ownership.patch")
if not patch_applied(vvcam_ownership_patch):
    if not patch_applied(rust_camera_patch):
        if not patch_applied(legacy_sensor_patch):
            subprocess.run(["git", "apply", str(legacy_sensor_patch.resolve())], cwd=sdk, check=True)
        subprocess.run(["git", "apply", str(rust_camera_patch.resolve())], cwd=sdk, check=True)
    subprocess.run(["git", "apply", str(vvcam_ownership_patch.resolve())], cwd=sdk, check=True)

camera = driver.parent / "k230-camera"
ownership = driver.parent / "k230-vvcam"
vvcam = overlay / "package/vvcam"
for src, dst in (
    (camera / "gc2093.rs", vvcam / "src/k230-gc2093.rs"),
    (camera / "csi.rs", vvcam / "mipi/k230-csi-rust.rs"),
    (driver / "kernel.lds", vvcam / "mipi/k230-rust.lds"),
    (ownership / "ownership.h", vvcam / "v4l2/common/k230-vvcam-ownership.h"),
    (ownership / "dma.rs", vvcam / "vb/k230-vvcam-dma.rs"),
    (ownership / "queue.rs", vvcam / "v4l2/isp/k230-vvcam-queue.rs"),
):
    shutil.copyfile(src, dst)

config = (overlay / "configs/k230_canmv_dongshanpi_defconfig").read_text()
config = config.replace('canaan/k230-canmv-dongshanpi "',
                        'canaan/k230-canmv-dongshanpi-lpddr4"')
config = config.replace('BR2_TARGET_UBOOT_BOARDNAME="k230_canmv_dongshanpi"',
                        f'BR2_TARGET_UBOOT_BOARDNAME="{board}"')
config += '\nBR2_TARGET_GENERIC_HOSTNAME="dongshanpi-lpddr4"\n'
(overlay / f"configs/{board}_defconfig").write_text(config)

uboot = overlay / "boot/uboot/u-boot-2022.10-overlay/configs"
original = (uboot / "k230_canmv_dongshanpi_defconfig").read_text()
uboot_config = uboot / f"{board}_defconfig"
uboot_contents = original + "\nCONFIG_CANMV_DONGSHANPI_LPDDR4_2667=y\n"
if not uboot_config.exists() or uboot_config.read_text() != uboot_contents:
    uboot_config.write_text(uboot_contents)
