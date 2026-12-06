# 将 K230 摄像与显示硬件操作迁移到 Rust

两轮各自生成 eMMC 镜像；在继续下一轮前，先验证这一轮的相机和显示。GCC、Rust 双目标、Buildroot 与 LYNX 的环境见 [构建及烧录教程](rust-yolov8-aimaix.md)。

VVCAM 的采集队列、CMA 缓冲和 VO 翻页迁移见[后续的两轮真机记录](rust-video-buffers.md)。

## 第一轮 · GC2093 和 VVCAM/CSI

- [GC2093 驱动](../drivers/k230-camera/gc2093.rs) 由 SDK 的 `libvvcam.so` 调用。Rust 负责选择 `0x7E/0x37`、读取 `0x03f0/0x03f1` 识别 `0x2093`，以及此后每条读写寄存器命令的编码和 Linux `I2C_RDWR`。寄存器选择器是两个大端字节；读操作使用 repeated START，写操作用显式消息地址。GC2093 的原 SDK 模式表、曝光/增益的策略和 ISP 插件注册仍由 VVCAM C 层提供。
- [CSI/VVCAM 内核代码](../drivers/k230-camera/csi.rs) 写入 D-PHY test-port 的时钟、使能、地址与数据序列，并计算将物理 CSI 接到 VICAP DVP 的三位 mux 字段。C 桥负责 `writel`、延时、对共享 mux 的加锁及 Linux 平台驱动的时钟、复位、IRQ 和 DMA。四个 PHY 写入口复用同一位序列，原来的寄存器窗口和延时不变。本板只实测 CSI0 两 lane。
- FFI 保持 VVCAM/ISP 原接口。AIMaix 的摄像头模组有自己的 24 MHz，GPIO11 解除 powerdown，CSI0 连接 DVP0。Rust sensor 对象用 LP64D RISC-V Linux PIC ABI 链接用户空间库；CSI 对象用 LP64 freestanding ABI 链接 `vvcam_mipi.ko`。

## 编译与真机步骤

第一轮使用仓库提交 `48a34ee`，第二轮使用含本页第二轮记录的版本。为两轮分别使用独立的项目 checkout 和 SDK 构建目录；`SDK` 指当前一轮的固定版本 Kendryte SDK，地址与提交见[构建教程](rust-yolov8-aimaix.md#3-在-wsl-中准备板型并编译镜像)。

```bash
rustup target add riscv64gc-unknown-linux-gnu riscv64imac-unknown-none-elf
rustc --edition=2021 --test drivers/k230-camera/gc2093.rs -o /tmp/test-k230-gc2093
/tmp/test-k230-gc2093
rustc --edition=2021 --test drivers/k230-camera/csi.rs -o /tmp/test-k230-csi
/tmp/test-k230-csi
bash scripts/build-image.sh "$SDK" 12
```

首次用独立 WSL SDK 工作目录。从旧的已构建 SDK 增量升级时，确认 `prepare-sdk.py` 已把补丁同步到 SDK，再对第一轮运行 `make -C "$SDK" vvcam-reconfigure`，在最后重新生成镜像。板上运行下列命令。先结束仍占用相机或屏幕的上一轮应用。

```sh
gc2093-probe
cd /root/app/object_detect_yolov8n
k230-yolov8 camera-probe 2 60
k230-yolov8 screen-init 0
k230-yolov8 live ./yolov8n_320.kmodel 2 0 300
k230-yolov8 live ./yolov8n_640.kmodel 2 0 30
dmesg | grep -E 'Rust PHY|AML020T Rust|Rust I2C IRQ transfer'
grep -ih 'Rust probe ok' /tmp/isp.*.log
grep -E '91405000|90009800|90840000' /proc/interrupts
```

先核对日志是否加载了本轮的新路径，再判断画面。想分别验证内容和扫描输出，可查看 `camera-probe` 的帧长度、校验值，和 `/sys/kernel/debug/dri/0/state` 的 active CRTC、活动 framebuffer。持续预览用 `k230-yolov8 live ./yolov8n_320.kmodel 2 0 0`。

## 第一轮真机结果

eMMC 写入成功，原始镜像 SHA-256 为 `e1d48298432f76abf26dfc27e0c9489b4dffbe6e145edc7c44f4cce0c26cf686`。ISP 日志打印 `gc2093: Rust probe ok, chip id 0x2093, i2c addr 0x7e, chip_clk 0`；内核 CSI 输出 `K230 CSI Rust PHY test-port programming active`。独立采集 60 帧，均为 `691200` 字节，60 个内容校验均不同。YOLOv8 320 呈现 300 帧，640 呈现 30 帧，两个进程均以 0 退出。两次预览均使用 640×360 摄像头输入及 480×360 的 DRM 输出。

## 第二轮 · AML020T 的 DRM panel 和 DSI host

[内核 panel 代码](../drivers/k230-display/aml020t.rs)按 `canaan,k230-aml020t` 匹配。Rust 校验完整 DCS 命令表，发送命令、等待面板延时并返回错误。[DSI host 代码](../drivers/k230-display/dsi.rs)负责该面板的短包 header、长包 payload FIFO 字序及尾部补零，以及 LP/timeout 时钟分频。两字节 DCS 沿用厂商 host 的长包格式。C 桥保留 DRM 对象注册、电源/复位、MMIO 访问与 FIFO 等待。另见 [两轮驱动 Wiki](https://github.com/Rongkangqi/k230_linux_rust/wiki/10-Rust-Media-Drivers)。

```bash
rustc --edition=2021 --test drivers/k230-display/aml020t.rs -o /tmp/test-k230-panel
/tmp/test-k230-panel
rustc --edition=2021 --test drivers/k230-display/dsi.rs -o /tmp/test-k230-dsi
/tmp/test-k230-dsi
bash scripts/build-image.sh "$SDK" 12
```

烧录前检查 DTB 中的 `canaan,k230-aml020t`，并在内核 `System.map` 中确认 `k230_aml020t_prepare` 和 `k230_dsi_aml020t_write`。烧录后在板上依次执行本轮实测命令。

```sh
gc2093-probe
cd /root/app/object_detect_yolov8n
k230-yolov8 camera-probe 2 120
k230-yolov8 screen-init 0
k230-yolov8 live ./yolov8n_320.kmodel 2 0 900
k230-yolov8 live ./yolov8n_640.kmodel 2 0 60
dmesg | grep -E 'AML020T Rust|Rust PHY|Rust I2C IRQ transfer'
k230-yolov8 live ./yolov8n_320.kmodel 2 0 0
```

## 第二轮真机结果

LYNX 向 eMMC 写入成功，原始镜像 SHA-256 为 `69864245feb65a974414f7687f2f16f0febff6d800f7b36e79e8c562475a8c3b`。启动日志出现 `AML020T Rust DCS sequence complete`；应用打开摄像头后出现 `K230 CSI Rust PHY test-port programming active`。GC2093 在 `0x7e` 返回 `0x2093`。

独立采集 120 帧，每帧 `691200` 字节，120 个校验值均不同。`screen-init` 在 480×360 模式提交黑场。YOLOv8 320 模型呈现 900 帧，耗时 50 秒；640 模型呈现 60 帧，耗时 11 秒。两次均以状态 0 退出。

持续预览下，CRTC 始终为 `active=1`，framebuffer `57/58` 交替。同步执行的 12 次 GC2093 ID 探测均返回 `0x2093`，I²C0 的 PLIC 计数从 2164 增至 2236。这轮采样中未出现 I²C IRQ 传输超时或 AML020T Rust DCS prepare 失败。
