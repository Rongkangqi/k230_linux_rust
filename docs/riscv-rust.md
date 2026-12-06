# 用 K230 学 RISC-V 和 Rust 控制器

从已跑通的 GC2093 出发，沿一次读芯片 ID 的事务观察 Rust、Linux 和硬件各做什么。

```mermaid
flowchart LR
    R["Rust 进程 · U-mode"] -->|ioctl · ecall| L["Linux I²C core · S-mode"]
    L --> D["DesignWare master · 访问 MMIO"]
    D -->|SCL/SDA| C["GC2093 · 0x7e"]
    D -->|IRQ| P["PLIC · 进入 Linux ISR"]
```

## 1. ISA、特权与内存

| 在 K230 上观察 | RISC-V 的含义 |
| --- | --- |
| `uname -m` 显示 `riscv64`；`/proc/cpuinfo` 显示 `thead,c908` | RV64 是 64 位指令架构，C908 是微架构实现。`rv64imafdc…` 中 I/M/A/F/D/C 分别表示整数、整数乘除、原子、单精度浮点、双精度浮点、压缩指令。实际板上 OS 还上报 V，Rust 的 `riscv64gc` 默认构建基线未启用 V。 |
| UART 的 OpenSBI 日志进入 S-mode | M-mode 执行固件，S-mode 执行 Linux，U-mode 执行应用。`ecall` 在 U-mode 进入 Linux syscall，在 S-mode 可进入 SBI 固件调用。谁处理陷入由特权和委托配置决定。 |
| `/proc/cpuinfo` 显示 Sv39 | Sv39 给出三级页表模型。地址翻译由 `satp`、PTE 权限和 TLB 共同管理，`sfence.vma` 用于地址翻译同步。用户指针、Linux I/O 映射、物理地址和 DMA 地址各有独立契约。 |
| `/proc/interrupts` 随 I²C、UART 活动增加 | 外设向 PLIC 提交外部中断，Linux 通过 trap 进入处理程序。异常地址、原因、返回位置涉及 `scause`、`stval`、`sepc`。同步 ecall 和异步中断共用陷入框架。 |
| SDK C++ 封装用 C ABI | RISC-V LP64D 的整数或指针参数主要从 `a0–a7` 传递，浮点 C ABI 有相应 fp 参数寄存器。Rust 跨边界用 `extern "C"`、`#[repr(C)]`、固定宽度整数和明确的指针/缓冲区生命周期。 |
| V4L2、KPU、DRM 传递帧缓冲 | 设备与 CPU 共享内存要遵守 DMA 方向、一致性和同步。MMIO 的编译器可见访问、CPU I/O 排序、设备写入完成是不同约束。Linux 驱动使用 `readl/writel` 与 DMA API，裸机 BSP 按平台选择合适的 `fence`、缓存维护和完成检测。 |

参考 [RISC-V 特权规范](https://docs.riscv.org/reference/isa/priv/priv-intro.html) · [RISC-V ELF psABI](https://riscv-non-isa.github.io/riscv-elf-psabi-doc/) · [本板启动实录](boot-c908.md)。

## 2. 实验 A · Rust 用户态读取 GC2093

[gc2093-probe](../labs/gc2093-probe) 使用 Linux `I2C_RDWR` 一次提交写寄存器选择器和读数据的双消息。消息之间保持 repeated START。地址 `0x7e` 以原始 7 位值放入 `i2c_msg.addr`，寄存器选择器按大端 16 位编码，芯片 ID 由两个返回字节组成。进程使用这个 ioctl 时由内核处理控制器、总线锁和中断。程序只访问芯片 ID 寄存器，不请求 `I2C_SLAVE_FORCE`。 [Linux I²C 用户态设备接口](https://docs.kernel.org/6.6/i2c/dev-interface.html)

按 [构建教程](rust-yolov8-aimaix.md#3-在-wsl-中准备板型并编译镜像) 安装徐铁工具链和 Rust 目标后，在仓库根目录执行。也可以把生成的 ELF 用其他可用的传输方式复制到板上 `/tmp`。

```bash
export CARGO_TARGET_RISCV64GC_UNKNOWN_LINUX_GNU_LINKER=/opt/toolchain/Xuantie-900-gcc-linux-6.6.0-glibc-x86_64-V3.0.2/bin/riscv64-unknown-linux-gnu-gcc
cargo build --locked --offline --release --target riscv64gc-unknown-linux-gnu \
  --manifest-path labs/gc2093-probe/Cargo.toml
adb push labs/gc2093-probe/target/riscv64gc-unknown-linux-gnu/release/gc2093-probe /tmp/gc2093-probe
adb shell 'chmod 755 /tmp/gc2093-probe && /tmp/gc2093-probe'
```

预期输出为 `/dev/i2c-0 address 0x7e: GC2093 chip ID 0x2093`。启动镜像后先确认摄像头已被 VVCAM 供电和解除 PWDN。

## 3. 实验 B · 用 Rust 写 DesignWare I²C 事务

[dw-i2c](../labs/dw-i2c) 是 `no_std` 的轮询事务实现。它接收 `RegisterIo`，可让主机测试模拟寄存器。约定控制器已经关闭、空闲，板级代码完成时钟、引脚、复位和 7 位 master 时序及 RESTART 配置。用下列步骤把 `read_reg16` 与 Linux C 驱动逐一对照。 [内核寄存器定义](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/drivers/i2c/busses/i2c-designware-core.h) · [DesignWare 主控驱动](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/drivers/i2c/busses/i2c-designware-master.c)

1. 配置 `IC_TAR`（偏移 `0x04`）并开启主控，确认 `IC_ENABLE_STATUS`。
2. 等 `IC_STATUS.TFNF` 后两次写入 `IC_DATA_CMD`（`0x10`），分别排入寄存器的高、低字节。
3. 排入带 READ、RESTART、STOP 三个位的读请求。等 RX FIFO 非空后读取数据，再等 STOP 和 master idle。
4. 每个等待阶段都检查 `TX_ABRT`。先读 `IC_TX_ABRT_SOURCE`，再读清除寄存器，避免丢失失败原因。无响应时有有界轮询，退出时关闭控制器并核对关闭状态。真正的驱动用定时器或单调时钟量化超时，处理总线恢复、中断和电源状态。

```bash
cargo test --locked --offline --manifest-path labs/dw-i2c/Cargo.toml
cargo check --locked --offline --target riscv64gc-unknown-linux-gnu \
  --manifest-path labs/dw-i2c/Cargo.toml
```

这份最小练习覆盖正常读、NACK 对应的 abort 路径、接收超时、关闭未确认、无效地址和控制器忙。后续的 [真正 I²C0 内核传输实现](rust-i2c0.md) 将扩展后的 Rust 状态机接入 Linux DesignWare 平台层，并已在 AIMaix 上验证。应用继续从 `/dev/i2c-0` 使用它。

## 4. 怎样继续把控制器写成 Rust

| 层级 | 实施方法 | 验证 |
| --- | --- | --- |
| 用户态外设工具 | 按现有 UAPI 或厂商 ABI 移植 I²C、UART、GPIO、V4L2、DRM、ALSA 和推理程序；用 RAII 管理文件描述符、buffer、映射和流的退出。 | 一样的输入比对 C 版和 Rust 版。实机检查失败重试、正常退出和资源回收。 |
| 可测试的寄存器/协议层 | 把配置、位字段、描述符和状态转移提到 `no_std` 模块。保留可测试的 MMIO 边界，寄存器的只写、读清和 W1C 语义单独审查。 | 模拟测试先覆盖成功、超时、错误、清理。与逻辑分析仪的真实传输对照时，使用独占的测试实例。 |
| 真正的 Linux 驱动 | 对照 C 驱动的 probe/remove、DT 绑定、时钟、复位、IRQ、DMA、运行时 PM 与内核框架契约。确认所选 Rust for Linux 的架构和框架支持；必要时从窄 C 胶水接入 Rust 核心。 | 本板的厂商 6.6.36 配置未启用 Rust，`arch/riscv/Kconfig` 未选 `HAVE_RUST`。有相应架构支持和抽象的内核上，外置设备或备用总线适合作为首个驱动。 |
| 裸机实验 | 选择独立测试介质和可恢复 UART。先验证链接脚本、入口、栈、BSS、trap vector 及 UART，再为独占 IP 配好 IOMUX、时钟和 IRQ，接入 Rust 事务层。使用 OpenSBI 进入 S-mode 还是直接 M-mode，由启动载荷决定。 | 先运行内存或 UART 自检。之后用示波器确认 I²C 波形、NACK 和 bus recovery，再测中断、DMA 和缓存。现有板级 DDR 初始化可继续沿用已验证的 SPL。 |

阅读 [Rust for Linux 6.6](https://docs.kernel.org/6.6/rust/quick-start.html) 和 [Rust Embedded Book 的 MMIO 示例](https://docs.rust-embedded.org/book/peripherals/a-first-attempt.html)。应用、控制器事务层与内核驱动的关系可对照[实机控制器指南](controllers.md)。
