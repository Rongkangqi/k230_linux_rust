# K230 控制器和外设接入

接线时从底板原理图追到核心板引脚，芯片信号查 K230 数据手册，软件配置查固定的 Linux DTS 和实际 DTB。这个镜像的 [DTB 节点索引](aimaix-dtb.md) 来自已编译的 DongshanPi AIMaix 配置，列有 `compatible`、`reg` 和 `status`。芯片所有 IP 和工作模式以 TRM 为准。 [K230 数据手册和 TRM 入口](https://www.kendryte.com/product/k230) · [Linux K230 SoC DTSI](https://github.com/ruyisdk/linux-xuantie-kernel/blob/7d4e1f444f461dbe3833bd99a4640e7b6c2cd529/arch/riscv/boot/dts/canaan/k230.dtsi)

## 从原理图走到驱动

1. 确定 IP 实例、引脚、信号方向、供电、复位、电压和外部时钟。先检查 IOMUX 是否与现有外设冲突，多功能引脚在一个时刻只能选一项功能。
2. SoC DTSI 定义地址、中断、时钟、复位和电源域。板级 DTS 补充 `pinctrl-*`、供电、GPIO 极性、总线子设备或 media/DRM 端点及 `status`。以各驱动的 OF 匹配表和对应 DT binding 为准。
3. 驱动通过平台总线 probe，获取资源、打开电源域与时钟、解除复位，随后注册到内核子系统。驱动负责 suspend/resume、并发、DMA 和错误回收。看到 DT 节点后，再确认 probe、内核接口和实际外设输出。
4. 带设备上板逐层测。先看串口日志和设备枚举，再验证传输数据、IRQ 或示波器波形。以 `rg 'snps,designware-i2c' drivers` 等方法从 `compatible` 查找驱动。用 `fdtget -t s k.dtb <node> compatible` 验证实际 DTB。 [K230 Linux IOMUX](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/driver/iomux.html)

下面的驱动路径相对于固定版本的 Linux 源码；VVCAM、媒体服务和运行库还涉及 SDK 包。命令是诊断入口，具体设备编号以板上枚举为准。

## 启动与系统资源

| IP | 接入与验证 |
| --- | --- |
| LPDDR4 控制器与 PHY | 按内存颗粒、拓扑和核心板选择 SPL DDR 配置；训练后内核从 DT `/memory` 和保留内存获取布局。用 SPL 日志和 `cat /proc/iomem` 核对。DDR 例程在 U-Boot 板级侧，改动需重新冷启动验证。 |
| SYSCTL、PLL、时钟门与分频 | `drivers/clk/clk-k230.c` 等注册 clock provider；消费驱动按 `clocks` 和 `clock-names` 申请各时钟。开门后仍须核对父时钟与实际频率。启用并挂载 debugfs 后可看 `/sys/kernel/debug/clk/clk_summary`。 |
| 复位、PMU 和电源域 | `drivers/reset/reset-k230.c`、`drivers/soc/canaan/k230-power-domains.c`；按 IP 要求安排 regulator、电源域、时钟与 reset 的顺序。接入时对照 `resets`、`power-domains` 和运行时电源管理状态。 |
| PLIC 和本地定时中断 | 外设中断由 `interrupt-parent` 和 `interrupts` 描述，PLIC 管理外部中断源和 claim/complete，驱动仍需清除外设中断条件。板上 DT 的本地定时节点标为 CLINT；Linux 看到的 S-mode 时间服务由平台与 SBI 决定。比较 `/proc/interrupts` 计数与实际活动。 |
| MMZ 与 GDMA | `/dev/mmz` 的缓冲区拥有权和缓存同步由 Rust 管理。GDMA 由 Rust 生成描述符、提交请求、应答 PLIC 140 对应的外设中断。验证使用 AR24 和 NV12 旋转。见 [MMZ/GDMA 复现记录](rust-mmz-gdma.md)。 |
| PDMA 与 SDMA | PDMA 的 Rust 实现接管请求配置、描述符和中断，用 I²S TX/RX 回归。SDMA 在现有 GSDMA 下提供四个 DMAEngine 线性拷贝通道，共享 PLIC 140 并保留 GDMA 旋转。见 [PDMA/SDMA 真机记录](rust-pdma-sdma.md)。 |

## 低速外设

| IP | 接线和 DT | Linux 路径与验证 |
| --- | --- | --- |
| IOMUX、PMU IOMUX、GPIO | 选复用、电平驱动、上下拉，把 GPIO 功能与外设复用区分开。消费节点用 `*-gpios` 标注极性，IRQ 另查边沿或电平。 | `drivers/pinctrl/canaan/pinctrl-k230-iomux.c`、`drivers/gpio/gpio-k230.c`；使用 GPIO 字符设备、`gpioinfo`、引脚 debugfs 和外部仪表。 |
| UART | TX 对 RX、RX 对 TX、共地，核对 TTL 电压；硬件流控需要 RTS/CTS。DT 定义 pinctrl、时钟和 IRQ，控制台还由 aliases、chosen 与内核参数决定。 | `drivers/tty/serial/8250/8250_dw.c`，`/dev/ttyS*`；UART0 实测 115200 8N1。Rust 用户态可走 termios。 [K230 UART](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/driver/uart.html) |
| I²C | SDA/SCL 开漏，需要对应电压的上拉；配置 pinctrl、SCL 频率和正确的 7 位地址。常规外设用 DT 总线子节点描述，AIMaix 这颗传感器由 VVCAM 实例驱动。 | `drivers/i2c/busses/i2c-designware-{platdrv,master}.c`，`/dev/i2c-*`；用芯片 ID 的组合读验证。 [K230 I²C](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/driver/i2c.html) |
| SPI/QSPI | SCLK、MOSI、MISO、CS，四线模式加 IO2/IO3。子节点声明 chip-select、时钟上限及 CPOL/CPHA；Flash、外设协议各自核对。 | `drivers/spi/`；SPI flash 通过 SPI-NOR/MTD，其他器件用相应驱动。此 DT 的三路 SPI 均禁用，需先分配引脚和设备节点。 [K230 SPI](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/driver/spi.html) |
| PWM、SARADC | PWM 选复用引脚、周期、占空比、极性，连接背光时用 backlight 消费者。SARADC 核对输入范围、通道、参考电压、共地和前端分压。 | `drivers/pwm/pwm-k230.c` 与 `drivers/iio/adc/k230-adc.c`。Rust SARADC 处理单次转换，通过 IIO 读取码值或经 SDMA 暂存一批结果。见 [音频与 SARADC 真机记录](rust-i2s-codec-pdm-adc.md)。 |
| RTC、WDT、温度传感器 | RTC 检查外部或低速时钟与掉电保持；WDT 检查复位域及超时时间；温度按 thermal zone、trip 和校准绑定。 | `drivers/rtc/rtc-k230.c`、DesignWare watchdog、`drivers/thermal/canaan_thermal.c`；检查 `/sys/class/rtc`、`/sys/class/watchdog`、`/sys/class/thermal`。WDT 超时试验需要允许设备重启。 |

## 存储、通信与音频

| IP | 接线与软件 |
| --- | --- |
| SDHCI0/1、eMMC、SDIO | CLK、CMD、DAT、上下拉、电源与 I/O 电压由板级设计决定。DT 要设置 `bus-width`、供电、能力、卡检测或 `non-removable`。`canaan,k230-dw-mshc` 接入 MMC，实测根盘 `/dev/mmcblk0`；用 `dmesg`、`/sys/bus/mmc/devices`、`/proc/partitions` 区分控制器号、设备号与分区号。SDIO 外设还可能依赖电源时序、复位和固件。 |
| USB OTG | 检查 DP/DM、VBUS、ID 或 Type-C 角色、PHY 和供电；DT `dr_mode` 应对应端口角色。Linux 使用主机总线或 UDC/gadget，分别看 `/sys/bus/usb/devices` 与 `/sys/class/udc`。K230 BootROM 的下载模式由固件进入。 |
| I²S、PDM、片内音频 codec | 确定主从关系、MCLK/BCLK/LRCLK、样本位宽、时隙与采样率。ASoC 将 CPU DAI、codec、DMA 和声卡连接起来。Rust 接管 I²S 格式/FIFO/触发、codec 音频 ADC/DAC 时序，以及 PDM 寄存器和 PCM 帧重组。见 [音频与 SARADC 真机记录](rust-i2s-codec-pdm-adc.md)。 |

## 摄像头、推理、显示与安全

| IP | 接线、驱动与上层 |
| --- | --- |
| CSI-2/D-PHY、ISP、DeWarp | 摄像头供电和控制由 I²C、时钟和 GPIO 完成。像素从 CSI D-PHY 进 SoC，核对时钟对、数据 lane、顺序、模式和像素格式。VVCAM 与 ISP 服务配置传感器及 V4L2 输出，DeWarp 的路径以板上媒体配置为准。 |
| AI2D、KPU/GNNE | `drivers/misc/canaan/{ai2d,gnne}` 负责 Linux 的设备接入和用户态完成通知。Rust 实现 IRQ 应答、完成位和 AI2D DMA 地址校验。nncase/SDK 提供预处理配置和 KPU 任务调度。用同一组输入检查原始张量、检测结果和 IRQ 计数。见 [AI2D 与 KPU 复现记录](rust-inference-drivers.md)。 |
| Non-AI2D | 独立图像变换块，可从设备树及其 PLIC 硬件源追到独立驱动。为其建立单独的格式、步长和 DMA 用例。 |
| VO、MIPI DSI、Panel | DRM/KMS 连接 plane、CRTC、encoder/connector 和 panel。板级看 DSI lane、复位、供电、DCS 初始化、像素时序和链路速率。源码在 `drivers/gpu/drm/canaan`、`drivers/gpu/drm/panel/panel-canaan-universal.c`。用 connector 模式、活动 plane 和 framebuffer 提交验证。 |
| GPU 与 VPU | DT 的 GC8000UL GPU 可由 SDK 图形栈使用；VPU 是媒体编码/解码单元，接 SDK vcodec/媒体接口。分别验证合成结果或固定码流，保留 DMA 缓冲、像素格式和同步契约。 |
| TRNG、OTP 与加密 | TRNG 走 `drivers/char/hw_random/k230-rng.c`，上层程序一般通过 Linux `getrandom`。OTP 走 NVMEM provider；设备保护、工厂区和不可逆写入由平台流程管理。AES/HASH/RSA 由 `drivers/crypto/canaan` 接入内核加密框架。可从 `/proc/crypto` 和驱动 probe 检查实现。 |

数据手册里的可编程块还可能没有此 DTB 中的独立 Linux 节点。核对封装、SoC 版本、寄存器手册和 SDK 中的实际驱动再选实现。例如需要 DPU、FFT 或其他专用单元时，先查对应硬件章节和所用 SDK 的公开接口。 [K230 数据手册](https://www.kendryte.com/k230/en/main/00_hardware/K230_datasheet.html)

## 实例一 · GC2093 为什么先查 I²C

AIMaix J1 上 SCL/SDA 到 GPIO48/49 的 I²C0，`reg` 地址区为 `0x91405000`，默认板级设置 100 kHz。J1 PWDN 接 GPIO11，驱动解除 powerdown 后物理电平为高。RESET 经 R7 预留但无贴装，模组内置 24 MHz，VVCAM 的板级配置关闭芯片 MCLK 输出。地址 `0x7e` 在这个模组上按 **7 位地址**使用。在逻辑分析仪显示 8 位传输字节的模式下，写地址字节为 `0xfc`、读为 `0xfd`。详细配置见 [GC2093 板级补丁](../boards/aimaix/0062-vvcam-gc2093-aimaix.patch)。

```text
START · [0x7e + W] · 0x03 · 0xf0 · repeated START · [0x7e + R] · 0x20 · STOP
START · [0x7e + W] · 0x03 · 0xf1 · repeated START · [0x7e + R] · 0x93 · STOP
```

读到 `0x2093` 后再检查 CSI0、VVCAM slot 0、ISP 像素输出和帧计数。I²C 读失败时从 controller probe、引脚复用、供电、PWDN、上拉到地址/ACK 按顺序查。已有 sensor 驱动运行时，诊断读取用 Linux 的组合事务，与驱动共用总线锁。用不同软件分别访问相机寄存器仍需要遵循当前传感器模式和电源状态。 [K230 Linux 摄像头适配](https://www.kendryte.com/k230_linux/en/main/advanced_adaptation_guide/sensor_switch_doc.html)

当前 AIMaix DTS 的 I²C0 选择 Rust 中断传输。在串口用 `/sys/class/i2c-adapter/i2c-0/name` 验证 adapter，通过 `/proc/interrupts` 比较 PLIC 源 21 的计数。 [Rust I²C0 源码与真机验证](rust-i2c0.md) · [控制器目录与重构进度](https://github.com/Rongkangqi/k230_linux_rust/wiki/09-Controller-Catalog)

## 实例二 · AML020T 点亮和出画面的区别

电源、复位、DSI LP 指令能让 LCD 退出睡眠，后面还要满足高速度像素传输、行/帧时序和 DRM 的帧提交。本配置是 480×360、2 lanes、480 Mbps/lane、10 MHz LP 命令时钟。看 `/sys/class/drm/card*-DSI-*/modes` 确认模式，再以 `k230-yolov8 screen-init 0` 单独提交黑场。实时程序启用后用帧计数、检测结果及活动 framebuffer 检验整条路径。 [DSI 时钟补丁](../boards/aimaix/0061-canaan-dsi-panel-clock.patch) · [应用上板步骤](rust-yolov8-aimaix.md)

摄像头可独立运行 `k230-yolov8 camera-probe 2 3` 检查帧长度与内容校验，再单独验证黑场和整链。 [摄像头和显示控制器专题](https://github.com/Rongkangqi/k230_linux_rust/wiki/08-Camera-and-Display-Controllers)
