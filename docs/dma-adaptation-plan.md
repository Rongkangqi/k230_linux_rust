# K230 DMA 适配计划

| 顺序 | 本轮范围 | 上板验收 |
| --- | --- | --- |
| 1. PDMA | 保留 DMAEngine 和设备树四元组。用 Rust 编码通道配置、16 字节 LLT，发布描述符，识别各通道的中断。 | I²S 播放和录音走现有 TX/RX 请求，检查 PLIC 203 增量和实际 PCM 字节数。 |
| 2. SDMA | 在现有 GSDMA 驱动内接入四个 SDMA 通道。Rust 处理内存拷贝 LLT、提交、应答和停止。共用同一 MMIO 窗口、IRQ 和电源域。 | Linux DMAEngine dmatest 验证拷贝内容，同时核对 PLIC 140、既有 GDMA 旋转和 I²S PDMA。 |
| 3. 整板回归 | 每轮生成单独镜像并烧录。已有 MMZ、AI2D、KPU、VVCAM、DRM/DSI 使用当前镜像作为基线。 | 核对固定输入推理 SHA-256、GC2093 采集和 AML020T 上的 YOLOv8 预览。 |

## 后续依赖与验收顺序

1. **I²S 与片内 codec。** 本轮通过现有 PCM 路径验证 PDMA。后续移植 I²S/ASoC 时保留 TX/RX 请求号、FIFO 宽度、maxburst、MCLK 和启动/停止次序。再用已知音源或回环量化音频结果。
2. **PDM、ADC 和其他 PDMA 客户端。** 先核对底板是否接线、设备树是否启用，再提供实际 FIFO 和请求线验证。UART、I²C 和 JAMLINK 的请求号可查手册，启用 DMA 前仍需确认 Linux 客户端配置。I²C0 的 GC2093 路径继续通过已验证的中断传输工作。
3. **SDMA 的其他模式。** 用 DMAEngine 标准 memcpy 建立线性拷贝基线后，按消费者需求接入二维取行、固定值填充或解压联动。二维测试需校验源步长、目标紧凑布局和保护区。
4. **归入各子系统的专用 DMA。** eMMC/SDHCI ADMA、USB 控制器 DMA、CSI/ISP 的捕获 DMA 和 VO 扫描属于各自子系统。后续按实际驱动和硬件连接逐个验收，使用固定数据、错误恢复和长时间运行作为准入条件。
