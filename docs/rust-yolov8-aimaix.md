# DongshanPi K230 LPDDR4 上的 Rust YOLOv8n

目标链路是 **GC2093 → VVCAM/ISP → AI2D → KPU → Rust 后处理 → AML020T**。本文记录如何从 SDK 的 C++ 示例起步、在 WSL 回放比较、把 Rust 应用打进 Linux 镜像，以及使用 LYNX 烧录。

当前镜像的传感器、CSI/VVCAM 和 AML020T Rust 驱动分两轮完成，实测日志、镜像校验值与复现入口见 [媒体驱动迁移](rust-media.md)。

## 本次真机验证

- AIMaix 镜像经 LYNX 写入 K230 eMMC 并完成重启。实测原始镜像 SHA-256 为 `84f1d2847954bb6a5fcbed6406dcc8bbab2e294c7c48726b965f51569974eef0`。重新构建时使用新产物的 `SHA256SUMS`。
- 板子从 eMMC 启动后，在 `/dev/i2c-0` 的 `0x7E` 读到芯片 ID `0x2093`。ISP 日志确认 `i2c addr 0x7e, chip_clk 0`。
- Rust YOLOv8n 的 320 和 640 模型均使用 `/dev/video2` 取 640×360 帧，在 AML020T 的 480×360 DRM 模式下分别完成 30 帧采集、KPU 推理和提交，退出码均为 0。640 模型在这组实时帧中输出了检测框。
- WSL 和 QEMU 的 12 组回放均与 SDK C++ 输出一致。单帧推理仍可用 `still-rgb` 验证。

## 1. 先固定能对照的版本

| 项目 | 版本或路径 |
| --- | --- |
| Linux SDK | `7db6f7aa91dc922550f43fc3063317b25f10714e` |
| WSL 构建环境 | Ubuntu 24.04、Buildroot 2025.02.1、Xuantie GCC V3.0.2、nncase 2.11.0 |
| 板型配置 | `k230_canmv_dongshanpi_lpddr4_defconfig` |
| U-Boot DDR 选择 | `CONFIG_CANMV_DONGSHANPI_LPDDR4_2667=y` |
| 原版检测入口 | `buildroot-overlay/package/ai_demo/object_detect_yolov8n/main.cc` |
| 原版检测与 NMS | `buildroot-overlay/package/ai_demo/object_detect_yolov8n/ob_det.cc` |
| 模型 | SDK 自带 `yolov8n_320.kmodel` 或 `yolov8n_640.kmodel`，80 类 |
| 屏幕 | AML020T 480×360，双通道 MIPI DSI，480 Mbps/lane，10 MHz LP 命令时钟 |

原版的 `object_detect_yolov8n` 采用直接 resize，输入为 NCHW uint8，输出为 `[1, 84, N]` float32。先固定张量格式、分数阈值、坐标缩放和 NMS，再换实现。SDK 这个版本的 NMS 会按分数从低到高筛选，且跨类别抑制。Rust 移植复现该逻辑，便于用同一个输入比较结果。相同置信度时 Rust 稳定排序，C++ `std::sort` 对同分顺序没有稳定性保证。

参考 [Linux SDK](https://github.com/kendryte/k230_linux_sdk/tree/7db6f7aa91dc922550f43fc3063317b25f10714e) 与 [Rust Anything](https://github.com/erkamyaman/rust-anything) 的逐步替换和行为回放方法。

## 2. 从一段容易验证的逻辑开始

1. `apps/yolov8/src/detect.rs` 逐候选读取 4 个坐标和 80 个类别分数。把坐标按原示例的独立 X/Y 比例映射到输入帧，使用整数框计算 IoU，再输出类别、置信度和坐标。
2. `apps/yolov8/src/main.rs` 提供 `replay`。它读取小端 float32 张量并输出 CSV，因此可在 WSL 中执行。
3. `scripts/replay-sdk.py` 从上述 SDK 文件提取原版 `post_process`、`nms_boxes`、`get_iou_value` 编译。小型适配器只提供这些函数用到的 OpenCV 数据类型与连续分数列的 `minMaxLoc` 行为。两边读同一张量，逐字节比较 CSV。12 组用例覆盖重叠框、跨类抑制、等于阈值和固定种子的有效张量。
4. `apps/yolov8/src/board.rs` 接管参数、生命周期、逐帧循环、结果和绘图。C ABI 封装 `apps/yolov8/native/k230.cc` 接入 SDK 的 V4L2、DRM、MMZ 和 nncase AI2D/KPU。收帧后复制 RGB 平面并立即归还 V4L2 缓冲区，使用 DRM 双缓冲显示。按 Ctrl+C 停止。
5. SDK 的 `vo_init` 黑场功能也移植为 `screen-init`，可以在启动摄像头和 KPU 之前单独点屏。Rust 按 DRM 返回的 stride 填充 NV12 的 Y 和 UV 平面，经同一 DRM 封装提交。

在 WSL 的仓库根目录运行。回放脚本需要 `g++`、Python 3 和下节准备的固定版本 SDK 源码。

```bash
REPO="$PWD"
SDK="$HOME/k230_linux_sdk"
export CARGO_TARGET_DIR="$HOME/k230-rust-host-target"
cd "$REPO/apps/yolov8"
cargo fmt --check
cargo test --locked --offline
cargo clippy --offline --all-targets -- -D warnings
cargo build --locked --offline
python3 "$REPO/scripts/replay-sdk.py" "$SDK" "$CARGO_TARGET_DIR/debug/k230-yolov8"
```

## 3. 在 WSL 中准备板型并编译镜像

Linux SDK 在 WSL 的 ext4 文件系统中编译。以下命令从仓库根目录开始，`SDK` 为单独的 Linux 路径。官方工具链为 Xuantie GCC V3.0.2。通过 [rustup](https://rustup.rs/) 在 WSL 安装 Rust 1.88 或更新版，并下载 `riscv64gc-unknown-linux-gnu` 目标。板上使用 SDK 的 glibc 和厂商库。

```bash
REPO="$PWD"
SDK="$HOME/k230_linux_sdk"
export PATH="$HOME/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
git init "$SDK"
git -C "$SDK" remote add origin https://github.com/kendryte/k230_linux_sdk.git
git -C "$SDK" fetch --depth=1 origin 7db6f7aa91dc922550f43fc3063317b25f10714e
git -C "$SDK" switch --detach FETCH_HEAD
sudo make -C "$SDK" toolchain_and_depend
rustup target add riscv64gc-unknown-linux-gnu riscv64imac-unknown-none-elf
bash "$REPO/scripts/build-image.sh" "$SDK" 12
```

`build-image.sh` 检查 SDK HEAD，下载并校验 AML020T 命令表，运行板级准备脚本，再构建应用与镜像。已有固定版本 SDK 和工具链时从最后一条继续。更改过补丁的旧 SDK 产物可能继续使用早先展开的内核源码，建议在单独的 SDK checkout 首次编译。U-Boot 选 LPDDR4-2667。Linux DTS 沿用普通 DongshanPi 的 eMMC 和内存布局，摄像头按 AIMaix 的 J1 线路配置。AML020T 通过 Linux `canaan,universal` 驱动使用参考源的 DCS 命令、像素时序和 lane rate。内核补丁设置 480 Mbps/lane、10 MHz LP 命令时钟，给 DWC 逃逸时钟保留最小二分频。 [AML020T 面板源](https://github.com/canmv-k230/mpp/blob/af781f14b8b559eeec1a9821a485bd001a014a65/kernel/connector/src/panels/mipi_aml020t.c)

### AIMaix 的 GC2093 线路

| 信号 | 本版配置 |
| --- | --- |
| J1 时钟对、数据对 | 物理 CSI0，VVCAM slot 0 |
| J1 SCL、SDA | I2C0，GPIO48、GPIO49，100 kHz |
| I2C 地址 | 7 位 `0x7E`，读取 `0x03F0`、`0x03F1` 验证 `0x2093` |
| J1 PWDN | GPIO11，设备树使用 `GPIO_ACTIVE_LOW`，VVCAM 解除 powerdown 时输出物理高电平 |
| J1 RESET | 原理图的串联 R7 为 0R_NC |
| MCLK | 摄像头模组内置 24 MHz，使用 VVCAM 的外部晶振模式 |

线路依据为 AIMaix 底板图第 4、6 页、K230 LPDDR4 核心板图及摄像头模组图。板上对 GPIO11 的两个电平做了对照，物理高电平时 `0x03F0`、`0x03F1` 分别返回 `0x20`、`0x93`，拉低后两个读操作均失败。VVCAM 的 GC2093 地址探测直接读芯片 ID，初始化阶段也使用该结果。现场可在 `/dev/i2c-0` 上用 `i2ctransfer -a -y 0 w2@0x7e 0x03 0xf0 r1` 诊断，`-a` 让工具允许使用保留地址段内的 `0x7E`。

第一次 `make` 准备 SDK 的编译产物与 staging。第二次用 rootfs overlay 将 `/usr/bin/k230-yolov8` 打入镜像。原版示例和模型同时在 `/root/app/object_detect_yolov8n/`，可在板上逐个运行作基线。SDK 的分区镜像位于以下目录。

```text
output/k230_canmv_dongshanpi_lpddr4_defconfig/images/sysimage-sdcard.img
output/k230_canmv_dongshanpi_lpddr4_defconfig/images/sysimage-sdcard.img.gz
```

文件名沿用 SDK 的 `sdcard` 命名，嘉楠将其用于 SD/eMMC。烧录前对 Windows 侧的实际输入文件计算 SHA-256。 [官方构建目录与镜像说明](https://www.kendryte.com/k230_linux/en/main/app_develop_guide/other/sdk_description.html)

上面的真机记录来自此前烧录验证的构建。当前镜像的 Rust I²C0、GC2093 和 YOLOv8 新一轮真机结果见 [I²C0 构建及验证](rust-i2c0.md)。

## 4. 用 LYNX MCP 写入并验证

本机服务为 `http://127.0.0.1:8766/mcp`。认证通过请求的 Authorization bearer header 传递。凭据由操作者提供。

1. 调用 `lynx_ports`，确认 `USB 端口 2` 的选中目标为 `K230 · eMMC`，且 `agentFlash` 为 true。
2. 在 COM9 以 115200 8N1 检查提示符。兼容 RT-Smart `msh />` 可执行 `reboot_to_upgrade`。本镜像运行 Linux 时，重启并在 COM9 中断 U-Boot 倒计时，再从 `K230#` 执行 `reboot_to_upgrade`。调用 `lynx_detect`，要求原端口仅匹配一个设备。
3. `lynx_flash` 的 `port` 为 `USB 端口 2`，`image` 为解压后镜像的 Windows 绝对路径。保留任务 ID，直到 `lynx_job` 返回终态。对照记录中的镜像 SHA-256，再检查串口启动日志。
4. USB BootROM 要先运行与 DDR 和 eMMC 匹配的下载 loader。若任务停在 loader 握手，按 LYNX 的操作员界面检查目标配方的 loader。 [嘉楠 K230 Loader 说明](https://www.kendryte.com/k230/en/v1.6/01_software/pc/burntool/K230_SDK_Burntool_User_Guide.html#how-to-develop-the-k230-burning-tool-loader-bin)

`scripts/flash-lynx.ps1` 实现了上述 MCP 调用。在 PowerShell 进程环境中设置 `LYNX_MCP_TOKEN`，然后从仓库根目录执行。第一条只做端口和镜像预检，第二条写入。

```powershell
.\scripts\flash-lynx.ps1 -Image 'C:\path\sysimage-sdcard.img' -Port 'USB 端口 2'
.\scripts\flash-lynx.ps1 -Image 'C:\path\sysimage-sdcard.img' -Port 'USB 端口 2' -Write
```

## 5. 板上跑 30 帧，再持续运行

```sh
cat /proc/device-tree/model
uname -m
ls -l /dev/video* /dev/dri/card*
for node in /sys/class/video4linux/video*; do echo "$node"; cat "$node/name"; done
cat /sys/class/drm/card*-DSI-*/modes
pidof isp_media_server
k230-yolov8 screen-init 0
k230-yolov8 camera-probe 2 3
cd /root/app/object_detect_yolov8n
k230-yolov8 live ./yolov8n_320.kmodel 2 0 30 /tmp/yolov8-run
k230-yolov8 live ./yolov8n_320.kmodel 2 0 0
```

命令中的 `2` 和 `0` 分别是本次真机的 `vvcam-video.0.1` 和 DRM card 编号。请根据上面的枚举确认。ISP 服务默认由 `/etc/init.d/S31canaan_isp` 启动，日志在 `/tmp/isp.err.log`。若 DRM 无可用 plane，先结束占用同一 DRM 的原版应用。成功条件是终端打印 30 帧、屏幕持续更新，镜头前出现合适物体时显示框。无目标时仍应持续显示相机画面。

还可以用 `still-rgb` 在板上单独验证 AI2D 和 KPU。输入是 640×360 的 8 位 RGB 平面，依次保存 R、G、B，每平面 230400 字节。可以在主机用 Pillow 读取 SDK 的 `bus.jpg`、转换为 RGB 并调整到 640×360，将 `image.split()` 三个通道的 `tobytes()` 连接为文件。把输入送上板后运行：

```sh
k230-yolov8 still-rgb ./yolov8n_320.kmodel bus-640x360.rgb bus-output.f32
```

本次在真机得到 3 个 person 框及 1 个 bus 框，bus 分数为 0.860352。把输出张量拉回 WSL，用 `replay` 得到同样的四条 CSV 记录。

板上录制生成 `frame-00000.f32` 和对应 CSV。把文件拷回 WSL 用同一模型、分辨率和阈值复放。用 640 模型时把 320 改为 640。

```bash
"$CARGO_TARGET_DIR/debug/k230-yolov8" replay frame-00000.f32 320 640 360 80 0.5 0.6 > replay.csv
diff -u frame-00000.csv replay.csv
```

## 6. 继续迁移 SDK 中的应用

当前实现覆盖 `object_detect_yolov8n` 的实时检测流和张量回放，以及 `vo_init` 的 DSI 黑场功能。SDK 中的图片输入、OpenCV 文本标注和其他可执行应用各有独立入口和输出契约，逐个记录后再替换。可从同类 AI Demo 入手，依次把类别通道、坐标、掩码或关键点等模型输出规则提取到 Rust。网络及音频应用则先固定线协议、码流、时序和错误码。每次迁移保留原版作为参考，回放全部样本并在板上过一轮真实输入后，再调整启动入口。

| SDK 入口 | 下一步要记录的基线 |
| --- | --- |
| `package/ai_demo/segment_yolov8n` | 张量形状、类别与掩码面积、轮廓坐标 |
| `package/ai_demo/bytetrack` | 按帧记录检测输入、轨迹 ID 与消失、重现时序 |
| `package/yolo` | 逐个模型及任务模式的 CLI、图像输出和模型结果 |
| `package/audio_rec_play` | PCM 样本格式、采样率、通道、退出和错误 |
| `package/camera_rtsp_demo`、`package/camera_webrtc_demo` | 流协商、分辨率、时间戳、掉线重连与退出 |
| `package/helloworld_cmake/src/` | 各可执行入口的退出码、输出和硬件操作 |
