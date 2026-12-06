#!/bin/sh
# Validate the AIMaix I2S DMA paths at a conventional PCM rate.
set -eu

pcm=${1:-hw:0,0}
capture=$(mktemp /tmp/k230-pdma.XXXXXX)
trap 'rm -f "$capture"' EXIT

irq_count() {
    awk '/SiFive PLIC 203 .*pdma/ {print $2}' /proc/interrupts
}

run_timed() (
    exec python3 -c 'import os, signal, sys; signal.alarm(15); os.execvp(sys.argv[1], sys.argv[1:])' "$@"
)

before=$(irq_count)
[ -n "$before" ]
run_timed aplay -q -D "$pcm" -t raw -f S16_LE -c 2 -r 48000 -d 2 /dev/zero
after_tx=$(irq_count)
[ "$after_tx" -gt "$before" ]
printf 'I2S TX PLIC 203: %s -> %s\n' "$before" "$after_tx"

run_timed arecord -q -D "$pcm" -t raw -f S16_LE -c 2 -r 48000 -d 2 "$capture"
bytes=$(wc -c <"$capture")
after_rx=$(irq_count)
[ "$bytes" -eq 384000 ]
[ "$after_rx" -gt "$after_tx" ]
printf 'I2S RX %s bytes, PLIC 203: %s -> %s\n' "$bytes" "$after_tx" "$after_rx"
