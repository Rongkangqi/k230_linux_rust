#!/bin/sh
# Exercise the AIMaix GDMA using DRM rotation with the DRM master idle.
set -eu

connector=${1:-54}
crtc=${2:-52}
rgb_plane=${3:-34}
nv12_plane=${4:-46}

counter() {
    awk '/SiFive PLIC 140 .*gdma/ {print $2}' /proc/interrupts
}

rotate() {
    local plane="$1" format="$2" angle="$3"
    local before after message
    before=$(counter)
    [ -n "$before" ]
    message=$(printf '\n' | modetest -M canaan-drm -a \
        -s "$connector@$crtc:480x360@NV12" \
        -P "$plane@$crtc:128x64@$format" -w "$plane:rotation:$angle" 2>&1)
    printf '%s\n' "$message"
    case "$message" in
        *failed*|*Failed*|*'Invalid argument'*) return 1 ;;
    esac
    printf '%s\n' "$message" | grep -Fq "testing 128x64@$format on plane $plane"
    after=$(counter)
    [ "$after" -gt "$before" ]
    printf 'GDMA %s rotation=%s, PLIC 140: %s -> %s\n' "$format" "$angle" "$before" "$after"
}

rotate "$rgb_plane" AR24 2
rotate "$nv12_plane" NV12 2
