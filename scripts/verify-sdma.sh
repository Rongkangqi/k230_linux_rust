#!/bin/sh
# Run with dmatest idle. Only the channels exported by the GSDMA device are used.
set -eu

params=/sys/module/dmatest/parameters
iterations=${1:-16}
case "$iterations" in ''|*[!0-9]*) exit 2 ;; esac
[ "$iterations" -gt 0 ]

irq_count() {
    awk '/SiFive PLIC 140 .*gdma/ {print $2}' /proc/interrupts
}

[ "$(cat "$params/run")" = N ]
before=$(irq_count)
[ -n "$before" ]
logged=$(dmesg | grep -c 'dmatest: .*summary ' || :)
channels=
for chan in /sys/class/dma/dma*; do
    case "$(readlink -f "$chan")" in
        */80800000.gdma/dma/*) channels="$channels ${chan##*/}" ;;
    esac
done
set -- $channels
[ "$#" -eq 4 ]

echo "$iterations" >"$params/iterations"
echo 1000 >"$params/timeout"
echo 1 >"$params/threads_per_chan"
echo 16384 >"$params/test_buf_size"
echo 0 >"$params/noverify"
echo 0 >"$params/polled"
for chan; do
    printf '%s\n' "$chan" >"$params/channel"
done

echo 1 >"$params/run"
cat "$params/wait" >/dev/null
summary=$(dmesg | grep 'dmatest: .*summary ' | tail -n "+$((logged + 1))")
for chan; do
    printf '%s\n' "$summary" | grep -E "$chan-copy.*summary $iterations tests, 0 failures"
done

after=$(irq_count)
[ "$after" -gt "$before" ]
printf 'SDMA PLIC 140: %s -> %s\n' "$before" "$after"
