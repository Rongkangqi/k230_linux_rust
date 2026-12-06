# K230 VVCAM 缓冲与 DRM/VO 翻页的 Rust 迁移

两轮分别构建、烧录、测试。均使用 DongshanPi K230 LPDDR4 + AIMaix、GC2093（I²C0 地址 `0x7e`）和 AML020T（480×360）。WSL 工具链、固定 SDK 提交和 LYNX 配方见[构建教程](rust-yolov8-aimaix.md)，GC2093 和 AML020T 前一轮迁移见[媒体驱动记录](rust-media.md)。

## 第一轮 · VVCAM 采集队列和 DMA

- [采集队列 Rust 代码](../drivers/k230-vvcam/queue.rs)在 `vvcam_isp_subdev.ko` 中按 VB2 索引记录每个 pad 的待完成缓冲。完成可以乱序；一个槽位被取走后，重复回调无法再取。pad mutex 把缓冲交付与 STREAMOFF 串行化，停流清空 Rust 队列后，VB2 统一归还仍为 ACTIVE 的缓冲。驱动向 ISP 用户态 daemon 发送事件及等待确认时已经释放 pad 锁。
- [CMA Rust 管理](../drivers/k230-vvcam/dma.rs)在 `vvcam_vb.ko` 中维护每个设备的分配登记，按打开的文件、DMA 地址、分配及页对齐范围验证映射、同步和释放。释放 ioctl 从登记中撤下缓冲；已建立的 VMA 继续持有 DMA 内存引用，最后一个 VMA 关闭后才能真正归还。/proc 快照仍由 C 生成，使用同一个设备 mutex。
- Linux DMA API 保留 coherent 分配和映射，VB2 的 `vb2_dma_contig_memops` 保留应用采集缓冲的 DMA 映射、导入和回收。其中 ISP 使用的 `/dev/vvcam-vb` CMA 份额与 V4L2 应用 DQBUF 拿到的采集缓冲是两套对象，迁移各自的所有权路径。固件 ISP daemon 协议和像素处理保持 SDK 实现。

## 构建与验证命令

两轮各自使用独立的本项目 checkout 与位于 WSL Linux 文件系统的固定版本 SDK，避免沿用打过不同补丁的中间产物。把 `SDK` 设置为当前这一轮的 SDK 路径。

第一轮用提交 `9b2cafd`；第二轮用包含本页第二轮真机记录的版本。此前已编译过同一 SDK 的工作目录，迁移 VVCAM 后需要重新构建 VVCAM 包；迁移 VO 后需要从准备好的补丁重新构建内核。

```bash
rustup target add riscv64gc-unknown-linux-gnu riscv64imac-unknown-none-elf
rustc --edition=2021 --test drivers/k230-vvcam/queue.rs -o /tmp/test-k230-capture
/tmp/test-k230-capture
rustc --edition=2021 --test drivers/k230-vvcam/dma.rs -o /tmp/test-k230-vb
/tmp/test-k230-vb
bash scripts/build-image.sh "$SDK" 12
```

按[烧录步骤](rust-yolov8-aimaix.md#4-用-lynx-mcp-写入并验证)将原始 `sysimage-sdcard.img` 写入 K230 eMMC。静态检查 `target/lib/modules/*/updates/vvcam_vb.ko` 和 `updates/v4l2/isp/vvcam_isp_subdev.ko` 是否包含本轮 Rust 路径的标记。

```bash
# 在主机仓库根目录执行，使用已启动第一轮镜像的目标板。
adb push scripts/verify-vvcam-dma.py /tmp/verify-vvcam-dma.py
adb shell python3 /tmp/verify-vvcam-dma.py
```

在板上执行。若之前的持续预览仍在运行，先结束那一个实例，确保本轮命令能独立打开采集和显示节点。

```sh
gc2093-probe
cd /root/app/object_detect_yolov8n
k230-yolov8 camera-probe 2 120
k230-yolov8 screen-init 0
k230-yolov8 live ./yolov8n_320.kmodel 2 0 600
k230-yolov8 live ./yolov8n_640.kmodel 2 0 60
dmesg | grep -E 'Rust ISP capture queue|Rust VVCAM DMA registry|Rust PHY|AML020T Rust'
```

通过标准包括 DMA 私有分配的 owner、长度、释放后禁止新映射以及已有 VMA 数据仍有效；GC2093 返回 `0x2093`，摄像头呈现变化的帧，两个 YOLOv8 模型达到预期帧数。每次关闭再打开会经过 STREAMOFF 和下一次 STREAMON。

## 第一轮真机结果

LYNX 向 eMMC 写入成功，原始镜像 SHA-256 为 `a9e33eb3e199d2ddf54d0cfe7d861ff6b9c93d17f9bd1bef217b91a2be8001eb`。板上 DMA 检查输出 `VVCAM DMA OK: owner, bounds, retire, mapped lifetime`，日志确认了 Rust CMA 登记和 ISP 采集队列。

GC2093 在 `0x7e` 读出 `0x2093`。独立采集 120 帧，每帧 `691200` 字节，120 个内容校验均不同。液晶模式为 480×360，黑场提交成功。YOLOv8 320 模型呈现 600 帧、约 34 秒，640 模型呈现 60 帧、约 11 秒，两者均正常退出。

再次打开持续预览时，CRTC 为 `active=1`，两个 framebuffer `57/58` 随提交交替。第二轮烧录前以这一轮为已知可工作的回退镜像。

## 第二轮 · DRM/VO 提交和翻页

[VO Rust 代码](../drivers/k230-vo/scanout.rs)确定每种 layer 的硬件寄存器写入顺序，编程 VO 基址双槽并检查 32 位 DMA 地址。Rust 在 CRTC atomic flush 触发 LOAD，决定请求的页翻转事件走 vblank 挂起或即时完成。VO IRQ 处理只清硬件报出的 W1C 位，有订阅时按前沿定时策略通知 vblank。Linux DRM 保留 framebuffer/GEM 引用、状态锁、事件锁和 vblank 生命周期；C 提供 MMIO 和 hrtimer 接口。

```bash
rustc --edition=2021 --test drivers/k230-vo/scanout.rs -o /tmp/test-k230-vo
/tmp/test-k230-vo
bash scripts/build-image.sh "$SDK" 12
```

烧录前在内核 `System.map` 核对 `k230_vo_program_base`、`k230_vo_finish_commit` 和 `k230_vo_rust_irq`。同样用 LYNX 写入 eMMC，先执行 DMA 验证，再跑第二轮显示回归。

```sh
gc2093-probe
cd /root/app/object_detect_yolov8n
k230-yolov8 camera-probe 2 120
k230-yolov8 screen-init 0
k230-yolov8 live ./yolov8n_320.kmodel 2 0 900
k230-yolov8 live ./yolov8n_640.kmodel 2 0 60
dmesg | grep -E 'Rust VO scanout|Rust VO vblank|Rust ISP capture queue|Rust VVCAM DMA'
k230-yolov8 live ./yolov8n_320.kmodel 2 0 0
```

预览运行时，在第二个终端反复读取 `/sys/kernel/debug/dri/0/state`。看到同一 CRTC 保持 `active=1` 且 framebuffer 在两份缓冲间变化。板上调试需要时由 root 挂载 debugfs。 [采集、缓冲和翻页机制](https://github.com/Rongkangqi/k230_linux_rust/wiki/11-VVCAM-DMA-and-VO-Page-Flips)

## 第二轮真机结果

第二轮 LYNX 写入 eMMC 成功，原始镜像 SHA-256 为 `1408bf9017833d4d76711e5ceaa6614d4bcfbc9b7190872839d099b8fa4d0df4`。内核在点屏后打印 `K230 Rust VO scanout commit active` 与 `K230 Rust VO vblank page-flip event active`。同一镜像上的 GC2093 和 DMA 所有权、长度、解除登记与 VMA 寿命检查再次通过。

独立采集 120 帧，每帧 `691200` 字节，120 个内容校验均不同。YOLOv8 320 模型通过 900 帧（50 秒），640 模型通过 60 帧（11 秒），两者退出码均为 0，完成 640×360 输入到 480×360 输出的验证。

持续预览采样中，CRTC 保持 `active=1`，framebuffer `57/58` 交替；并行 12 次 GC2093 ID 读取均得到 `0x2093`，I²C0 的 PLIC 计数从 1892 增至 1963。采样期间的日志中未出现 Rust VO 基址拒绝、I²C IRQ 传输超时或 AML020T DCS prepare 失败。主机侧的 5 项 VVCAM 和 4 项 VO 状态测试以及 WSL 镜像脚本也均通过。
