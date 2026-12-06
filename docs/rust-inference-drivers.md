# 在 AIMaix 上移植 AI2D 和 KPU 的 Linux 驱动

本次在 DongshanPi K230 LPDDR4、AIMaix、GC2093 和 AML020T 上分两轮移植。第一轮替换 AI2D 的中断应答、完成通知和 DMA 导入地址校验，第二轮替换 KPU/GNNE 的内核中断应答与完成通知。运行库是 SDK 固定的 nncase 2.11.0，测试沿用镜像里的 YOLOv8n 320、640 模型和厂商 AI2D/KPU 用例。

## 1. 先画出两条路径

数据路径是一帧相机图像进入 AI2D，再由 KPU 推理。完成路径是两个硬件块分别向 PLIC 发中断，驱动应答后唤醒等待它的 nncase 进程。AI2D 在运行库的配置下做裁剪、缩放、填充或布局转换。KPU 执行运行库按照 `.kmodel` 调度的运算。纯相机探针只走 V4L2，离线推理跳过相机和显示，实时预览覆盖三段。

```text
数据   GC2093 → CSI / VVCAM / ISP → RGB 平面 → AI2D → KPU → 张量
显示   张量 → YOLOv8 Rust 后处理 → DRM/VO → DSI → AML020T
完成   AI2D(191) 或 GNNE(189) → PLIC → C908 → Linux IRQ → Rust → poll()
```

| Linux 设备 | DT MMIO 范围 | PLIC 硬件源 | Rust 代码 |
| --- | --- | --- | --- |
| `/dev/k230-ai2d` | `0x80400c00`，`0x400` 字节 | 191，高电平 | [ai2d.rs](../drivers/k230-inference/ai2d.rs) |
| `/dev/k230-gnne` | `0x80400000`，`0x800` 字节 | 189，高电平 | [gnne.rs](../drivers/k230-inference/gnne.rs) |

地址和触发类型来自固定内核的 `arch/riscv/boot/dts/canaan/k230.dtsi`。`/proc/interrupts` 左侧的 Linux IRQ 编号由 irqdomain 分配，复现时按 `PLIC 189`、`PLIC 191` 和设备名找。两个设备的 AI 时钟、AI 总线时钟和电源域由 Linux 的 clock、runtime PM 框架管理。Non-AI2D 属于现场可见的另一个设备和 IRQ 源。

## 2. 划清运行库和内核的职责

固定 SDK 的 `drivers/misc/canaan/ai2d/k230_ai2d.c` 提供 `poll`、`fasync` 和两个 DMA-BUF ioctl。`gnne/k230_gnne.c` 提供 `poll` 和 `fasync`。nncase 的 AI2D 参数生成、KPU 命令调度、模型格式以及 MMZ 内存和缓存同步仍随 SDK 运行库交付。用 `nm -ACu libnncase.rt_modules.k230.a` 可看到运行库相关对象对 `mmap` 和 `poll` 的引用。保留设备节点名、回调行为和 AI2D ioctl 编码后，同一应用和模型可以继续用原入口。

Rust 实现设备专属寄存器操作和 [共享的完成协议](../drivers/k230-inference/completion.rs)。Linux C 层负责 platform probe、时钟、MMIO 映射、DMA-BUF 引用、IRQ 注册和等待队列。`no_std` Rust 编译成 RISC-V ELF 对象，与这一层一起链接进 `vmlinux`。

1. AI2D IRQ 按 SDK 的顺序向偏移 `0xa0`、`0xa4`、`0xa8`、`0xac` 写 32 位值 `1, 0, 0, 0`。GNNE IRQ 向偏移 `0x128` 写一次 64 位值 `0x0000000400000004`。C 的 `iowrite32` 和 `writeq` 保留架构上的 MMIO 宽度及访问语义。
2. 硬件应答后，Rust 用 Release 写入完成位。C 唤醒等待队列并在已有异步订阅时发 `SIGIO`。`poll` 先注册等待队列，再用 AcqRel 交换取走完成位。一个完成位可以合并多个 IRQ，这与原 ABI 一致。该接口没有队列深度或 job ID。
3. Linux 退出设备驱动的 IRQ handler 后，由 PLIC 驱动完成 claim/complete 协议。AI2D/GNNE 的外设寄存器应答由各自的驱动负责。遗漏它可能使高电平源持续触发。Rust 对象只拿 C 层传入的 MMIO 指针，C 层在注册 IRQ 前完成映射和上电，并在断电和解除映射前等待 IRQ 注销。
4. AI2D DMA 导入由 Linux 取得 DMA-BUF、附着和映射。Rust 对映射提供的 `dma_addr_t` 和长度做溢出、32 位和 DDR 边界检查，复刻 SDK 的严格上界检查。这个地址经过 Linux DMA API，应用的虚拟指针不能当作总线地址。C 保留引用释放路径，失败时释放尚未加入导入列表的对象。

## 3. 构建与烧录三份镜像

固定 SDK 提交 `7db6f7aa91dc922550f43fc3063317b25f10714e`、Linux 6.6.36 `7d4e1f444f461dbe3833bd99a4640e7b6c2cd529`，板型 `k230_canmv_dongshanpi_lpddr4_defconfig`。建议在 WSL 的 Linux 文件系统中为各阶段使用独立的 SDK 目录，使 Buildroot 在首次解包内核时应用该阶段全部补丁。镜像生成路径是 `output/k230_canmv_dongshanpi_lpddr4_defconfig/images/sysimage-sdcard.img`。完整依赖和烧录准备见[应用上板教程](rust-yolov8-aimaix.md)。

```bash
rustup target add riscv64imac-unknown-none-elf riscv64gc-unknown-linux-gnu
for driver in ai2d gnne; do
    rustc --edition=2021 --test "drivers/k230-inference/$driver.rs" -o "/tmp/k230-$driver-test"
    "/tmp/k230-$driver-test"
done
bash scripts/build-image.sh /path/to/wsl-sdk-build 12
```

从下面的三个提交分别构建。在第一轮中，`System.map` 可找到 `k230_ai2d_rust_irq`，第二轮还可找到 `k230_gnne_rust_irq`。对已解包的内核用增量构建时，先按顺序应用该轮生成的补丁，再运行 `make linux-rebuild` 和 `make`，仅复制补丁到 overlay 不会重放补丁。测试镜像用 LYNX 从已进入 K230 下载模式的 USB 口写入 eMMC，每轮确认 LYNX 成功、板子回到 ADB，再开始验证。保留上一个通过验证的镜像便于回退。

本次从串口打断 U-Boot 自动启动后，在 `K230#` 执行 `reboot_to_upgrade`。Windows 上的 LYNX 服务凭据通过 PowerShell 的 `LYNX_MCP_TOKEN` 环境变量提供。第一条命令核对设备和文件，第二条才写 eMMC。使用现场 USB 端口与待测镜像路径替换示例值。

```powershell
.\scripts\flash-lynx.ps1 -Image 'C:\images\sysimage-sdcard.img' -Port 'USB 端口 2'
.\scripts\flash-lynx.ps1 -Image 'C:\images\sysimage-sdcard.img' -Port 'USB 端口 2' -Write
adb shell 'cat /proc/cmdline'
```

| 阶段 | 源码提交 | 本次镜像 SHA-256 |
| --- | --- | --- |
| 基线 | `11a9db204b25aa2db81bf47dff772f65810a4803` | `1408bf9017833d4d76711e5ceaa6614d4bcfbc9b7190872839d099b8fa4d0df4` |
| 第一轮，AI2D | `477cb73fc0451c635ad4b5f148fb284a199e52ea` | `67904d6170d058300f680ff33d887cb37db081b0d3f7afea3d6a7751431bf950` |
| 第二轮，AI2D + GNNE | `1d395bffb8fcdf668c617ffd190a276917ba92af` | `c1f680142405e2fc051a0fef842ef25fda25fa19b4a307fea53d0a921f532ae4` |

## 4. 固定输入对比与预览回归

先在基线采集。每次烧录后重复同样的命令。把持续预览进程结束后再做离线对照。板上 Python 需 3.11 或更新版本。若 ADB 通过 PTY 输出额外的回车，用 `tr -d` 归一化。

```bash
adb push scripts/verify-inference.py /tmp/verify-inference.py
adb shell 'python3 /tmp/verify-inference.py' | tr -d '\r' > baseline.tsv
# 烧录、重新上传脚本，再分别得到 ai2d.tsv 和 ai2d-gnne.tsv。
diff -u baseline.tsv ai2d.tsv
diff -u baseline.tsv ai2d-gnne.tsv
```

默认生成两种 640×360 RGB 平面图，`ramp` 逐像素变化，`tiles` 有不同的行列周期。本次还用了 SDK 的 `bus.jpg`，它在板上的模型目录中。把文件拉回主机，以 Pillow 9.5.0 BICUBIC 缩到 640×360，再依次写入 R、G、B 平面。`bus-640x360.rgb` 的 SHA-256 为 `b81a0ad1560dde3e18d4ec87f0eed0f208185d1b4327fdaaf5324031fc4c875f`。上传后，对三份镜像都用 `--scene /tmp/bus-640x360.rgb`。

```bash
adb pull /root/app/object_detect_yolov8n/bus.jpg .
python3 - <<'PY'
from pathlib import Path
from PIL import Image
image = Image.open("bus.jpg").convert("RGB").resize((640, 360), Image.Resampling.BICUBIC)
Path("bus-640x360.rgb").write_bytes(b"".join(channel.tobytes() for channel in image.split()))
PY
adb push bus-640x360.rgb /tmp/bus-640x360.rgb
adb shell 'python3 /tmp/verify-inference.py --scene /tmp/bus-640x360.rgb' | tr -d '\r'
```

对每张图分别跑两款已有模型。320 输出 `84 × 2100`，共 705600 字节，640 输出 `84 × 8400`，共 2822400 字节。脚本同时记录图像、模型、原始 float32 张量和检测 CSV 的 SHA-256。[六组原始对照记录](verification/ai2d-kpu-baseline.tsv)可用于排查环节，两轮输出的这六行均与基线相同。

厂商用例单独对比 AI2D 的中间输出与参考模型输入，再对比 KPU 输出与参考数据。它使你能区分预处理失败和推理失败。摄像头回归检查 120 帧的真实采集和校验值，再运行 320 实时预览 900 帧以及 640 实时预览 60 帧，并抽查 320 预览期间 DRM 活动 framebuffer 的变化。

```bash
adb shell 'dmesg | grep -E "Rust (AI2D|GNNE) completion"; grep -E "PLIC (189|191) " /proc/interrupts'
adb shell 'cd /root/app/ai2d_kpu && sh ./run.sh'
adb push scripts/verify-inference-media.sh /tmp/verify-inference-media.sh
adb shell 'sh /tmp/verify-inference-media.sh'
```

### 2026-12-06 上板记录

| 验证项 | 第一轮 AI2D | 第二轮 AI2D + GNNE |
| --- | --- | --- |
| LYNX 写入 eMMC，重启到 Linux | 成功，根分区 `/dev/mmcblk0p2` | 成功，根分区 `/dev/mmcblk0p2` |
| IRQ 注册和离线用例计数变化 | AI2D 已启用 Rust。PLIC 191 增加 7，PLIC 189 增加 341 | 两块均启用 Rust。PLIC 191 增加 7，PLIC 189 增加 341 |
| 六组 YOLOv8n 输出 | 张量和检测 CSV 的 SHA-256 均匹配基线 | 张量和检测 CSV 的 SHA-256 均匹配基线 |
| SDK 中间张量及 KPU 输出的余弦相似度 | 1、1 | 1、1 |
| GC2093 读 ID、视频采集 | `0x7e → 0x2093`，120 帧，120 个不同校验值 | `0x7e → 0x2093`，120 帧，120 个不同校验值 |
| AML020T 和 YOLOv8n 实时预览 | `480x360`，320 提交 900 帧，640 提交 60 帧，framebuffer 57/58 交替 | `480x360`，320 提交 900 帧，640 提交 60 帧，framebuffer 57/58 交替 |

IRQ 增量对应六次固定输入和一次 SDK 用例。两轮离线记录去掉 PTY 回车后，均与基线 TSV 逐行一致。单元测试覆盖应答顺序、64 位写入参数、完成位消费与合并、AI2D DDR 地址溢出和边界。板上覆盖单路摄像头与单个推理进程。

如需定位差异，先对比模型和输入的哈希。若 AI2D/KPU 中间用例失败，先看对应 PLIC 计数是否在运行时增加，再对照相应 MMIO 应答和时钟状态。若固定输入通过但实时预览失败，先用 `camera-probe` 验证采集，再用 DRM `state` 和 DSI `modes` 验证提交与输出。DRM 状态验证了提交和硬件翻页路径，屏幕色彩与视觉观感可在板前另行检查。

参考 [K230 Linux SDK nncase 应用指南](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/nncase/nncase_doc.html) · [nncase v2.11.0](https://github.com/kendryte/nncase/releases/tag/v2.11.0)
