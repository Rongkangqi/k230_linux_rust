#!/usr/bin/env python3
"""Print a Markdown inventory of hardware nodes from the compiled K230 DTB."""

import argparse
import subprocess


def fdt(dtb, *args):
    return subprocess.run(
        ["fdtget", args[0], str(dtb), *args[1:]] if args[0] in ("-l", "-p")
        else ["fdtget", "-t", args[0], str(dtb), *args[1:]],
        check=True, capture_output=True, text=True,
    ).stdout.strip()


def children(dtb, node):
    return fdt(dtb, "-l", node).splitlines()


def cell_value(value):
    return int(value, 16)


def inspect(dtb, node, ancestor_enabled=True):
    properties = set(fdt(dtb, "-p", node).splitlines())
    status = fdt(dtb, "s", node, "status") if "status" in properties else "okay"
    compatible = fdt(dtb, "s", node, "compatible") if "compatible" in properties else ""
    reg = fdt(dtb, "x", node, "reg") if "reg" in properties else ""
    enabled = ancestor_enabled and status in ("okay", "ok")
    irq_property = next((key for key in ("interrupts-extended", "interrupts") if key in properties), "")
    irq = fdt(dtb, "x", node, irq_property) if irq_property else ""
    return status, compatible, reg, enabled, irq_property, irq


def spans(dtb, parent, raw):
    if not raw:
        return "—"
    props = set(fdt(dtb, "-p", parent).splitlines())
    addr_cells = cell_value(fdt(dtb, "x", parent, "#address-cells")) if "#address-cells" in props else 2
    size_cells = cell_value(fdt(dtb, "x", parent, "#size-cells")) if "#size-cells" in props else 1
    cells = raw.split()
    width = addr_cells + size_cells
    if parent != "/soc" or not width or len(cells) % width:
        return "`" + " ".join(f"0x{cell}" for cell in cells) + "`"

    def combine(parts):
        value = 0
        for part in parts:
            value = (value << 32) | cell_value(part)
        return f"0x{value:x}"

    regions = []
    for start in range(0, len(cells), width):
        address = combine(cells[start:start + addr_cells])
        size = combine(cells[start + addr_cells:start + width])
        regions.append(f"`{address} + {size}`" if size_cells else f"`{address}`")
    return "，".join(regions)


def row(dtb, parent, name, ancestor_enabled):
    node = parent + "/" + name
    status, compatible, reg, enabled, irq_property, irq = inspect(dtb, node, ancestor_enabled)
    configured = status if ancestor_enabled else f"{status}（上层禁用）"
    match = "`" + compatible + "`" if compatible else "—"
    irq_cells = " ".join(f"0x{cell}" for cell in irq.split())
    wiring = f"`{irq_property}: {irq_cells}`" if irq_cells else "—"
    print(f"| `{node}` | {match} | {spans(dtb, parent, reg)} | {wiring} | {configured} |")
    return enabled


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dtb")
    args = parser.parse_args()
    dtb = args.dtb
    print("# AIMaix 已编译设备树索引")
    print()
    print("从实际 AIMaix 镜像的 DTB 导出。包括 /soc 的直接子节点、sysctl/security 子节点及 DSI 面板。")
    print("直接子节点的 reg 使用「起址 + 长度」，较深节点显示未经地址翻译的原始单元。")
    print("中断列为 DT 原始十六进制单元，需按中断控制器的 #interrupt-cells 解码。"
          "例如 I²C0 的 0x15 0x4 在本板表示 PLIC 源 21，电平高有效。")
    print("status 缺省按 okay 显示。probe 结果和连线情况需在设备上检查。")
    print()
    print("在仓库根目录执行 `python3 scripts/dtb-inventory.py <path-to-dtb>` 可重新生成本表。")
    print("接入流程见[控制器指南](controllers.md)。")
    print()
    print("| 节点 | compatible | reg | 中断 | status |")
    print("| --- | --- | --- | --- | --- |")
    soc_enabled = inspect(dtb, "/soc")[3]
    for name in children(dtb, "/soc"):
        enabled = row(dtb, "/soc", name, soc_enabled)
        if name in ("sysctl", "security") or name.startswith("dsi@"):
            path = "/soc/" + name
            for child in children(dtb, path):
                row(dtb, path, child, enabled)


if __name__ == "__main__":
    main()
