#!/bin/sh
# Run on the AIMaix after the deterministic inference check has finished.
set -eu

video=${1:-2}
card=${2:-0}
models=${3:-/root/app/object_detect_yolov8n}
logs=$(mktemp -d /tmp/k230-media-check.XXXXXX)
preview=
trap 'if [ -n "$preview" ]; then kill "$preview" 2>/dev/null || :; fi' EXIT

run_timed() (
    # The board's BusyBox lacks timeout. An alarm is retained across exec.
    exec python3 -c 'import os, signal, sys; signal.alarm(int(sys.argv[1])); os.execvp(sys.argv[2], sys.argv[2:])' "$@"
)

echo "logs: $logs"
gc2093-probe
status="/sys/class/drm/card${card}-DSI-1/status"
modes="/sys/class/drm/card${card}-DSI-1/modes"
grep -x connected "$status"
grep -x 480x360 "$modes"
mountpoint -q /sys/kernel/debug || mount -t debugfs debugfs /sys/kernel/debug
state="/sys/kernel/debug/dri/$card/state"

run_timed 45 k230-yolov8 camera-probe "$video" 120 >"$logs/camera.txt" 2>&1
captured=$(grep -c '^frame=[0-9]* bytes=691200 fnv1a32=' "$logs/camera.txt")
[ "$captured" -eq 120 ]
unique=$(awk -F= '/^frame=/ {print $NF}' "$logs/camera.txt" | sort -u | wc -l)
[ "$unique" -gt 1 ]
printf 'GC2093 frames: %s, distinct checksums: %s\n' "$captured" "$unique"

run_timed 150 k230-yolov8 live "$models/yolov8n_320.kmodel" "$video" "$card" 900 >"$logs/live-320.txt" 2>&1 &
preview=$!
sleep 2
for sample in $(seq 1 60); do
    kill -0 "$preview"
    awk -F= '/^[ \t]*fb=[1-9][0-9]*$/ {fb = $2}
             /^[ \t]*active=1$/ {active = 1}
             END {if (active && fb) print fb}' "$state" >>"$logs/framebuffers.txt"
    # Vary the sampling interval to avoid measuring the same side of the flip.
    if [ "$((sample % 2))" -eq 0 ]; then sleep 0.031; else sleep 0.047; fi
done
gc2093-probe
wait "$preview"
preview=
grep -x 'frames presented: 900' "$logs/live-320.txt"
active=$(sort -un "$logs/framebuffers.txt" | xargs)
[ "$(sort -u "$logs/framebuffers.txt" | wc -l)" -ge 2 ]
printf 'Active DRM framebuffer IDs: %s\n' "$active"

run_timed 90 k230-yolov8 live "$models/yolov8n_640.kmodel" "$video" "$card" 60 >"$logs/live-640.txt" 2>&1
grep -x 'frames presented: 60' "$logs/live-640.txt"

# Publish only hardware counters; camera detections remain in the board logs.
grep -E 'PLIC (189|191) ' /proc/interrupts
