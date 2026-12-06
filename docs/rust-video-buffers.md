# K230 VVCAM 缓冲与 DRM/VO 翻页的 Rust 迁移

两轮分别构建、烧录、测试。均使用 DongshanPi K230 LPDDR4 + AIMaix、GC2093（I²C0 地址 `0x7e`）和 AML020T（480×360）。WSL 工具链、固定 SDK 提交和 LYNX 配方见[构建教程](rust-yolov8-aimaix.md)，GC2093 和 AML020T 前一轮迁移见[媒体驱动记录](rust-media.md)。

## 第一轮 · VVCAM 采集队列和 DMA

- [采集队列 Rust 代码](../drivers/k230-vvcam/queue.rs)在 `vvcam_isp_subdev.ko` 中按 VB2 索引记录每个 pad 的待完成缓冲。完成可以乱序；一个槽位被取走后，重复回调无法再取。pad mutex 把缓冲交付与 STREAMOFF 串行化，停流清空 Rust 队列后，VB2 统一归还仍为 ACTIVE 的缓冲。驱动向 ISP 用户态 daemon 发送事件及等待确认时已经释放 pad 锁。
- [CMA Rust 管理](../drivers/k230-vvcam/dma.rs)在 `vvcam_vb.ko` 中维护每个设备的分配登记，按打开的文件、DMA 地址、分配及页对齐范围验证映射、同步和释放。释放 ioctl 从登记中撤下缓冲；已建立的 VMA 继续持有 DMA 内存引用，最后一个 VMA 关闭后才能真正归还。/proc 快照仍由 C 生成，使用同一个设备 mutex。
- Linux DMA API 保留 coherent 分配和映射，VB2 的 `vb2_dma_contig_memops` 保留应用采集缓冲的 DMA 映射、导入和回收。其中 ISP 使用的 `/dev/vvcam-vb` CMA 份额与 V4L2 应用 DQBUF 拿到的采集缓冲是两套对象，迁移各自的所有权路径。固件 ISP daemon 协议和像素处理保持 SDK 实现。

## 构建与验证命令

两轮各自使用独立的本项目 checkout 与位于 WSL Linux 文件系统的固定版本 SDK，避免沿用打过不同补丁的中间产物。把 `SDK` 设置为当前这一轮的 SDK 路径。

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
