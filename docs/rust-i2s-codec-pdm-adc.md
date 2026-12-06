# AIMaix 音频与 SARADC 的 Rust 移植

目标板为 DshanPI AIMaix V1.0，核心板为 DongshanPi K230 LPDDR4。板载模拟麦克风走片内 Inno codec，GC2093 和 AML020T 保持原接线。两轮分别构建全镜像并写入 eMMC，每轮重新跑音频、离线推理和实时媒体测试。

## 从板上的线到 Linux 设备

| 路径 | 板上信号和控制器 | Linux 入口 | Rust 负责 |
| --- | --- | --- | --- |
| I²S 放音 | DDR → PDMA 请求 20 → I²S TX FIFO → 片内 codec DAC → 功放和扬声器 | ALSA PCM `hw:CARD=K230I2SINNO,DEV=0` | 格式、时隙和 FIFO 配置，TX/RX 触发与溢出清理 |
| 板载麦克风 | 模拟 MIC1 → codec 音频 ADC → I²S RX FIFO → PDMA 请求 21 → DDR | 同一 ALSA PCM，采集方向 | codec 上电和防爆音时序、ADC/DAC 通路、接口位宽、256× MCLK |
| PDM | 数字数据输入 → CIC、补偿与半带滤波 → 带通道标签的 FIFO → PDMA 请求 33 → DDR | ALSA PCM `hw:CARD=AIMaixPDMTest,DEV=0` | 抽取比与位时钟、PDM 寄存器、按标签恢复声道、PCM 位宽转换 |
| 通用 SARADC | 选通一个模拟输入 → 单次转换 → CPU 读取 12 位码值 → SDMA 搬运一批码值 | IIO `in_voltageN_raw` 和 `in_voltageN_dma_burst_raw` | trim 调整、启动转换、BUSY/DONE 判定及超时 |

模拟麦克风的信号送到 **codec 音频 ADC**。底板原理图使它通过 MIC1 的差分线进入核心板，片内 DAC 的左声道经底板功放驱动扬声器。I²S 负责芯片内部数字音频传输，通用 SARADC 则提供六路独立的电压采样。厂商的 Linux 音频和 ADC 页面给出了两个子系统各自的用户接口。[音频使用说明](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/multimedia/audio.html) · [ADC 使用说明](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/driver/adc.html)

## 第一轮 · I²S 和片内 codec

1. 从设备树的声卡节点顺着 CPU DAI 和 codec phandle 找到各自的驱动。设计检查包括采样频率、时钟主从和位宽。LRCLK 标出采样帧，BCLK 移动每一位，MCLK 提供 codec 的时钟基准。48 kHz 的 256× MCLK 为 12.288 MHz。
2. `hw_params` 把 ALSA 格式交给 Rust，得到时隙、有效精度、DMA 拍宽和 FIFO 配置。配置好的收发通道共用一份 I²S 寄存器窗口。触发时使用同一把锁更新 TX/RX 寄存器，确保停止一侧时另一侧仍能工作。
3. codec 的 Rust 例程按顺序建立模拟偏置、处理电源时序并接通 ADC/DAC。C 侧保留 ASoC 组件注册、mixer 控件、时钟框架和一次性硬件复位。Rust 通过小型 C 桥接调用 Linux `readl/writel`。
4. 每个周期由 PDMA 传输 PCM 缓冲区与 FIFO。PDMA 完成通过 PLIC 源 203，CPU 上的 IRQ 处理交给 DMAEngine 回调，ALSA 再更新 PCM 指针并唤醒应用。软件回环打开两个 PCM 方向，把实际录到的样本衰减后写入播放流。

[I²S Rust](../drivers/k230-audio/i2s.rs) · [codec Rust](../drivers/k230-audio/codec.rs) · [ASoC 接入补丁](../boards/aimaix/0084-k230-i2s-codec-rust.patch) · [PDMA 描述符和中断](rust-pdma-sdma.md)

## 第二轮 · PDM、循环 PDMA 和 SARADC

以 PDM 的 48 kHz、64× 为例，片内 PDM 时钟为 3.072 MHz。PDM 驱动准备环形缓冲区后，先打开接收和抽取链，等 FIFO 达到门限，然后在 ALSA START 时启用循环 PDMA。FIFO 停止用清空位，PDMA 停止后通过 DMAEngine 同步等待已发出的回调退出。

DMA 写入原始环形缓冲区，每个 32 位字含 4 位通道标签和 24 位 PCM。Rust 发现标签乱序时从下一个声道 0 重新对齐，每组声道齐备后按 S16_LE、S24_LE 或 S32_LE 写入 ALSA 缓冲区。C 更新缓冲区指针并仅在整周期完成时通知 ALSA。S24_LE 在 ALSA 内存中是 32 位容器。

AIMaix 的 PDM 测试节点保留 IO27/28 内部路由，并省略外部引脚复用。IO26、IO27、IO28 在底板上还有 LED 或按键用途。本次验证从片内接收器、FIFO、PDMA 到 ALSA 的数据流，外接数字麦克风的声学采集等待实际模块接线。

SARADC 由 IIO 兼容入口继续提供 `raw`。Rust 在每次转换前先撤下 START 并选通当前通道，再等待 2 µs 后置位 START。上板密集采样曾出现转换超时。测到超时后的配置寄存器只保留通道号，BUSY 和 DONE 均为 0，PLIC 140 也未推进，故定位在 SDMA 提交前。驱动轮询后只在 ADC 空闲且没有结果时重新产生启动边沿，单次读最多尝试 4 次。BUSY 始终为 1 则直接报告超时。

新增 `dma_burst_raw` 连续触发 64 次 Rust 单次转换，将码值写入一致性源缓冲区，再提交 SDMA DDR→DDR 拷贝。驱动检查 PLIC 140 对应的 DMA 完成回调，逐字节核对目标缓冲区，最后输出 64 个 12 位码值。DMA 等待超时会终止并同步传输。SARADC 的原生外设请求、连续采样触发与 FIFO 握手需要寄存器资料及接入验证，当前 DMA 部分从内存中的采样结果开始。

[PDM Rust 寄存器配置](../drivers/k230-audio/pdm-hw.rs) · [PDM Rust 帧重组](../drivers/k230-audio/pdm.rs) · [SARADC Rust](../drivers/k230-audio/adc.rs) · [ASoC/IIO/DTS 接入补丁](../boards/aimaix/0086-k230-pdm-adc-rust.patch)

## 分开构建、烧录和回归

使用 WSL Linux 文件系统、SDK `7db6f7aa91dc922550f43fc3063317b25f10714e`、Linux `7d4e1f444f461dbe3833bd99a4640e7b6c2cd529` 及 `k230_canmv_dongshanpi_lpddr4_defconfig`。第一轮补丁为 0084–0085，第二轮追加 0086–0087。各轮用对应 Git 提交和独立 SDK 构建目录，构建脚本会检查相关 Rust 符号确实链接到内核。脚本生成的 `output/k230_canmv_dongshanpi_lpddr4_defconfig/images/sysimage-sdcard.img` 即烧录文件。

```bash
for part in i2s codec pdm-hw pdm adc; do
    rustc --edition=2021 --test "drivers/k230-audio/$part.rs" -o "/tmp/k230-$part-test"
    "/tmp/k230-$part-test"
done
bash scripts/build-image.sh /path/to/wsl-sdk-build 12
```

第一轮检出对应提交后，单元测试列表只包含 `i2s codec`。如果重用已解包的 Buildroot 内核，先应用本轮补丁，再执行 `make -j12 linux-rebuild` 和 `make -j12`。串口进入下载模式、LYNX 烧录命令和基线输入的来源见[板级构建与回归](rust-mmz-gdma.md)。

| 阶段 | Git 源码提交 | eMMC 烧录镜像 SHA-256 |
| --- | --- | --- |
| 音频迁移前的 PDMA/SDMA 基线 | `ef12747d040ac2146984d64ddb8ebe5b3f0b68b9` | `4b8690a7da7d58455058f8ce04e8c87bd21e5cbed570a870a4a010921c069e4c` |
| 第一轮 I²S + codec | `6b99d389ef2e83afdf1103de85c56481ee2b80a0` | `38e5904edc5b8f83e1369ff05f5e0db4b35383235be798a69731bb819cf07233` |
| 第二轮加入 PDM + SARADC | `3c6fd5ba4f20c2136eef04c3cf101a1a7716b1e3` | `2ef84d44ffa40a7791bb1c5535c9cb0f20c45fe44266086d4e10557f0c3b715a` |

每轮烧录后确认启动介质、日志中的 Rust 路径和 ALSA 声卡。运行定长播放、录音、衰减后的实时回环，并记录 PLIC 203。第一轮跳过第二条脚本。

```bash
adb shell 'cat /proc/cmdline; dmesg | grep "K230 Rust"; cat /proc/asound/cards'
adb push scripts/verify-i2s-codec.py /tmp/verify-i2s-codec.py
adb shell 'python3 /tmp/verify-i2s-codec.py'
adb push scripts/verify-pdm-adc.py /tmp/verify-pdm-adc.py
adb shell 'python3 /tmp/verify-pdm-adc.py --adc-rounds 100'
```

媒体回归前先退出占用 DRM 的持续预览。固定输入为 ramp、tiles 和 bus 场景，每种输入比对 320、640 两款模型产生的张量及检测 CSV SHA-256。两轮使用同一份 [6 组推理基线](verification/pdma-sdma-baseline.tsv)。实时回归使用 GC2093 的 Linux 7 位地址 `0x7E`，线上写/读地址字节分别为 `0xFC` 和 `0xFD`，在运行预览时再次确认芯片 ID `0x2093`。

```bash
adb push bus-640x360.rgb /tmp/bus-640x360.rgb
adb push scripts/verify-inference.py /tmp/verify-inference.py
adb shell 'python3 /tmp/verify-inference.py --scene /tmp/bus-640x360.rgb'
adb push scripts/verify-inference-media.sh /tmp/verify-inference-media.sh
adb shell 'sh /tmp/verify-inference-media.sh'
```

### 2026-12-06 真机记录

| 用例 | 第一轮 I²S + codec | 第二轮加入 PDM + SARADC |
| --- | --- | --- |
| LYNX 和 eMMC 启动 | 写入成功，根文件系统 `/dev/mmcblk0p2` | 写入成功，根文件系统 `/dev/mmcblk0p2` |
| ALSA 48 kHz、双声道、S16_LE | 播放 733 Hz 测试 PCM、录音、实时软件回环各 2 秒。录音与回环各 384000 字节。PLIC 203 为 `0→17→33→66` | 同一用例通过，PLIC 203 为 `0→17→33→66` |
| PDM 内部 FIFO → PDMA → ALSA | 第二轮新增用例 | S16_LE 384000 字节，S24_LE 和 S32_LE 各 768000 字节。PLIC 203 为 `66→90→137→184` |
| 六路 SARADC 与 SDMA | 第二轮新增用例 | 600 次直接读取、600 批 SDMA，每批 64 点、总计 38400 点。PLIC 140 为 `1→601`，目标缓冲区逐字节校验通过 |
| YOLOv8 固定输入 | 六组张量和检测 CSV 的 SHA-256 与基线一致 | 六组均一致 |
| GC2093 和 AML020T 实时回归 | `0x7E → 0x2093`，120 帧的校验值各不相同，YOLOv8n 320/640 提交 900/60 帧，DRM framebuffer 57/58 切换 | 同一用例通过，预览期间再次读到 `0x2093` |

第一轮 4 项、第二轮新增 6 项 Rust 单元测试通过。PCM 验收统计采样和缓冲搬运。软件回环由 ALSA 采集并送入播放流，扬声器出声和模拟失真需要独立的声学测量。完成回归后恢复 YOLOv8n 320 持续预览，复查 GC2093 ID、DSI 480×360 和活动 framebuffer。
