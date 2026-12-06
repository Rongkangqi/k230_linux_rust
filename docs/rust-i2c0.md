# AIMaix I²C0 的 Rust 内核传输实现

这个改动让 GC2093 与 ISP 服务经 Linux 普通 I²C API 调用 Rust 主控传输。在 AIMaix 的 I²C0 节点加入 `"canaan,k230-i2c-rust", "snps,designware-i2c"`，兼容项让现有 DesignWare 平台驱动负责 probe，同时选中新 Rust 算法。I²C3/4 继续使用各自的 stock 算法。

## 从模型到硅片

1. [engine.rs](../drivers/k230-i2c0/engine.rs) 延伸了 [模拟练习](../labs/dw-i2c) 的 `RegisterIo`。新增真实的读写消息序列、TX/RX FIFO 流控、重复起始、STOP 检查、超时中止和清理。
2. [kernel.rs](../drivers/k230-i2c0/kernel.rs) 用 `#[repr(C)]` 对接 Linux 的 `struct i2c_msg`。它检查目标地址、消息标志和长度，并将 abort source 转成 Linux errno。符号可在构建后的 `System.map` 查到。
3. [0063 补丁](../boards/aimaix/0063-k230-rust-i2c0.patch) 保留 DesignWare 平台、clock/reset、regmap、标准频率时序和运行时电源管理。此 adapter 在同步 `master_xfer` 下由 Linux I²C core 串行执行，C 桥持有运行时 PM 引用和驱动已有的设备锁。Rust 轮询原始状态；这个实例的 C 中断处理器不注册。
4. 在厂商 Linux 6.6.36 中将 freestanding `no_std` Rust 对象链接到内建驱动。目标 `riscv64imac-unknown-none-elf` 使用 LP64 软浮点，和内核 ABI 一致；ABI 与段表可用 `readelf` 核实。`kernel.lds` 先合并 Rust 的独立函数和常量段，使现有内核链接脚本把它们放进正常的 text/rodata。构建无需启用该内核的 `CONFIG_RUST`。
5. 目前只声明 `I2C_FUNC_I2C`，支持同一 7 位目标的非空读写消息。十位地址、SMBus 特殊协议标志、原子上下文和中断传输不在此版的接口内。可继续以这套源代码为起点开发并独立验证。

## WSL 构建和上板

安装 [WSL 构建教程](rust-yolov8-aimaix.md#3-在-wsl-中准备板型并编译镜像) 的 SDK 与工具链。从项目仓库根目录运行。

```bash
export SDK="$HOME/k230_linux_sdk"
rustup target add riscv64gc-unknown-linux-gnu riscv64imac-unknown-none-elf
cargo test --locked --offline --manifest-path drivers/k230-i2c0/Cargo.toml
bash scripts/build-image.sh "$SDK" 12
```

从 stock 镜像升级并复用旧 SDK 构建目录时，先生成新补丁并使用干净的内核构建树。可选用新的固定版本 SDK checkout，或在自己的 Buildroot 工作副本执行 `make -C "$SDK" linux-dirclean` 清除生成的内核树，然后再次运行上述构建脚本。保留上一版已工作的镜像和哈希用于回退。

`sysimage-sdcard.img` 是烧录用的原始镜像，`SHA256SUMS` 带哈希。按 [LYNX 烧录步骤](rust-yolov8-aimaix.md#4-用-lynx-mcp-写入并验证)，在 U-Boot 倒计时中断后执行 `reboot_to_upgrade`，用 eMMC 配方写入，并核对任务结果与输入哈希。登录内核后先查正在运行的驱动，再读 ID。

```sh
tr '\000' '\n' < /proc/device-tree/model
cat /sys/class/i2c-adapter/i2c-0/name
dmesg | grep 'Rust polling master'
gc2093-probe
cat /sys/class/drm/card*-DSI-*/modes
cd /root/app/object_detect_yolov8n
k230-yolov8 live ./yolov8n_640.kmodel 2 0 30
k230-yolov8 live ./yolov8n_320.kmodel 2 0 30
k230-yolov8 live ./yolov8n_320.kmodel 2 0 0
```

最后一条用于持续预览。需要验证活动 framebuffer 时，从另一终端读 `/sys/kernel/debug/dri/0/state`，若 debugfs 未挂载，由 root 执行 `mount -t debugfs debugfs /sys/kernel/debug`。若要测面板实际出光或目标框，请观察板上的屏幕；DRM 侧可客观验证到模式、CRTC 和 framebuffer 扫描源。

## AIMaix 真机记录

- LYNX 写入 K230 eMMC 成功，原始镜像 SHA-256 `36726c2e41120647da99911b0eb794e7ab7262ef11b9ea07343f67023a2110be`。
- Linux 6.6.36 报告 `i2c_designware 91405000.i2c: Rust polling master registered as i2c-0`。运行镜像内自带的探测工具得到 `/dev/i2c-0 address 0x7e: GC2093 chip ID 0x2093`。
- 640 和 320 两个模型均从 `video2` 采集 640×360 帧，向 `card0` 的 480×360 模式各提交 30 帧，均以状态 0 退出。
- 持续预览期间 CRTC 为 `active=1`，DRM framebuffer `57` 和 `58` 均被采样到。并行执行 8 次安全的芯片 ID 读取均得到 `0x2093`，本轮日志未出现 Rust I²C 传输超时。帧和扫描状态通过应用输出与串口检查。
