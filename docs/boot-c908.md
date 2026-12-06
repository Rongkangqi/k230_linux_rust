# 从复位启动 K230 的 C908

这条路径针对 DongshanPi K230 LPDDR4 核心板和本仓库的 AIMaix 镜像。串口日志中能看到 LPDDR4 初始化、U-Boot、OpenSBI 和 Linux。程序在不同阶段使用的地址属于不同地址空间。

```mermaid
flowchart TD
    ROM["SoC BootROM · 片上 ROM"] --> SPL["SPL · 片上 SRAM · 初始化 LPDDR4"]
    SPL --> UB["U-Boot · DRAM · 从 eMMC 读取文件"]
    UB --> SBI["OpenSBI FW_JUMP · M-mode"]
    SBI --> K["Linux Image · S-mode"]
    K --> INIT["ext4 根文件系统 · PID 1"]
    INIT --> ISP["ISP 服务、DRM · 用户态启动"]
    ISP --> APP["手动运行 Rust YOLOv8n · U-mode"]
```

## 1. 复位、BootROM 和 SPL

1. 电源、复位和启动选择满足硬件设计后，启动 hart 从 SoC 固定复位入口开始执行 BootROM。BootROM 读启动模式并进入指定介质路径。需要下载镜像时，可进入官方 USB 下载流程。引脚选择、电源顺序和介质选项见 [K230 硬件设计指南](https://www.kendryte.com/k230/en/main/00_hardware/K230_Hardware_Design_Guide.html)。
2. 初始阶段先用片上 SRAM。此配置的 SPL 链接地址为 `0x80300000`，位于 SRAM 范围 `0x80200000–0x803fffff`。镜像在介质偏移 `0x00100000` 和 `0x00180000` 放置两份 SPL。介质偏移用来找数据，链接地址用来取指。 [K230 数据手册](https://www.kendryte.com/k230/en/main/00_hardware/K230_datasheet.html)
3. SPL 按核心板配置 LPDDR4。U-Boot 配置选 `CONFIG_CANMV_DONGSHANPI_LPDDR4_2667=y`，串口上可看到 `lpddr4 2660` 与 `DRAM: 1 GiB`。SDK 展开的 `uboot-2022.10/board/canaan/common/k230_spl.c` 中，`spl_board_init_f()` 执行 DRAM 初始化。之后 SPL 可在 DRAM 中清理对应 BSS、装载完整 U-Boot 并转交执行。DDR 时序、训练、驱动强度和电源依赖板上颗粒及布线。 [U-Boot 2022.10 SPL](https://docs.u-boot.org/en/v2022.10/develop/spl.html)

## 2. U-Boot 怎样找到 Linux

U-Boot 已能运行命令解释器，访问 eMMC 和 ext4，并传递设备树与启动参数。本镜像的 `bootcmd` 执行 `run blinux`。`blinux` 从引导分区加载三个文件，然后用 `bootm` 进入带 U-Boot 头的 OpenSBI。各文件由 SDK 的板级打包脚本生成。 [固定版本的 SDK 板级目录](https://github.com/kendryte/k230_linux_sdk/tree/7db6f7aa91dc922550f43fc3063317b25f10714e/buildroot-overlay/board/canaan/k230-soc)

| 镜像内位置 | 用途 |
| --- | --- |
| `0x00100000`、`0x00180000` | 两份 SPL |
| `0x00200000` | 完整 U-Boot |
| `0x00300000`、`0x00320000` | 主、备 U-Boot 环境 |
| `0x00400000` | 引导 ext4 分区，80 MiB |
| `0x08000000` | 根 ext4 分区，400 MiB |

| 引导分区文件 | `ext4load` 使用的 DRAM 地址 | 内容 |
| --- | --- | --- |
| `/fw_jump_add_uboot_head.bin` | `0x03000000` | 用 legacy image header 封装的 OpenSBI FW_JUMP，头中的装载、入口地址均为 0 |
| `/Image` | `0x00200000` | RISC-V Linux 内核 |
| `/k.dtb` | `0x02200000` | 这块板的扁平设备树 |

这里 `0x00200000` 恰好同时用于介质上的 U-Boot 偏移和内核的 DRAM 装载地址。`bootm 0x03000000 - 0x02200000` 中的 `-` 表示此入口没有 initrd 参数。U-Boot 启动过程可重定位 DTB，交给下一阶段的指针应以 OpenSBI 日志或实际入口寄存器为准。实测板从 U-Boot 的 eMMC/SDIO 路径启动，Linux 根分区是 `/dev/mmcblk0p2`。 [U-Boot bootm](https://docs.u-boot.org/en/stable/usage/cmd/bootm.html)

## 3. OpenSBI 怎样把 CPU 交给 Linux

OpenSBI 1.4 作为 M-mode 固件，初始化平台、hart 及可用 SBI 服务。FW_JUMP 预先知道下一阶段入口，传递 DTB 并进入 S-mode 的 Linux。实测日志中下一阶段的模式为 S-mode，入口为 `0x00200000`。内核当前能通过 SBI 调用可用的定时器、hart 管理和其他固件扩展，扩展列表以当次 OpenSBI 日志为准。 [OpenSBI FW_JUMP](https://github.com/riscv-software-src/opensbi/blob/v1.4/docs/firmware/fw_jump.md)

Linux 入口约定是 `a0` 持有 boot hart ID，`a1` 持有 DTB 物理地址，`satp=0` 表示入口暂未启用地址翻译。64 位 RISC-V 的内核镜像起址需要按 PMD 的 2 MiB 边界对齐。固件还要确保保留区域经 DT 反映给 Linux，内核才会避开固件使用的内存。 [Linux 6.6 RISC-V 启动约定](https://www.kernel.org/doc/html/v6.6/riscv/boot.html)

K230 有两颗规格不同的 C908，产品手册注明具备 RVV 1.0 的核心。板上 `/proc/cpuinfo` 实测报告 `thead,c908`、hart `0`、Sv39 及 `rv64imafdcv…`，`/sys/devices/system/cpu/online` 返回 `0`，所以这套 Linux 的观测值是一个在线 hart。hart ID 和数据手册上的 CPU 编号要用 SoC 启动拓扑和固件映射核对。研究第二颗核时，先核对 DT 的 CPU 节点、复位和入口寄存器，以及 OpenSBI HSM 的启动方式，再选择 Linux SMP 或独立运行载荷。 [K230 产品资料](https://www.kendryte.com/product/k230) · [SBI 规范项目](https://github.com/riscv-non-isa/riscv-sbi-doc)

## 4. Linux 入口到用户态

1. `arch/riscv/kernel/head.S` 的入口布置早期执行环境。`setup_vm()` 构建早期页表，汇编入口切换地址翻译，Linux 后续通过 `setup_vm_final()` 完成直接映射等地址空间设置。`satp` 的模式和根页表字段决定页表遍历，切换时涉及 `sfence.vma`。 [RISC-V head.S](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/arch/riscv/kernel/head.S) · [RISC-V mm/init.c](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/arch/riscv/mm/init.c)
2. `start_kernel()` 启动通用内核初始化。内核解析 DT、建立内存和中断管理、注册总线；各 initcall 注册驱动，匹配 `compatible` 后执行 probe。DT 定义了相关寄存器区、时钟、复位、中断、引脚和各外设的拓扑关系。 [内核 init/main.c](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/init/main.c) · [K230 SoC DTSI](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/arch/riscv/boot/dts/canaan/k230.dtsi)
3. eMMC/MMC 驱动就绪后，内核根据启动参数 `root=/dev/mmcblk0p2 rootfstype=ext4 rootdelay=4 rw` 挂载根文件系统。PID 1 启动 Buildroot 的初始化脚本，`/etc/init.d/S31canaan_isp` 准备摄像头链路和显示初始化，之后可运行 Rust 检测应用。 [Rust 应用上板教程](rust-yolov8-aimaix.md#5-板上跑-30-帧再持续运行)

## 5. 从串口定位卡在哪一段

串口为 115200 8N1。冷启动记录从上电起的完整日志。在 U-Boot 倒计时里中断可检查环境，再恢复正常启动。示例中的 `0:1` 表示 U-Boot 的设备 0、分区 1。设备号以 `mmc list` 和 `mmc_boot_dev_num` 为准。

```text
K230# printenv bootcmd blinux mmc_boot_dev_num
K230# mmc list
K230# ext4ls mmc 0:1 /
K230# run blinux
```

到 Linux 后检查实际硬件与启动参数。

```sh
tr '\000' '\n' < /proc/device-tree/model
uname -r
cat /proc/cmdline
cat /proc/cpuinfo
cat /sys/devices/system/cpu/online
mount
dmesg | grep -E 'OF:|riscv|OpenSBI|mmc|EXT4|i2c|drm'
```

| 最后能看到的现象 | 优先检查 |
| --- | --- |
| 无串口输出 | 串口接线、共地、波特率、电源、复位、启动模式和 SPL 镜像 |
| 进入 SPL 后卡在 DDR | 核心板型号、LPDDR4 配置、训练日志 |
| 能操作 U-Boot，找不到引导文件 | eMMC 设备号、分区表和引导分区三个文件 |
| OpenSBI 正常，`Starting kernel` 后安静 | Linux 入口、DTB、串口 `earlycon=sbi` 和 `console=ttyS0,115200` |
| 内核找不到根分区 | MMC 探测、分区号、ext4、rootdelay |
| 已登录 Linux，屏幕只亮 | DRM 模式和活动 framebuffer、ISP 服务、视频节点、应用帧计数 |
