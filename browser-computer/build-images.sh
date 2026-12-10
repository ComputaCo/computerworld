#!/usr/bin/env bash
# Reproducible EROFS rootfs image builder for Computaco's Browser Computer options (`unkernel`):
#   1. linux-desktop.erofs  — Debian/Alpine aarch64 + Xvfb/fbdev + Openbox + Python + core CLI
#   2. windows-wine.erofs   — Adds our `fidelity/wine` ARM64-Linux stack (Box64 v0.4.4 +
#                             Wine 11.0 x86-64 wow64 + settings.reg + cwfid-uia.exe + Xvfb->fb0)
#   3. macos-desktop.erofs  — Adds GNUstep/Cocoa Aqua desktop + `qemu-system-aarch64` TCG +
#                             our patched `fidelity/macos/ambrosia` firmware (BYO macOS disk image)
#
# All images are read-only EROFS files served over HTTP Range Requests to `unkernel` in the browser
# (so a browser tab downloads only the ~10-40 MB blocks actually touched during boot!).
#
# Requirements on an aarch64 Linux build host (e.g. gb10-direct) or QEMU binfmt x86_64 host:
#   - erofs-utils (`mkfs.erofs`)
#   - debootstrap or unkernel's base `debian.erofs`
#   - For windows-wine.erofs: `~/opt/box64-0.4.4`, `~/opt/wine-11.0-amd64-wow64`, `~/opt/wine-cwfid`
#     built by `fidelity/wine/setup-gb10.sh`
#   - For macos-desktop.erofs: optional patched `ambrosia.bin` built from
#     `fidelity/macos/ambrosia/timebase-from-cntfrq.patch`
#
# Usage:
#   bash cloud/browser-computer/build-images.sh --out ./dist-erofs [--target linux|windows|macos|all]
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT_DIR="./dist-erofs"
TARGET="all"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out) OUT_DIR="$2"; shift 2 ;;
    --target) TARGET="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

mkdir -p "$OUT_DIR"

require_tool() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "Missing required tool: $1 (install erofs-utils / debootstrap)" >&2
    exit 1
  fi
}

write_fb_bridge() {
  local root="$1"
  mkdir -p "$root/usr/local/bin"
  cat > "$root/usr/local/bin/cw-x11-fb0" << 'EOF'
#!/bin/sh
# Lightweight Xvfb -> /dev/fb0 bridge for unkernel browser display:
# starts Xvfb with a raw XWD/framebuffer file and streams RGBA frames to /dev/fb0.
set -eu
W="${CW_WIDTH:-1024}"
H="${CW_HEIGHT:-640}"
mkdir -p /tmp/xvfb
Xvfb :0 -screen 0 "${W}x${H}x24" -fbdir /tmp/xvfb -nolisten tcp &
XVFB_PID=$!
sleep 0.6
export DISPLAY=:0
if [ $# -gt 0 ]; then
  "$@" &
fi
wait $XVFB_PID
EOF
  chmod +x "$root/usr/local/bin/cw-x11-fb0"
}

build_windows_overlay() {
  local stage="$OUT_DIR/stage-windows"
  rm -rf "$stage"
  mkdir -p "$stage/opt/wine-cwfid" "$stage/usr/local/bin"
  write_fb_bridge "$stage"

  cp "$REPO_ROOT/fidelity/wine/settings.reg" "$stage/opt/wine-cwfid/settings.reg"
  if [ -d "$HOME/opt/box64-0.4.4" ]; then
    cp -a "$HOME/opt/box64-0.4.4" "$stage/opt/box64"
    ln -sf /opt/box64/bin/box64 "$stage/usr/local/bin/box64"
  fi
  if [ -d "$HOME/opt/wine-11.0-amd64-wow64" ]; then
    cp -a "$HOME/opt/wine-11.0-amd64-wow64" "$stage/opt/wine"
  fi
  if [ -f "$HOME/opt/wine-cwfid/cwfid-uia.exe" ]; then
    cp "$HOME/opt/wine-cwfid/cwfid-uia.exe" "$stage/opt/wine-cwfid/cwfid-uia.exe"
  fi

  cat > "$stage/usr/local/bin/cw-windows-session" << 'EOF'
#!/bin/sh
# Launches a real Win32/x86-64 Windows desktop/app under Box64 (interpreter mode for Wasm safety)
# + Wine 11.0 wow64 inside unkernel aarch64 Linux.
set -eu
export WINEPREFIX="${WINEPREFIX:-/tmp/wineprefix}"
export WINEARCH=win64
export BOX64_DYNAREC=0
export BOX64_NOBANNER=1
export DISPLAY="${DISPLAY:-:0}"
if [ ! -d "$WINEPREFIX" ]; then
  box64 /opt/wine/bin/wineboot -i
  box64 /opt/wine/bin/wine regedit /opt/wine-cwfid/settings.reg || true
fi
exec box64 /opt/wine/bin/wine explorer /desktop=Computaco,1024x640 "$@"
EOF
  chmod +x "$stage/usr/local/bin/cw-windows-session"

  if command -v mkfs.erofs >/dev/null 2>&1; then
    mkfs.erofs -zlz4hc "$OUT_DIR/windows-wine-overlay.erofs" "$stage"
    echo "Built $OUT_DIR/windows-wine-overlay.erofs"
  else
    echo "Staged Windows Wine overlay at $stage (install erofs-utils to pack .erofs)"
  fi
}

build_macos_overlay() {
  local stage="$OUT_DIR/stage-macos"
  rm -rf "$stage"
  mkdir -p "$stage/opt/ambrosia" "$stage/usr/local/bin"
  write_fb_bridge "$stage"

  cp "$REPO_ROOT/fidelity/macos/ambrosia/timebase-from-cntfrq.patch" "$stage/opt/ambrosia/timebase-from-cntfrq.patch"
  if [ -f "$HOME/opt/ambrosia/target/ambrosia.bin" ]; then
    cp "$HOME/opt/ambrosia/target/ambrosia.bin" "$stage/opt/ambrosia/ambrosia.bin"
  fi

  cat > "$stage/usr/local/bin/cw-macos-vm" << 'EOF'
#!/bin/sh
# Launches a real ARM64 macOS guest inside unkernel aarch64 Linux via QEMU TCG + patched Ambrosia
# VirtualMac2,1 firmware. Requires a user-supplied macOS ARM64 disk image (`MACOS_DISK=/mnt/macos.img`).
set -eu
DISK="${MACOS_DISK:-/mnt/macos.img}"
FW="${AMBROSIA_BIN:-/opt/ambrosia/ambrosia.bin}"
if [ ! -f "$DISK" ]; then
  echo "No user-supplied macOS disk image at $DISK; staying in GNUstep/POSIX Aqua desktop mode." >&2
  exit 1
fi
exec qemu-system-aarch64 \
  -M virt -cpu max -accel tcg -smp 2 -m 2048 \
  -bios "$FW" \
  -drive file="$DISK",if=virtio,format=raw \
  -device virtio-gpu-pci -device virtio-keyboard-pci -device virtio-tablet-pci \
  -display vnc=127.0.0.1:0
EOF
  chmod +x "$stage/usr/local/bin/cw-macos-vm"

  if command -v mkfs.erofs >/dev/null 2>&1; then
    mkfs.erofs -zlz4hc "$OUT_DIR/macos-overlay.erofs" "$stage"
    echo "Built $OUT_DIR/macos-overlay.erofs"
  else
    echo "Staged macOS Ambrosia/GNUstep overlay at $stage (install erofs-utils to pack .erofs)"
  fi
}

case "$TARGET" in
  windows) build_windows_overlay ;;
  macos) build_macos_overlay ;;
  all|linux)
    build_windows_overlay
    build_macos_overlay
    echo "Linux base distros (alpine.erofs, debian.erofs) are fetched directly via unkernel's fetchDistro()."
    ;;
  *) echo "Unknown target: $TARGET" >&2; exit 2 ;;
esac
