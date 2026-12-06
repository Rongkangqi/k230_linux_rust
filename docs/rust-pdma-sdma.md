# AIMaix 上的 Rust PDMA 与 SDMA

这两轮在 DongshanPi K230 LPDDR4、GC2093 和 AML020T 上验证。第一轮迁移 PDMA，第二轮在已有的 GSDMA 驱动里接入 SDMA。板上已有的 I²S 音频、GDMA 旋转、MMZ 和 YOLOv8 预览分别有独立测试。[适配计划](dma-adaptation-plan.md)列出了需要一起验收的接口和后续外设。

## 先识别两类搬运

| 路径 | MMIO 和 IRQ | Linux 入口 | 本轮 Rust 的职责 |
| --- | --- | --- | --- |
| PDMA | `0x80804000`，PLIC 203 | DMAEngine slave SG/cyclic，板上接了 I²S TX 和 RX | 通道配置、请求路由、16 字节 LLT、寄存器提交、按通道分类与应答中断 |
| SDMA | GSDMA `0x80800000`，PLIC 140 | 4 个 DMAEngine `DMA_MEMCPY` 通道 | 24 字节线性 LLT、DDR 范围、通道提交、停止、W1C 应答和传输完成 |
| GDMA | 与 SDMA 共用 GSDMA 寄存器和 IRQ | DRM 旋转 | 保留已有 Rust 旋转逻辑。与 SDMA 共享寄存器锁，IRQ 逐来源应答 |

设备树仍提供原有的 PDMA 四元组 `priority, timeout, endian, request`。AIMaix 的 I²S TX 使用请求 20，RX 使用请求 21。DMAEngine 客户端提供总线数据宽度和 burst。PDMA 描述符中每个节点有长度、源地址、目标地址和 next。音频一端是循环缓冲区的 DMA 地址，另一端是固定 FIFO。Rust 对内存侧检查整个范围，对 FIFO 校验固定地址。Linux 的 virt-dma 层保留排队、周期回调、锁和描述符生命周期。

PDMA 的 done、node、pause 和 device timeout 分别位于四组 8 位。所有通道共享一根高电平线。IRQ 先把已经读到的状态写回清除，再按通道解码。只有 done 推进传输。音频测试分别等待 TX 和 RX 实际产生中断，录音还核对 PCM 字节数。

SDMA 在线性模式下用六个 32 位字编码，每个节点 24 字节。源和目标是不同的 DDR 范围，节点已写入一致性内存后，通过 `dma_wmb()` 再写 LLT 基址和启动寄存器。GSDMA 状态寄存器里 SDMA done 是 bits[3:0]，GDMA done 是 bit 18。两条路径分别清自己的 W1C 位。SDMA 只在当前通道传输完成后归还 DMA cookie，并启动队列里的下一笔。收到停止请求时等待手册规定的总线事务排空时间再回收描述符。

源码见 [PDMA Rust](../drivers/k230-memory/pdma.rs) · [SDMA Rust](../drivers/k230-memory/sdma.rs) · [SDMA Linux 接入](../drivers/k230-memory/sdma-linux.c)。寄存器布局见 [K230 TRM 的 SDMA 和 GDMA 章节](https://kendryte-download.canaan-creative.com/developer/k230/HDK/K230%E7%A1%AC%E4%BB%B6%E6%96%87%E6%A1%A3/K230_Technical_Reference_Manual_V0.3.1_20241118.pdf#page=129)。

## 分轮构建和烧录

固定 SDK `7db6f7aa91dc922550f43fc3063317b25f10714e`、Linux `7d4e1f444f461dbe3833bd99a4640e7b6c2cd529`，使用 `k230_canmv_dongshanpi_lpddr4_defconfig`。第一轮是补丁 `0080–0081`，第二轮追加 `0082–0083`。在 WSL Linux 文件系统中为每轮准备单独 SDK 目录，让 Buildroot 应用该轮补丁。环境准备、镜像目录和串口进入下载模式的方法见 [MMZ/GDMA 上板教程](rust-mmz-gdma.md)。

```bash
for driver in pdma sdma; do
    rustc --edition=2021 --test "drivers/k230-memory/$driver.rs" -o "/tmp/k230-$driver"
    "/tmp/k230-$driver"
done
bash scripts/build-image.sh /path/to/wsl-sdk-build 12
```

增量构建时，先把对应的内核补丁应用到已解包的源码，再运行 `make linux-rebuild` 和 `make`。最终镜像为 `images/sysimage-sdcard.img`，通过 LYNX 分轮写入 eMMC。

| 阶段 | 源码提交 | 真机烧录的 SHA-256 |
| --- | --- | --- |
| 基线 | `fe089742e163c8c01d516284bc5e319c99dffc5e` | `0603c962ce95e182cb33e18f08a7542914c6fc8dd3317c87cf04105bea11a70c` |
| PDMA | `8b0641708d9e8f31dab869e8a23a6a9a9df88b7e` | `4b0227f7684677fb2b01a6dbe4580f948b0cde486e18b8fa3f7126a6cea04f6b` |
| PDMA + SDMA | `dff05a0fc5a0d7c0d22292641a8f47c0acd75ca7` | `4b8690a7da7d58455058f8ce04e8c87bd21e5cbed570a870a4a010921c069e4c` |

## 板上验收与复现

先关闭占用 DRM 的持续预览。在同一板上分别回归音频、图形旋转、MMZ、离线推理和实时媒体。`verify-sdma.sh` 只选择 GSDMA 设备导出的 DMAEngine 通道，用 dmatest 校验拷贝结果和保护区域。

```bash
adb push scripts/verify-pdma.sh /tmp/verify-pdma.sh
adb shell 'sh /tmp/verify-pdma.sh'
# 第二轮增加 SDMA 拷贝检查。
adb push scripts/verify-sdma.sh /tmp/verify-sdma.sh
adb shell 'sh /tmp/verify-sdma.sh'
adb push scripts/verify-gdma.sh /tmp/verify-gdma.sh
adb shell 'sh /tmp/verify-gdma.sh'
adb push scripts/verify-mmz.py /tmp/verify-mmz.py
adb shell 'python3 /tmp/verify-mmz.py'
```

离线输入沿用 [MMZ/GDMA 的三组输入](rust-mmz-gdma.md#4-逐轮验证)，用 `verify-inference.py` 保存六组模型和输入组合的输出 SHA-256，再与[本轮基线](verification/pdma-sdma-baseline.tsv)对照。用 `verify-inference-media.sh` 检查 `0x7e → 0x2093`、120 帧采集和两款模型的 DRM 预览。

### 2026-12-06 真机记录

| 用例 | 第一轮 PDMA | 第二轮 PDMA + SDMA |
| --- | --- | --- |
| LYNX 和 eMMC 启动 | 写入成功，根文件系统 `/dev/mmcblk0p2` | 写入成功，根文件系统 `/dev/mmcblk0p2` |
| I²S 48 kHz、双声道、S16_LE | TX `0 → 16`，RX `16 → 32`，录得 384000 字节 | TX `0 → 16`，RX `16 → 32`，录得 384000 字节 |
| SDMA 四通道，dmatest | 第二轮新增用例 | `dma1chan0–3` 每通道 16 次，合计 64 次、0 失败。PLIC 140 `1 → 65` |
| GDMA AR24、NV12 各旋转 90° | PLIC 140 `1 → 2 → 3` | PLIC 140 `65 → 66 → 67` |
| MMZ 4163 字节用例 | 分配、缓存同步、隔离、延迟释放通过 | 同一用例通过 |
| YOLOv8 离线回归 | 6 组输入/模型的张量和检测 CSV 哈希均与基线一致 | 同一 6 组均与基线一致 |
| GC2093 与 AML020T 实时回归 | ID `0x2093`，120 帧，320/640 分别提交 900/60 帧，DRM framebuffer 56/57 切换 | ID `0x2093`，120 帧，320/640 分别提交 900/60 帧，DRM framebuffer 56/57 切换 |

并发测试让 SDMA 四通道各拷贝 2048 次，在拷贝进行时提交 GDMA 的两种旋转。8,192 次拷贝均通过数据校验，两个旋转均完成。共享的 PLIC 140 计数从 8261 增到 16455。要复现，保持 DRM 空闲，在板上运行 `sh /tmp/verify-sdma.sh 2048 &`，等 `/sys/module/dmatest/parameters/run` 显示 `Y`，再在同一个 shell 运行 `sh /tmp/verify-gdma.sh` 并 `wait`。

持续预览验证依据板上的 DSI 480×360 模式、V4L2 样本、DRM 提交计数和活动 framebuffer 轮换。结束测试后重新启动了 YOLOv8n 320 连续预览。
