#!/usr/bin/env python3
"""Check K230 codec playback, capture and an ALSA capture-to-playback loop."""
import argparse
from array import array
import math
from pathlib import Path
import signal
import subprocess


RATE = 48000
SECONDS = 2
FRAME_BYTES = 4
PCM_BYTES = RATE * SECONDS * FRAME_BYTES


def irq_count():
    for line in Path("/proc/interrupts").read_text().splitlines():
        if "SiFive PLIC 203 " in line and "pdma" in line:
            return int(line.split()[1])
    raise RuntimeError("PDMA IRQ source 203 is missing")


def progress(name, before):
    after = irq_count()
    if after <= before:
        raise RuntimeError(f"{name}: no PDMA IRQ")
    print(f"{name}: PDMA {before} -> {after}", flush=True)
    return after


def pcm_samples(payload):
    result = array("h")
    result.frombytes(payload)
    return result


def check_loop(capture, playback):
    # Blocking pipes also backpressure ALSA, so only a fixed two seconds enter.
    reader = subprocess.Popen(capture, stdout=subprocess.PIPE)
    writer = subprocess.Popen(playback, stdin=subprocess.PIPE)
    count = 0
    try:
        while data := reader.stdout.read(4096):
            samples = pcm_samples(data)
            # Attenuate monitoring to avoid amplifying an acoustic feedback path.
            writer.stdin.write(array("h", (value // 8 for value in samples)).tobytes())
            count += len(data)
        writer.stdin.close()
        if reader.wait(timeout=10) or writer.wait(timeout=10) or count != PCM_BYTES:
            raise RuntimeError(f"loopback: expected {PCM_BYTES} bytes, transferred {count}")
    finally:
        for process in (reader, writer):
            if process.poll() is None:
                process.kill()
                process.wait()
    print(f"ALSA software loopback: {count} bytes", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pcm", default="hw:CARD=K230I2SINNO,DEV=0")
    args = parser.parse_args()
    args_pcm = ["-q", "-D", args.pcm, "-t", "raw", "-f", "S16_LE", "-c", "2", "-r", str(RATE)]
    capture = ["arecord", *args_pcm, "-d", str(SECONDS), "-"]
    playback = ["aplay", *args_pcm, "-"]
    tone = array("h")
    for frame in range(RATE * SECONDS):
        sample = int(1024 * math.sin(math.tau * 733 * frame / RATE))
        tone.extend((sample, sample))

    # Report failure rather than leaving the PCM devices open indefinitely.
    def deadline(_signal, _frame):
        raise TimeoutError("codec test exceeded 45 seconds")

    signal.signal(signal.SIGALRM, deadline)
    signal.alarm(45)
    before = irq_count()
    subprocess.run(playback, input=tone.tobytes(), check=True, timeout=15)
    before = progress("playback", before)

    recorded = subprocess.run(capture, capture_output=True, check=True, timeout=15).stdout
    if len(recorded) != PCM_BYTES:
        raise RuntimeError(f"capture: expected {PCM_BYTES} bytes, got {len(recorded)}")
    before = progress(f"capture {len(recorded)} bytes", before)
    samples = pcm_samples(recorded)
    print(f"capture range: {min(samples)} .. {max(samples)}", flush=True)
    check_loop(capture, playback)
    progress("capture-to-playback", before)
    signal.alarm(0)


if __name__ == "__main__":
    main()
