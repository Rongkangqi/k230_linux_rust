# 在 K230 上用 Rust 接管 MMZ 缓冲和 GDMA 传输

本次在 DongshanPi K230 LPDDR4、AIMaix、GC2093 和 AML020T 上分两轮重构。第一轮让 Rust 管理 `/dev/mmz` 的分配、所有权和缓存同步，第二轮迁移 GDMA 的描述符编码、提交和中断。两轮沿用 nncase 2.11.0、SDK 原来的模型，以及已验证的 AI2D、KPU、CSI、VO 和 DSI 路径。

## 1. 从 CPU 写入一块图像缓冲开始

CPU 用映射的虚拟地址写像素，GDMA 或 KPU 用 DMA 地址访问同一块 DDR。驱动通过 Linux DMA API 获得设备可用的地址，并保留 CPU 地址作为释放缓冲区的凭据。MMZ 在这个 SDK 里为用户进程提供连续缓冲区和 `mmap`，VVCAM 和 GEM 各有自己的缓冲区生命周期。

| 作用 | 实现 |
| --- | --- |
| 申请和释放 | Rust 管理每个打开文件的分配链表。C 调用 `dma_alloc_coherent` 和 `dma_free_coherent`。原 MMZ ioctl 编码、参数布局兼容 |
| 映射与生命周期 | C 做 Linux VMA 检查与 `remap_pfn_range`。Rust 查找本文件的缓冲区，记录每个 VMA 的引用，处理子映射和延迟释放 |
| 缓存同步 | 新 `MMZ_SYNC_CACHE` 传入 DMA 地址和长度。Rust 只接受当前文件持有的范围，再由 RISC-V 内核缓存接口清理并失效对应行 |
| nncase 兼容 | 原有 `libmmz` 函数签名和 KPU 运行时映射保留。重新链接的库在已登记的 MMZ 缓冲区走新 ioctl，旧内核或其他合法用户映射继续用原有用户态维护路径 |

分配请求保留原始长度供 ioctl 和同步校验。映射窗口按页取整，因此 4163 字节请求可以映射完整的最后一页。显式释放会移除文件的拥有权，仍有进程映射时保留 DDR，最后一个 VMA 关闭后再还给 Linux。释放使用驱动保存的 CPU 地址和 DMA 地址。`copy_to_user` 失败时也会回收刚注册的缓冲。

**缓存同步和总线发布是两个动作。** 该 SDK 允许 CPU 以可缓存方式访问 MMZ 映射。CPU 写入后，缓存行可能仍是脏的。同步使用 C908 上的 T-Head 缓存指令替代路径，把脏行写到内存并使缓存行失效。GDMA 的 `dma_wmb()` 排序一致性描述符的写入和后续启动操作。它不能代替对缓存映射的维护。调用者仍负责保证 CPU 和设备在约定时刻交接缓冲，等设备完成后再消费输出。

## 2. 跟踪 GDMA 的一笔旋转

`canaan,gdma` 从设备树得到 `0x80800000` MMIO、大小 `0x1000`、VPU 电源域和高电平 PLIC 140。Linux DRM 在旋转属性发生作用时调用原有 `canaan_gdma_rotate_sync`。普通 YOLOv8 预览通常走 VO 的原方向扫描，所以另用 DRM 的旋转请求覆盖 GDMA。

1. C 从 DRM fourcc 得到每个平面的像素宽度和子采样尺寸。AR24 有一个 32 位平面。NV12 有 Y 平面和交错 UV 平面。
2. Rust 分别检查源、目标的宽高和步长。旋转 90° 或 270° 会交换目标宽高。对两个方向各自计算每个平面的 DDR 范围，目标范围按旋转后的平面高度计算。
3. Rust 为每个平面填一条 24 字节小端 LLT。每条是 6 个 32 位字，依次为旋转和像素位宽等标志、源地址、宽高、两个步长、目标地址和下一节点地址。NV12 的 Y 节点指向 UV 节点，最后一个节点的 next 才为 0。
4. Rust 清 GDMA 的旧中断状态，调用 Linux DMA 写屏障，再写 LLT 基址 `0x14`，最后写 `0x10` 启动。Linux 负责串行化提交和等待 `completion`。
5. 硬件完成后，PLIC 把外部中断交给 C908。Rust 读取 `DMA_INT_STAT`（`0x08`），只对 GDMA 自己的状态位做 W1C，应答后仅 bit 18 触发任务完成。bit 17 是节点事件，bit 16 是暂停事件。超时路径停止并重启通道，等待当次 IRQ handler 退出后才放行下一次提交。

源码见 [MMZ Rust](../drivers/k230-memory/mmz.rs) · [GDMA Rust](../drivers/k230-memory/gdma.rs)。寄存器与中断位见 [K230 Technical Reference Manual 的 GDMA 章](https://kendryte-download.canaan-creative.com/developer/k230/HDK/K230%E7%A1%AC%E4%BB%B6%E6%96%87%E6%A1%A3/K230_Technical_Reference_Manual_V0.3.1_20241118.pdf#page=133)。

## 3. 分两轮构建和烧录

沿用 [AI2D/KPU 轮次的环境、测试输入和 LYNX 步骤](rust-inference-drivers.md)。固定 SDK `7db6f7aa91dc922550f43fc3063317b25f10714e`、固定 Linux 6.6.36 `7d4e1f444f461dbe3833bd99a4640e7b6c2cd529`，板型 `k230_canmv_dongshanpi_lpddr4_defconfig`。

```bash
for driver in mmz gdma; do
    rustc --edition=2021 --test "drivers/k230-memory/$driver.rs" -o "/tmp/k230-$driver"
    "/tmp/k230-$driver"
done
bash scripts/build-image.sh /path/to/wsl-sdk-build 12
```

为各个源码提交使用独立的 WSL SDK 目录，就能让 Buildroot 自动应用对应阶段的补丁。复用已解包的 SDK 时，第一轮除了 kernel `0075–0076`，还需要将 `0077` 应用到 SDK 的 `libmmz`、重新构建该库并重新链接 Rust YOLOv8。第二轮在第一轮基础上应用 kernel `0078–0079` 并重新打包。每轮取 `images/sysimage-sdcard.img`，用串口的 U-Boot `reboot_to_upgrade` 进入下载模式，再由 LYNX 写入 eMMC。

复现第一轮时，在该轮源码上应用仅修改构建脚本的 `82a1cd4`，例如在专用工作目录运行 `git cherry-pick -n 82a1cd49fb9277db1ac3265da1b355fd16ec1ebb`。Buildroot 复用输出目录时，公共 sysroot 可能保留旧的静态库。修正后的 `build-app.sh` 从 `per-package/libmmz` 的暂存目录取归档，Cargo 跟踪这一实际输入。两轮最终镜像都使用重新链接的 YOLOv8，原 SDK 用例保留原二进制作兼容性对照。

| 轮次 | 源码提交 | eMMC 镜像 SHA-256 |
| --- | --- | --- |
| 基线 | `d1b600887fd55425a037d8b5cb532622f808da9c` | `c1f680142405e2fc051a0fef842ef25fda25fa19b4a307fea53d0a921f532ae4` |
| 第一轮 MMZ | `5a7224c2170913f41e74885c9bc2967ca8a4ac0e` 加 `82a1cd4` 链接修正 | `89272fa3b7a1a741b69ecd029a4b04ec36537a8e770031dafc92c0b53ceb6ba5` |
| 第二轮 MMZ + GDMA | `82a1cd49fb9277db1ac3265da1b355fd16ec1ebb` | `0603c962ce95e182cb33e18f08a7542914c6fc8dd3317c87cf04105bea11a70c` |

## 4. 逐轮验证

用上篇的相同 `ramp`、`tiles` 和 `bus.jpg` RGB 输入，对 320、640 各跑一次。分阶段保存 `verify-inference.py --scene /tmp/bus-640x360.rgb` 的 TSV，比较模型、输入、原始输出张量和检测 CSV 的 SHA-256。对照表见[本次基线](verification/mmz-gdma-baseline.tsv)。

```bash
phase=baseline  # 每次开机后分别用 baseline、mmz、mmz-gdma
adb push scripts/verify-inference.py /tmp/verify-inference.py
adb push bus-640x360.rgb /tmp/bus-640x360.rgb
adb shell 'python3 /tmp/verify-inference.py --scene /tmp/bus-640x360.rgb' |
    tr -d '\r' > "$phase.tsv"
# 三次采集完成后执行以下对照。
diff -u baseline.tsv mmz.tsv
diff -u baseline.tsv mmz-gdma.tsv
```

下列命令在当前镜像的应用尚未占用 DRM 时执行。`verify-gdma.sh` 的默认 ID 来自本板的 `modetest -M canaan-drm -c -p`，若枚举不同，可依次传入连接器、CRTC、AR24 plane 和 NV12 plane 的对象 ID。

```bash
adb push scripts/verify-mmz.py /tmp/verify-mmz.py
adb shell 'python3 /tmp/verify-mmz.py'
adb shell 'cd /root/app/ai2d_kpu && sh ./run.sh'
adb push scripts/verify-gdma.sh /tmp/verify-gdma.sh
adb shell 'sh /tmp/verify-gdma.sh'
adb push scripts/verify-inference-media.sh /tmp/verify-inference-media.sh
adb shell 'sh /tmp/verify-inference-media.sh'
```

MMZ 用例检查 4163 字节分配、缓存同步、权限范围和映射未关闭时的延迟释放。GDMA 用例单独触发 AR24、NV12 的 90° 旋转并检查 PLIC 140 计数。最后用同一摄像头和显示屏跑预览。DRM 结果由板上的帧提交计数、活跃 CRTC 和 framebuffer 轮换观测。

第一轮重新烧录后，Linux 已从 eMMC 启动，USB 却未枚举 ADB。本次通过串口依次运行 `/etc/init.d/S41adb_mtp stop` 和 `/etc/init.d/S41adb_mtp start`，确认 UDC 回到 `configured` 后继续验证。

### 2026-12-06 上板记录

两轮均由 LYNX 写入 eMMC，Linux 从 `/dev/mmcblk0p2` 启动。两轮板上 `/usr/bin/k230-yolov8` 的 SHA-256 是 `e60c32929abfe7d0a1f88cab164d3b393b7ac5c3fcc67ca4e5fae0812c095331`，与重新链接后的构建产物一致。

| 验证项 | 第一轮 MMZ | 第二轮 MMZ + GDMA |
| --- | --- | --- |
| 内核启动日志 | Rust MMZ 已启用 | Rust MMZ 与 Rust GDMA 均已启用 |
| 4163 字节 MMZ 用例 | 分配、映射、缓存同步、按文件隔离与延迟释放通过 | 同一用例通过 |
| 3 组输入 × 2 款 YOLOv8n 模型 | 6 组原始张量和检测 CSV 的 SHA-256 与基线一致 | 6 组与基线一致 |
| SDK 原有 `ai2d_kpu.elf` | 中间张量和最终输出的余弦相似度均为 1 | 两项均为 1 |
| AR24、NV12 各一次 90° 旋转 | 原 GDMA 完成，PLIC 140 依次 `1 → 2 → 3` | Rust GDMA 完成，PLIC 140 依次 `1 → 2 → 3` |
| GC2093 | `0x7e → 0x2093`，120 帧，120 个不同校验值 | `0x7e → 0x2093`，120 帧，120 个不同校验值 |
| AML020T 实时预览 | 480×360，320 模型 900 帧，640 模型 60 帧，framebuffer 56/57 切换 | 480×360，320 模型 900 帧，640 模型 60 帧，framebuffer 56/57 切换 |

主机测试覆盖 MMZ 长度、页对齐和范围校验，以及 GDMA 的双平面 LLT 字节布局、目标边界、屏障和 IRQ 响应顺序。验证结束后在第二轮镜像上重新打开 320 实时预览，CRTC 为 active，framebuffer 57/58 持续切换。
