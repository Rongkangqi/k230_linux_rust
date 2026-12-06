# AIMaix I²C0 的 Rust 内核传输实现

这个改动让 GC2093 与 ISP 服务经 Linux 普通 I²C API 调用 Rust 主控传输。在 AIMaix 的 I²C0 节点加入 `"canaan,k230-i2c-rust", "snps,designware-i2c"`，兼容项让现有 DesignWare 平台驱动负责 probe，同时选中新 Rust 算法。I²C3/4 继续使用各自的 stock 算法。

## 从模型到硅片

1. [engine.rs](../drivers/k230-i2c0/engine.rs) 延伸了 [模拟练习](../labs/dw-i2c) 的 `RegisterIo`。由硬中断推进读写消息、TX/RX FIFO 流控、重复起始和 STOP；使用 masked status 区分共享中断，先保存 TX_ABRT 源再确认。
2. [kernel.rs](../drivers/k230-i2c0/kernel.rs) 用 `#[repr(C)]` 对接 Linux 的 `struct i2c_msg`。它检查目标地址、消息标志和长度，并将 abort source 转成 Linux errno。符号可在构建后的 `System.map` 查到。
3. [0063 补丁](../boards/aimaix/0063-k230-rust-i2c0.patch) 保留 DesignWare 平台、clock/reset、regmap、标准频率时序和运行时电源管理。Linux I²C core 串行执行同步 `master_xfer`。C 桥注册 PLIC IRQ，发布 Rust 请求后在 completion 等待。处理进程结束前撤下请求、屏蔽设备中断并调用 `synchronize_irq()`，保证栈请求和读写缓冲仍然有效。 [I²C0 到 C908 的中断路径](https://github.com/Rongkangqi/k230_linux_rust/wiki/07-I2C0-PLIC-C908)
4. 在厂商 Linux 6.6.36 中将 freestanding `no_std` Rust 对象链接到内建驱动。目标 `riscv64imac-unknown-none-elf` 使用 LP64 软浮点，和内核 ABI 一致；ABI 与段表可用 `readelf` 核实。`kernel.lds` 先合并 Rust 的独立函数和常量段，使现有内核链接脚本把它们放进正常的 text/rodata。构建无需启用该内核的 `CONFIG_RUST`。
5. 当前声明 `I2C_FUNC_I2C`，支持同一 7 位目标的非空普通读写消息。十位地址、SMBus 扩展、原子上下文与 GPIO 总线恢复还需各自适配和验证。

## WSL 构建和上板

安装 [WSL 构建教程](rust-yolov8-aimaix.md#3-在-wsl-中准备板型并编译镜像) 的 SDK 与工具链。从项目仓库根目录运行。

```bash
export SDK="$HOME/k230_linux_sdk"
rustup target add riscv64gc-unknown-linux-gnu riscv64imac-unknown-none-elf
cargo test --locked --offline --manifest-path drivers/k230-i2c0/Cargo.toml
bash scripts/build-image.sh "$SDK" 12
```

从 stock 或 Rust 轮询镜像升级时，使用干净的内核构建树。可选用新的固定版本 SDK checkout，或在自己的 Buildroot 工作副本执行 `make -C "$SDK" linux-dirclean` 清除生成的内核树，然后再次运行上述构建脚本。保留上一版已工作的镜像和哈希用于回退。

`sysimage-sdcard.img` 是烧录用的原始镜像，`SHA256SUMS` 带哈希。按 [LYNX 烧录步骤](rust-yolov8-aimaix.md#4-用-lynx-mcp-写入并验证)，在 U-Boot 倒计时中断后执行 `reboot_to_upgrade`，用 eMMC 配方写入，并核对任务结果与输入哈希。登录内核后先查正在运行的驱动，再读 ID。

```sh
tr '\000' '\n' < /proc/device-tree/model
cat /sys/class/i2c-adapter/i2c-0/name
dmesg | grep 'Rust IRQ master'
grep '91405000.i2c' /proc/interrupts
gc2093-probe
grep '91405000.i2c' /proc/interrupts
cat /sys/class/drm/card*-DSI-*/modes
k230-yolov8 camera-probe 2 3
k230-yolov8 screen-init 0
cd /root/app/object_detect_yolov8n
k230-yolov8 live ./yolov8n_640.kmodel 2 0 30
k230-yolov8 live ./yolov8n_320.kmodel 2 0 30
k230-yolov8 live ./yolov8n_320.kmodel 2 0 0
```

最后一条用于持续预览。需要验证活动 framebuffer 时，从另一终端读 `/sys/kernel/debug/dri/0/state`，若 debugfs 未挂载，由 root 执行 `mount -t debugfs debugfs /sys/kernel/debug`。若要测面板实际出光或目标框，请观察板上的屏幕；DRM 侧可客观验证到模式、CRTC 和 framebuffer 扫描源。

## 中断版 AIMaix 实测

LYNX 写入 K230 eMMC 成功。已烧录原始镜像 SHA-256 为 `c5afce60db0ae3dfd44acf39a56b144a440159c55c0d324b34af683632368bff`。

```text
K230 Rust DesignWare I2C (IRQ)
Rust IRQ master registered as i2c-0 (Linux IRQ 94)
 94:          0  SiFive PLIC  21 Level     91405000.i2c
/dev/i2c-0 address 0x7e: GC2093 chip ID 0x2093
 94:          6  SiFive PLIC  21 Level     91405000.i2c
```

`camera-probe 2 3` 收到 3 帧，每帧 `691200` 字节，三个内容校验值不同。`screen-init 0` 成功提交 480×360 黑场。YOLOv8 的 320 和 640 模型分别从 `video2` 向 `card0` 提交 30 帧，两个进程均返回 0。完成后 PLIC 的 I²C0、CSI0 和 VO 计数均有增长，测试中未出现 Rust I²C IRQ transfer timeout。

开启 320 模型持续预览后，DRM 的 framebuffer `57/58` 轮换，CRTC `active=1`。预览期间 8 次读取都得到 `0x2093`，I²C0 在该采样窗口从 `1794` 增至 `1842`。

## 前一版 Rust 轮询真机记录

- LYNX 写入 K230 eMMC 成功，原始镜像 SHA-256 `36726c2e41120647da99911b0eb794e7ab7262ef11b9ea07343f67023a2110be`。
- Linux 6.6.36 报告 `i2c_designware 91405000.i2c: Rust polling master registered as i2c-0`。运行镜像内自带的探测工具得到 `/dev/i2c-0 address 0x7e: GC2093 chip ID 0x2093`。
- 640 和 320 两个模型均从 `video2` 采集 640×360 帧，向 `card0` 的 480×360 模式各提交 30 帧，均以状态 0 退出。
- 持续预览期间 CRTC 为 `active=1`，DRM framebuffer `57` 和 `58` 均被采样到。并行执行 8 次安全的芯片 ID 读取均得到 `0x2093`，本轮日志未出现 Rust I²C 传输超时。帧和扫描状态通过应用输出与串口检查。
