# AIMaix 已编译设备树索引

从实际 AIMaix 镜像的 DTB 导出。包括 /soc 的直接子节点、sysctl/security 子节点及 DSI 面板。
直接子节点的 reg 使用「起址 + 长度」，较深节点显示未经地址翻译的原始单元。
中断列为 DT 原始十六进制单元，需按中断控制器的 #interrupt-cells 解码。例如 I²C0 的 0x15 0x4 在本板表示 PLIC 源 21，电平高有效。
status 缺省按 okay 显示。probe 结果和连线情况需在设备上检查。

在仓库根目录执行 `python3 scripts/dtb-inventory.py <path-to-dtb>` 可重新生成本表。
接入流程见[控制器指南](controllers.md)。

| 节点 | compatible | reg | 中断 | status |
| --- | --- | --- | --- | --- |
| `/soc/interrupt-controller@f00000000` | `canaan,k230-plic thead,c900-plic` | `0xf00000000 + 0x4000000` | `interrupts-extended: 0x3 0xb 0x3 0x9` | okay |
| `/soc/sysctl` | `simple-bus` | — | — | okay |
| `/soc/sysctl/sysctl_clock@91100000` | `simple-bus` | `0x0 0x91100000 0x0 0x1000` | — | okay |
| `/soc/sysctl/sysctl_reset@91101000` | `canaan,k230-sysctl-reset` | `0x0 0x91101000 0x0 0x1000` | — | okay |
| `/soc/sysctl/sysctl_boot@91102000` | `simple-bus` | `0x0 0x91102000 0x0 0x1000` | — | okay |
| `/soc/sysctl/sysctl_power@91103000` | `canaan, k230-sysctl-power` | `0x0 0x91103000 0x0 0x1000` | — | okay |
| `/soc/timer@f04000000` | `canaan,k230-clint thead,c900-clint` | `0xf04000000 + 0x10000` | `interrupts-extended: 0x3 0x3 0x3 0x7` | okay |
| `/soc/serial@91400000` | `snps,dw-apb-uart` | `0x91400000 + 0x1000` | `interrupts: 0x10 0x4` | okay |
| `/soc/serial@91401000` | `snps,dw-apb-uart` | `0x91401000 + 0x1000` | `interrupts: 0x11 0x4` | disabled |
| `/soc/serial@91402000` | `snps,dw-apb-uart` | `0x91402000 + 0x1000` | `interrupts: 0x12 0x4` | disabled |
| `/soc/serial@91403000` | `snps,dw-apb-uart` | `0x91403000 + 0x1000` | `interrupts: 0x13 0x4` | okay |
| `/soc/serial@91404000` | `snps,dw-apb-uart` | `0x91404000 + 0x1000` | `interrupts: 0x14 0x4` | disabled |
| `/soc/usb@91500000` | `canaan,k230-otg` | `0x91500000 + 0x40000` | `interrupts: 0xad 0x4` | okay |
| `/soc/usb@91540000` | `canaan,k230-otg` | `0x91540000 + 0x40000` | `interrupts: 0xae 0x4` | okay |
| `/soc/sdhci0@91580000` | `canaan,k230-dw-mshc` | `0x91580000 + 0x1000` | `interrupts: 0x8e 0x4` | okay |
| `/soc/sdhci1@91581000` | `canaan,k230-dw-mshc` | `0x91581000 + 0x1000` | `interrupts: 0x90 0x4` | okay |
| `/soc/gpio@9140b000` | `canaan,k230-apb-gpio` | `0x9140b000 + 0x1000` | — | okay |
| `/soc/gpio@9140c000` | `canaan,k230-apb-gpio` | `0x9140c000 + 0x1000` | — | okay |
| `/soc/i2c@91405000` | `canaan,k230-i2c-rust snps,designware-i2c` | `0x91405000 + 0x1000` | `interrupts: 0x15 0x4` | okay |
| `/soc/i2c@91406000` | `snps,designware-i2c` | `0x91406000 + 0x1000` | `interrupts: 0x16 0x4` | disabled |
| `/soc/i2c@91407000` | `snps,designware-i2c` | `0x91407000 + 0x1000` | `interrupts: 0x17 0x4` | disabled |
| `/soc/i2c@91408000` | `snps,designware-i2c` | `0x91408000 + 0x1000` | `interrupts: 0x18 0x4` | okay |
| `/soc/i2c@91409000` | `snps,designware-i2c` | `0x91409000 + 0x1000` | `interrupts: 0x19 0x4` | okay |
| `/soc/wdt1@91106800` | `snps,dw-wdt` | `0x91106800 + 0x800` | `interrupts: 0x6c 0x4` | okay |
| `/soc/adc@9140d000` | `canaan,k230-adc` | `0x9140d000 + 0x1000` | — | okay |
| `/soc/pwm0_2@9140a000` | `canaan,k230-pwm` | `0x9140a000 + 0x40` | — | okay |
| `/soc/pwm3_5@9140a040` | `canaan,k230-pwm` | `0x9140a040 + 0x40` | — | okay |
| `/soc/rtc@0x91000c00` | `canaan,k230-rtc` | `0x91000c00 + 0x20` | — | okay |
| `/soc/spi@91584000` | `canaan,k230-spi` | `0x91584000 + 0x1000` | `interrupts: 0x92 0x4 0x93 0x4 0x94 0x4 0x95 0x4 0x96 0x4 0x97 0x4 0x98 0x4 0x99 0x4 0x9a 0x4` | disabled |
| `/soc/spi@91582000` | `canaan,k230-spi` | `0x91582000 + 0x1000` | `interrupts: 0x9b 0x4 0x9c 0x4 0x9d 0x4 0x9e 0x4 0x9f 0x4 0xa0 0x4 0xa1 0x4 0xa2 0x4 0xa3 0x4` | disabled |
| `/soc/spi@91583000` | `canaan,k230-spi` | `0x91583000 + 0x1000` | `interrupts: 0xa4 0x4 0xa5 0x4 0xa6 0x4 0xa7 0x4 0xa8 0x4 0xa9 0x4 0xaa 0x4 0xab 0x4 0xac 0x4` | disabled |
| `/soc/vpu@0x90400000` | `canaan,vpu` | `0x90400000 + 0x10000` | `interrupts: 0x84 0x4` | okay |
| `/soc/nonai2d@0x8080C000` | `canaan,nonai-2d` | `0x8080c000 + 0x1000` | `interrupts: 0x8d 0x4` | okay |
| `/soc/gdma@0x80800000` | `canaan,gdma` | `0x80800000 + 0x1000` | `interrupts: 0x8c 0x4` | okay |
| `/soc/pdma@0x80804000` | `canaan,k230-pdma` | `0x80804000 + 0x400` | `interrupts: 0xcb 0x4` | okay |
| `/soc/i2s@0x9140f000` | `canaan,snps,designware-i2s` | `0x9140f000 + 0x400` | — | okay |
| `/soc/audio@0x9140f400` | `canaan,k230-audio` | `0x9140f400 + 0xc00` | — | okay |
| `/soc/inno_codec@0x9140e000` | `canaan,k230-inno-codec` | `0x9140e000 + 0x1000` | — | okay |
| `/soc/gpu@90800000` | `verisilicon,gc8000ul` | `0x90800000 + 0x1000` | `interrupts: 0x87 0x4` | okay |
| `/soc/isp.0` | `verisilicon,isp` | `0x90000000 + 0x9000` | `interrupts: 0x81 0x4 0x7f 0x4 0x80 0x4` | okay |
| `/soc/v4l2-isp` | `verisilicon,isp-v4l2` | `0x90000000 + 0x9000` | — | okay |
| `/soc/mipi.0` | `verisilicon,mipi` | `0x90009800 + 0x800` | `interrupts: 0x73 0x4` | okay |
| `/soc/mipi.1` | `verisilicon,mipi` | `0x9000a000 + 0x800` | `interrupts: 0x76 0x4` | disabled |
| `/soc/mipi.2` | `verisilicon,mipi` | `0x9000a800 + 0x800` | `interrupts: 0x79 0x4` | disabled |
| `/soc/display-subsystem` | `canaan,display-subsystem` | — | — | okay |
| `/soc/vo@90840000` | `canaan,k230-vo` | `0x90840000 + 0x10000` | `interrupts: 0x85 0x4` | okay |
| `/soc/dsi@90850000` | `canaan,k230-mipi-dsi` | `0x90850000 + 0x1000` | — | okay |
| `/soc/dsi@90850000/ports` | — | — | — | okay |
| `/soc/dsi@90850000/panel@0` | `canaan,k230-aml020t canaan,universal` | `0x0` | — | okay |
| `/soc/gnne@80400000` | `k230-gnne` | `0x80400000 + 0x800` | `interrupts: 0xbd 0x4` | okay |
| `/soc/ai2d@80400c00` | `k230-ai2d` | `0x80400c00 + 0x400` | `interrupts: 0xbf 0x4` | okay |
| `/soc/tsensor@91107000` | `canaan,k230-tsensor` | `0x91107000 + 0x800` | — | okay |
| `/soc/security` | `simple-bus` | — | — | okay |
| `/soc/security/aes@91210200` | `canaan,k230-crypto` | `0x0 0x91210200 0x0 0x100` | — | okay |
| `/soc/security/hash@91210800` | `canaan,k230-hash` | `0x0 0x91210800 0x0 0x100` | — | okay |
| `/soc/security/rsa@91211000` | `canaan,k230-rsa` | `0x0 0x91211000 0x0 0x1000` | `interrupts: 0xb9 0x4` | okay |
| `/soc/security/trng@91213000` | `canaan,k230-rng` | `0x0 0x91213000 0x0 0x2ac` | — | okay |
| `/soc/security/otp@91213500` | `canaan,k230-otp` | `0x0 0x91213500 0x0 0x300` | — | okay |
| `/soc/iomux@91105000` | `canaan,k230-iomux` | `0x91105000 + 0x100` | — | okay |
| `/soc/pmuiomux@91000080` | `canaan,k230-iomux` | `0x91000080 + 0x20` | — | okay |
