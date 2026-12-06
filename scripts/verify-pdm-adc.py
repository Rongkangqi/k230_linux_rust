#!/usr/bin/env python3
"""Check PDM/PDMA framing and single-shot SARADC followed by SDMA staging."""

import argparse
from pathlib import Path
import subprocess


def irq_count(source, device):
    for line in Path("/proc/interrupts").read_text().splitlines():
        if f"SiFive PLIC {source} " in line and device in line:
            return int(line.split()[1])
    raise RuntimeError(f"{device} PLIC source {source} is missing")


def verify_pdm(pcm):
    for fmt, container_bytes in (("S16_LE", 2), ("S24_LE", 4), ("S32_LE", 4)):
        before = irq_count(203, "pdma")
        result = subprocess.run(
            ["arecord", "-q", "-D", pcm, "-t", "raw", "-f", fmt,
             "-r", "48000", "-c", "2", "-d", "2", "-"],
            capture_output=True, timeout=15,
        )
        if result.returncode or result.stderr:
            raise RuntimeError(f"{fmt}: {result.stderr.decode(errors='replace').strip()}")
        after = irq_count(203, "pdma")
        expected = 48000 * 2 * 2 * container_bytes
        if len(result.stdout) != expected or after <= before:
            raise RuntimeError(f"{fmt}: {len(result.stdout)}/{expected} bytes, IRQ {before}->{after}")
        print(f"PDM {fmt}: {len(result.stdout)} bytes, PDMA {before} -> {after}", flush=True)


def verify_adc(rounds):
    matches = [
        path for path in Path("/sys/bus/iio/devices").glob("iio:device*")
        if (path / "name").read_text().strip() == "9140d000.adc"
    ]
    if len(matches) != 1:
        raise RuntimeError("expected one K230 SARADC IIO device")
    adc = matches[0]
    before = irq_count(140, "gdma")
    start = before
    for _ in range(rounds):
        for channel in range(6):
            prefix = f"in_voltage{channel}"
            raw = int((adc / f"{prefix}_raw").read_text())
            burst = [int(value) for value in
                     (adc / f"{prefix}_dma_burst_raw").read_text().split()]
            after = irq_count(140, "gdma")
            if len(burst) != 64 or any(not 0 <= value <= 4095 for value in [raw, *burst]):
                raise RuntimeError(f"ADC{channel}: invalid single-shot or burst data")
            if after <= before:
                raise RuntimeError(f"ADC{channel}: missing SDMA completion IRQ")
            before = after
    print(f"ADC: 6 channels, {6 * rounds} direct reads, "
          f"{6 * rounds} verified bursts of 64 samples, GSDMA {start} -> {before}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pdm-pcm", default="hw:CARD=AIMaixPDMTest,DEV=0")
    parser.add_argument("--adc-rounds", type=int, default=1)
    args = parser.parse_args()
    if args.adc_rounds < 1:
        parser.error("--adc-rounds must be positive")
    verify_adc(args.adc_rounds)
    verify_pdm(args.pdm_pcm)
    print("PDM data was collected from the receiver with no external digital microphone.")


if __name__ == "__main__":
    main()
