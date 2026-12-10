#!/usr/bin/env bash
# Build modern, pre-baked EROFS desktop images on top of unkernel's official Debian 13 aarch64 EROFS:
#   - linux-desktop.erofs   : unkernel.dev aesthetic (twilight harbor, dark frosted top bar, frosted VTE bash terminal, floating pill dock)
#   - windows-wine.erofs    : Windows 11 Fluent Light (Bloom wallpaper, centered Mica taskbar, Win11 IceWM frames, Wine 10 + Box64 Win32 apps)
#   - macos-desktop.erofs   : macOS Sequoia Light (silk wave wallpaper, top translucent menu bar, floating glass Dock, traffic-light frames, GNUstep Cocoa apps)
#
# Runs natively on aarch64 Docker (e.g. Dell-gb10-1). Requires no host sudo.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
THEMES_DIR="$REPO_ROOT/cloud/browser-computer/desktop-themes"
BASE_EROFS="${BASE_EROFS:-$HOME/.cache/unkernel/v0.2.0-261127-3b71fa5/debian.erofs}"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/.distros}"
TARGET="${1:-all}"

if [ ! -f "$BASE_EROFS" ]; then
  echo "Missing base unkernel debian.erofs at $BASE_EROFS" >&2
  exit 1
fi
mkdir -p "$OUT_DIR"

# Pre-generate deterministic wallpapers + IceWM full-color themes on host
ASSET_STAGE="$(mktemp -d)"
trap 'rm -rf "$ASSET_STAGE"' EXIT
python3 "$THEMES_DIR/gen-wallpapers.py" "$ASSET_STAGE/wallpapers"
python3 "$THEMES_DIR/gen-icewm-themes.py" "$ASSET_STAGE/icewm-themes"

build_one() {
  local kind="$1"
  local out_file="$OUT_DIR/$2"
  echo "=== Building $kind -> $out_file ==="
  docker run --rm --privileged \
    -v "$BASE_EROFS:/src/debian.erofs:ro" \
    -v "$ASSET_STAGE:/src/assets:ro" \
    -v "$THEMES_DIR:/src/themes:ro" \
    -v "$REPO_ROOT/fidelity/wine/settings.reg:/src/settings.reg:ro" \
    -v "$REPO_ROOT/fidelity/macos/ambrosia/timebase-from-cntfrq.patch:/src/timebase-from-cntfrq.patch:ro" \
    ${PREBAKED_WINE_TAR:+-v "$PREBAKED_WINE_TAR:/src/wineprefix.tar:ro"} \
    -v "$OUT_DIR:/out" \
    -e "KIND=$kind" \
    -e "OUT_NAME=$2" \
    debian:trixie-slim bash -euo pipefail -c '
      export DEBIAN_FRONTEND=noninteractive
      apt-get update -qq
      apt-get install -y -qq erofs-utils ca-certificates >/dev/null

      rm -rf /work/root
      mkdir -p /work/root
      fsck.erofs --extract=/work/root /src/debian.erofs >/dev/null

      # Prepare chroot mounts
      mount --bind /dev /work/root/dev
      mount --bind /proc /work/root/proc
      mount --bind /sys /work/root/sys
      cp /etc/resolv.conf /work/root/etc/resolv.conf

      cleanup() {
        umount -lf /work/root/sys /work/root/proc /work/root/dev 2>/dev/null || true
      }
      trap cleanup EXIT

      # Shared Xorg fbdev + evdev config (direct /dev/fb0 + /dev/input/event* without udev!)
      mkdir -p /work/root/etc/X11 /work/root/etc/X11/icewm /work/root/usr/local/bin /work/root/tmp/.X11-unix \
               /work/root/usr/share/computaco/wallpapers /work/root/usr/share/icewm/themes /work/root/root/.icewm
      chmod 1777 /work/root/tmp /work/root/tmp/.X11-unix

      cp -r /src/assets/wallpapers/* /work/root/usr/share/computaco/wallpapers/
      cp -r /src/assets/icewm-themes/* /work/root/usr/share/icewm/themes/
      cp /src/themes/cw-shell.py /work/root/usr/local/bin/cw-shell.py
      chmod +x /work/root/usr/local/bin/cw-shell.py

      cat > /work/root/etc/X11/xorg.conf << "XCONF"
Section "ServerFlags"
    Option "AutoAddDevices" "false"
    Option "AutoEnableDevices" "false"
    Option "DontVTSwitch" "true"
EndSection

Section "Device"
    Identifier "FBDev"
    Driver "fbdev"
    Option "fbdev" "/dev/fb0"
EndSection

Section "Screen"
    Identifier "Screen0"
    Device "FBDev"
    DefaultDepth 24
    DefaultFbBpp 32
EndSection

Section "InputDevice"
    Identifier "Keyboard0"
    Driver "evdev"
    Option "Device" "/dev/input/event0"
EndSection

Section "InputDevice"
    Identifier "Mouse0"
    Driver "evdev"
    Option "Device" "/dev/input/event1"
EndSection

Section "InputDevice"
    Identifier "Tablet0"
    Driver "evdev"
    Option "Device" "/dev/input/event2"
EndSection

Section "ServerLayout"
    Identifier "Layout0"
    Screen 0 "Screen0"
    InputDevice "Keyboard0" "CoreKeyboard"
    InputDevice "Mouse0" "CorePointer"
    InputDevice "Tablet0" "SendCoreEvents"
EndSection
XCONF

      cat > /work/root/usr/local/bin/cw-start-xorg << "XSTART"
#!/bin/sh
set -eu
mkdir -p /tmp/.X11-unix /var/log
chmod 1777 /tmp/.X11-unix
rm -f /tmp/.X0-lock /tmp/.X11-unix/X0
Xorg :0 -config /etc/X11/xorg.conf -noreset -nolisten tcp -logfile /tmp/Xorg.0.log vt1 >/tmp/xorg-stdout.log 2>&1 &
XPID=$!
i=0
while [ $i -lt 80 ]; do
  if [ -S /tmp/.X11-unix/X0 ]; then
    echo "$XPID" > /tmp/xorg.pid
    exit 0
  fi
  sleep 0.1
  i=$((i + 1))
done
cat /tmp/Xorg.0.log /tmp/xorg-stdout.log >&2 || true
exit 1
XSTART
      chmod +x /work/root/usr/local/bin/cw-start-xorg

      # Shared clean IceWM preferences (system-wide + root so ShowTaskBar=0 always applies)
      cat > /work/root/etc/X11/icewm/preferences << "ICEPREF"
ShowTaskBar=0
OpaqueMove=1
OpaqueResize=1
ClickToFocus=1
RaiseOnFocus=1
SmartPlacement=1
DesktopBackgroundScaled=0
ICEPREF
      cp /work/root/etc/X11/icewm/preferences /work/root/root/.icewm/preferences

      if [ "$KIND" = "linux" ]; then
        chroot /work/root bash -euo pipefail -c "
          export DEBIAN_FRONTEND=noninteractive
          apt-get update -qq
          apt-get install -y -qq --no-install-recommends \
            xserver-xorg-core xserver-xorg-video-fbdev xserver-xorg-input-evdev \
            x11-xserver-utils x11-apps xfonts-base fonts-dejavu-core fonts-inter fonts-jetbrains-mono \
            icewm feh python3-gi python3-gi-cairo gir1.2-gtk-3.0 gir1.2-vte-2.91 xdotool >/dev/null
          fc-cache -f >/dev/null 2>&1 || true
          apt-get clean
          rm -rf /var/lib/apt/lists/*
        "
        echo "Theme=\"Unkernel-Light/default.theme\"" > /work/root/etc/X11/icewm/theme
        cp /work/root/etc/X11/icewm/theme /work/root/root/.icewm/theme

        cat > /work/root/usr/local/bin/cw-linux-shell << "LSHELL"
#!/bin/bash
printf "\033[1munkernel\033[0m · Linux on WebAssembly\n\n"
printf "[  \033[32mOK\033[0m  ] Booted \033[1m%s\033[0m\n" "$(uname -srm)"
printf "[  \033[32mOK\033[0m  ] Mounted Debian GNU/Linux 13 (trixie) EROFS rootfs\n"
MEM_TOT=$(awk "/MemTotal/{printf \"%d MiB\", \$2/1024}" /proc/meminfo 2>/dev/null || echo "1024 MiB")
printf "[  \033[32mOK\033[0m  ] Allocated %s guest memory · /dev/fb0 1024x640 + evdev\n" "$MEM_TOT"
printf "[  \033[32mOK\033[0m  ] Started ComputaCo Browser VM (\$0 cloud compute)\n\n"
printf "Welcome to Debian GNU/Linux 13 (trixie) on unkernel (aarch64)\n"
export PS1="\[\033[38;5;242m\]\w \[\033[38;5;61m\]❯\[\033[0m\] "
exec bash --norc
LSHELL

        cat > /work/root/usr/local/bin/cw-desktop-linux << "LDESK"
#!/bin/sh
set -eu
export HOME=/root DISPLAY=:0 LANG=C.UTF-8 LC_ALL=C.UTF-8 NO_AT_BRIDGE=1
/usr/local/bin/cw-start-xorg
xsetroot -cursor_name left_ptr || true
feh --no-fehbg --bg-fill /usr/share/computaco/wallpapers/linux-unkernel.png || true
icewm >/tmp/icewm.log 2>&1 &
sleep 0.35
python3 /usr/local/bin/cw-shell.py --os linux >/tmp/cw-shell.log 2>&1 &
echo "DESKTOP_READY=linux-xorg-fbdev"
wait
LDESK
        chmod +x /work/root/usr/local/bin/cw-linux-shell /work/root/usr/local/bin/cw-desktop-linux

      elif [ "$KIND" = "windows" ]; then
        chroot /work/root bash -euo pipefail -c "
          export DEBIAN_FRONTEND=noninteractive
          apt-get update -qq
          apt-get install -y -qq --no-install-recommends \
            xserver-xorg-core xserver-xorg-video-fbdev xserver-xorg-input-evdev \
            x11-xserver-utils xfonts-base fonts-dejavu-core fonts-liberation2 fonts-inter fonts-jetbrains-mono \
            icewm feh python3-gi python3-gi-cairo gir1.2-gtk-3.0 wine wine64 box64 xdotool >/dev/null
          fc-cache -f >/dev/null 2>&1 || true
          apt-get clean
          rm -rf /var/lib/apt/lists/*
        "
        echo "Theme=\"Win11-Light/default.theme\"" > /work/root/etc/X11/icewm/theme
        cp /work/root/etc/X11/icewm/theme /work/root/root/.icewm/theme
        cat > /work/root/etc/X11/icewm/winoptions << "WINOPT"
notepad.exe.geometry: 472x470+38+44
winecfg.exe.geometry: +536+58
WINOPT
        cp /work/root/etc/X11/icewm/winoptions /work/root/root/.icewm/winoptions
        mkdir -p /work/root/opt/wine-cwfid /work/root/opt/wineprefix
        cp /src/settings.reg /work/root/opt/wine-cwfid/settings.reg
        if [ -f /src/wineprefix.tar ]; then
          tar -xf /src/wineprefix.tar -C /work/root/opt/
          mv /work/root/opt/wp/* /work/root/opt/wineprefix/ 2>/dev/null || true
          mv /work/root/opt/wp/.[!.]* /work/root/opt/wineprefix/ 2>/dev/null || true
          rm -rf /work/root/opt/wp /work/root/opt/wineprefix/wineserver
          echo disable > /work/root/opt/wineprefix/.update-timestamp
          cp /src/themes/patch-wine-win11.py /work/root/tmp/patch-wine-win11.py
          chroot /work/root python3 /tmp/patch-wine-win11.py /opt/wineprefix
          rm -f /work/root/tmp/patch-wine-win11.py
          ls -la /work/root/opt/wineprefix/drive_c/windows/system32/kernel32.dll
        fi

        cat > /work/root/usr/local/bin/cw-desktop-windows << "WDESK"
#!/bin/sh
set -eu
export HOME=/root DISPLAY=:0 LANG=C.UTF-8 LC_ALL=C.UTF-8 NO_AT_BRIDGE=1
export WINEPREFIX=/opt/wineprefix WINEARCH=win64 WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml=" BOX64_DYNAREC=0 BOX64_NOBANNER=1
rm -f /opt/wineprefix/wineserver
/usr/local/bin/cw-start-xorg
xsetroot -cursor_name left_ptr || true
feh --no-fehbg --bg-fill /usr/share/computaco/wallpapers/windows-11.png || true
icewm >/tmp/icewm.log 2>&1 &
sleep 0.35
python3 /usr/local/bin/cw-shell.py --os windows >/tmp/cw-shell.log 2>&1 &
sleep 2.0
wine notepad.exe "C:\welcome.txt" >/tmp/wine-notepad.log 2>&1 &
sleep 3.0
wine winecfg.exe >/tmp/winecfg.log 2>&1 &
echo "DESKTOP_READY=windows-wine-fbdev"
wait
WDESK
        chmod +x /work/root/usr/local/bin/cw-desktop-windows

      elif [ "$KIND" = "macos" ]; then
        chroot /work/root bash -euo pipefail -c "
          export DEBIAN_FRONTEND=noninteractive
          apt-get update -qq
          apt-get install -y -qq --no-install-recommends \
            xserver-xorg-core xserver-xorg-video-fbdev xserver-xorg-input-evdev \
            x11-xserver-utils x11-apps xfonts-base fonts-dejavu-core fonts-inter fonts-jetbrains-mono \
            icewm feh python3-gi python3-gi-cairo gir1.2-gtk-3.0 \
            gnustep-gui-runtime gnustep-base-runtime terminal.app textedit.app xdotool >/dev/null
          fc-cache -f >/dev/null 2>&1 || true
          HOME=/root defaults write NSGlobalDomain NSMenuInterfaceStyle NSWindows95InterfaceStyle || true
          HOME=/root defaults write NSGlobalDomain GSX11HandlesWindowDecorations YES || true
          HOME=/root defaults write NSGlobalDomain GSSuppressAppIcon YES || true
          HOME=/root defaults write NSGlobalDomain NSFont \"DejaVu Sans\" || true
          HOME=/root defaults write NSGlobalDomain NSFontSize 12 || true
          HOME=/root defaults write NSGlobalDomain NSUserFixedPitchFont \"DejaVu Sans Mono\" || true
          HOME=/root defaults write NSGlobalDomain NSUserFixedPitchFontSize 11 || true
          HOME=/root make_services >/dev/null 2>&1 || true
          apt-get clean
          rm -rf /var/lib/apt/lists/*
        "
        echo "Theme=\"macOS-Light/default.theme\"" > /work/root/etc/X11/icewm/theme
        cp /work/root/etc/X11/icewm/theme /work/root/root/.icewm/theme
        cat > /work/root/etc/X11/icewm/winoptions << "MACOPT"
TextEdit.geometry: 460x445+38+54
Terminal.geometry: 466x420+520+70
MACOPT
        cp /work/root/etc/X11/icewm/winoptions /work/root/root/.icewm/winoptions
        mkdir -p /work/root/opt/ambrosia
        cp /src/timebase-from-cntfrq.patch /work/root/opt/ambrosia/timebase-from-cntfrq.patch

        cat > /work/root/usr/local/bin/cw-desktop-macos << "MDESK"
#!/bin/sh
set -eu
export HOME=/root DISPLAY=:0 LANG=C.UTF-8 LC_ALL=C.UTF-8 NO_AT_BRIDGE=1
/usr/local/bin/cw-start-xorg
xsetroot -cursor_name left_ptr || true
feh --no-fehbg --bg-fill /usr/share/computaco/wallpapers/macos-sequoia.png || true
icewm >/tmp/icewm.log 2>&1 &
sleep 0.35
python3 /usr/local/bin/cw-shell.py --os macos >/tmp/cw-shell.log 2>&1 &
sleep 2.5
gdnc >/tmp/gdnc.log 2>&1 &
gpbs >/tmp/gpbs.log 2>&1 &
sleep 0.5
printf "ComputaCo Browser macOS / Cocoa (GNUstep on unkernel)\n\nReal Objective-C Cocoa / GNUstep desktop applications running directly\ninside your browser tab at \$0 cloud compute cost.\n\n- Click TextEdit, Terminal, or Calculator on the Dock\n- Or boot a BYO Apple ARM64 disk image via Ambrosia / QEMU TCG\n" > /tmp/Welcome.txt
/usr/lib/aarch64-linux-gnu/GNUstep/Applications/TextEdit.app/TextEdit /tmp/Welcome.txt >/tmp/textedit.log 2>&1 &
sleep 2.0
/usr/lib/aarch64-linux-gnu/GNUstep/Applications/Terminal.app/Terminal >/tmp/gnustep-term.log 2>&1 &
(
  sleep 6.0
  for _ in 1 2 3; do
    TE=$(xdotool search --onlyvisible --name "Welcome" 2>/dev/null | head -n 1 || true)
    TM=$(xdotool search --onlyvisible --name "bash" 2>/dev/null | head -n 1 || true)
    [ -n "$TE" ] && xdotool windowsize "$TE" 454 432 windowmove "$TE" 38 56 2>/dev/null || true
    [ -n "$TM" ] && xdotool windowsize "$TM" 466 416 windowmove "$TM" 518 72 2>/dev/null || true
    [ -n "$TE" ] && [ -n "$TM" ] && break
    sleep 2.0
  done
) >/dev/null 2>&1 &
echo "DESKTOP_READY=macos-gnustep-fbdev"
wait
MDESK
        chmod +x /work/root/usr/local/bin/cw-desktop-macos
      fi

      cleanup
      trap - EXIT
      rm -rf /work/root/tmp/* /work/root/var/cache/apt/archives/*.deb /work/root/var/log/*.log
      mkfs.erofs -L kwroot -zzstd -C65536 -Efragments,dedupe "/out/$OUT_NAME" /work/root >/dev/null
      ls -lh "/out/$OUT_NAME"
    '
}

case "$TARGET" in
  linux) build_one linux linux-desktop.erofs ;;
  windows) build_one windows windows-wine.erofs ;;
  macos) build_one macos macos-desktop.erofs ;;
  all)
    build_one linux linux-desktop.erofs
    build_one windows windows-wine.erofs
    build_one macos macos-desktop.erofs
    ;;
  *) echo "Usage: $0 [linux|windows|macos|all]" >&2; exit 2 ;;
esac
