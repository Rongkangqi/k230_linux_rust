# K230 DMA 适配计划

| 顺序 | 本轮范围 | 上板验收 |
| --- | --- | --- |
| 1. PDMA | 保留 DMAEngine 和设备树四元组。用 Rust 编码通道配置、16 字节 LLT，发布描述符，识别各通道的中断。 | I²S 播放和录音走现有 TX/RX 请求，检查 PLIC 203 增量和实际 PCM 字节数。 |
| 2. SDMA | 在现有 GSDMA 驱动内接入四个 SDMA 通道。Rust 处理内存拷贝 LLT、提交、应答和停止。共用同一 MMIO 窗口、IRQ 和电源域。 | Linux DMAEngine dmatest 验证拷贝内容，同时核对 PLIC 140、既有 GDMA 旋转和 I²S PDMA。 |
| 3. 整板回归 | 每轮生成单独镜像并烧录。已有 MMZ、AI2D、KPU、VVCAM、DRM/DSI 使用当前镜像作为基线。 | 核对固定输入推理 SHA-256、GC2093 采集和 AML020T 上的 YOLOv8 预览。 |

以上三项已在 AIMaix 验证。逐轮镜像、结果和复现命令见 [PDMA/SDMA 真机记录](rust-pdma-sdma.md)。

## 后续依赖与验收顺序

1. **I²S、片内 codec、PDM 和 SARADC。** 已迁移音频和单次转换逻辑。验收覆盖 PCM 录放回环、PDM 循环 PDMA，以及 SARADC 样本的 SDMA 批量搬运。外接数字麦克风和 SARADC 原生请求线的验收条件见 [音频与 SARADC 真机记录](rust-i2s-codec-pdm-adc.md)。
2. **其他 PDMA 客户端。** UART、I²C 和 JAMLINK 的请求号可查手册，启用 DMA 前逐个确认底板接线、Linux 客户端和 FIFO 配置。I²C0 的 GC2093 路径继续通过已验证的中断传输工作。
3. **SDMA 的其他模式。** 用 DMAEngine 标准 memcpy 建立线性拷贝基线后，按消费者需求接入二维取行、固定值填充或解压联动。二维测试需校验源步长、目标紧凑布局和保护区。
4. **归入各子系统的专用 DMA。** eMMC/SDHCI ADMA、USB 控制器 DMA、CSI/ISP 的捕获 DMA 和 VO 扫描属于各自子系统。后续按实际驱动和硬件连接逐个验收，使用固定数据、错误恢复和长时间运行作为准入条件。

| 接入前核对 | 可复现的验收件 |
| --- | --- |
| 设备树的 compatible、寄存器、时钟、电源域和中断号能对应到实际 Linux 驱动 | DTB 节点、probe 日志、`/proc/interrupts` 前后计数 |
| 请求线、方向、FIFO 宽度和 burst 与外设配置相符 | 音频用已知采样格式和周期，串口或 JAMLINK 用固定载荷与回环 |
| DMA 地址、缓存维护和所有权受同一套契约约束 | 对比缓冲区与保护区，在真实消费者上测取消、重新启动和并发 |
| 现有采集、推理和显示能继续工作 | 固定输入哈希及独立板上媒体回归 |
