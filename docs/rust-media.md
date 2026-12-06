# 将 K230 摄像与显示硬件操作迁移到 Rust

两轮各自生成 eMMC 镜像；在继续下一轮前，先验证这一轮的相机和显示。GCC、Rust 双目标、Buildroot 与 LYNX 的环境见 [构建及烧录教程](rust-yolov8-aimaix.md)。

## 第一轮 · GC2093 和 VVCAM/CSI

- [GC2093 驱动](../drivers/k230-camera/gc2093.rs) 由 SDK 的 `libvvcam.so` 调用。Rust 负责选择 `0x7E/0x37`、读取 `0x03f0/0x03f1` 识别 `0x2093`，以及此后每条读写寄存器命令的编码和 Linux `I2C_RDWR`。寄存器选择器是两个大端字节；读操作使用 repeated START，写操作用显式消息地址。GC2093 的原 SDK 模式表、曝光/增益的策略和 ISP 插件注册仍由 VVCAM C 层提供。
- [CSI/VVCAM 内核代码](../drivers/k230-camera/csi.rs) 写入 D-PHY test-port 的时钟、使能、地址与数据序列，并计算将物理 CSI 接到 VICAP DVP 的三位 mux 字段。C 桥负责 `writel`、延时、对共享 mux 的加锁及 Linux 平台驱动的时钟、复位、IRQ 和 DMA。四个 PHY 写入口复用同一位序列，原来的寄存器窗口和延时不变。本板只实测 CSI0 两 lane。
- FFI 保持 VVCAM/ISP 原接口。AIMaix 的摄像头模组有自己的 24 MHz，GPIO11 解除 powerdown，CSI0 连接 DVP0。Rust sensor 对象用 LP64D RISC-V Linux PIC ABI 链接用户空间库；CSI 对象用 LP64 freestanding ABI 链接 `vvcam_mipi.ko`。

## 编译与真机步骤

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
