# K230 Linux Rust · DongshanPi AIMaix

基于嘉楠 K230 Linux SDK 的 Rust 应用和板级适配，面向 DongshanPi K230 LPDDR4 核心板、AIMaix 底板、GC2093 摄像头和 AML020T 屏幕。已在板上跑通 GC2093 → ISP → AI2D → KPU → Rust YOLOv8n 后处理 → DRM 显示。

## 从哪里开始

| 想做什么 | 入口 |
| --- | --- |
| 在 WSL 交叉编译、生成镜像和烧录 | [Rust YOLOv8n 构建及上板教程](docs/rust-yolov8-aimaix.md) |
| 了解 C908 怎样从复位走到 Linux | [C908、SPL、U-Boot、OpenSBI 和 Linux 启动](docs/boot-c908.md) |
| 从原理图找到 K230 的 Linux 驱动 | [SoC 控制器与板级接入](docs/controllers.md) · [实际镜像 DTB 节点索引](docs/aimaix-dtb.md) |
| 从 RISC-V 指令、特权级学到 Rust 驱动 | [RISC-V 与 Rust 控制器实验](docs/riscv-rust.md) |
| 编译 Rust I²C0 并上板检验 GC2093 | [I²C0 内核实现与真机记录](docs/rust-i2c0.md) |
| 分两轮编译和烧录媒体驱动 | [GC2093、CSI/VVCAM 与 AML020T DRM/DSI](docs/rust-media.md) |
| 验证 Rust 采集队列、DMA 与 VO 翻页 | [采集缓冲和翻页的构建与真机记录](docs/rust-video-buffers.md) |
| 移植 AI2D 和 KPU 内核完成路径 | [Rust AI2D / GNNE 构建与推理对照](docs/rust-inference-drivers.md) |
| 移植 MMZ 缓冲和 GDMA 传输 | [Rust MMZ / GDMA 构建与真机验证](docs/rust-mmz-gdma.md) |
| 移植 PDMA、SDMA 并追踪板级依赖 | [Rust PDMA / SDMA 真机验证](docs/rust-pdma-sdma.md) · [后续适配计划](docs/dma-adaptation-plan.md) |
| 从板载麦克风追到 ALSA、PDMA 和 IIO | [Rust I²S、片内 codec、PDM 和 SARADC](docs/rust-i2s-codec-pdm-adc.md) |
| 查各控制器的接入与重构状态 | [控制器目录](https://github.com/Rongkangqi/k230_linux_rust/wiki/09-Controller-Catalog) |
| 阅读检测应用、底层封装和板级补丁 | [apps/yolov8](apps/yolov8) · [boards/aimaix](boards/aimaix) |

## 快速验证

安装 Rust 1.88 或更新版本后，可在 WSL 普通主机上运行。

```bash
cargo test --locked --offline --manifest-path apps/yolov8/Cargo.toml
cargo test --locked --offline --manifest-path labs/dw-i2c/Cargo.toml
cargo test --locked --offline --manifest-path drivers/k230-i2c0/Cargo.toml
```

实时应用和黑场初始化用 Rust 实现流程，厂商 C++/C 接口通过小型 C ABI 封装供 Rust 调用。板上的 U-Boot、OpenSBI、ISP 服务和 nncase 库由固定的上游 SDK 提供。AIMaix 的 I²C0 由 Rust 主控传输逻辑与原 DesignWare 平台层共同驱动，已用 GC2093 `0x7e` 返回 `0x2093` 和 YOLOv8 连续预览验证。`labs/gc2093-probe` 是用户态探测工具，`labs/dw-i2c` 是对应的寄存器模拟练习。

从零学习可从 [K230 工程 Wiki](https://github.com/Rongkangqi/k230_linux_rust/wiki) 的首次连接开发板章节开始。

固定上游为 [Kendryte K230 Linux SDK `7db6f7a`](https://github.com/kendryte/k230_linux_sdk/tree/7db6f7aa91dc922550f43fc3063317b25f10714e) 和 [T-Head Linux 6.6.36 `7d4e1f4`](https://github.com/ruyisdk/linux-xuantie-kernel/tree/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529)。脚本按固定版本下载上游源码和 AML020T 面板参考文件。仓库保留移植源代码、板级变更及构建脚本，上游组件的许可和声明见其各自源码。
