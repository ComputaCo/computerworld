#!/usr/bin/env python3
"""Patch a Wine 10 prefix user.reg to use Windows 11 Fluent Light colors,
ClearType smoothing, Inter/Liberation Sans typography, and desktop-managed X11 windows."""

import os
import re
import sys


def upsert_section(reg: str, section: str, entries: dict[str, str]) -> str:
    header_re = re.compile(r"^(\[" + re.escape(section) + r"\][^\n]*\n)", re.MULTILINE)
    m = header_re.search(reg)
    if not m:
        lines = [f"\n[{section}] 1732800000\n"]
        for k, v in entries.items():
            lines.append(f'"{k}"={v}\n')
        return reg + "".join(lines)

    start = m.end()
    next_sec = re.search(r"^\[", reg[start:], re.MULTILINE)
    end = start + next_sec.start() if next_sec else len(reg)
    body = reg[start:end]

    for k, v in entries.items():
        key_re = re.compile(r'^"' + re.escape(k) + r'"=.*$', re.MULTILINE)
        line = f'"{k}"={v}'
        if key_re.search(body):
            body = key_re.sub(lambda _: line, body)
        else:
            if body and not body.endswith("\n"):
                body += "\n"
            body += line + "\n"
    return reg[:start] + body + reg[end:]


def main():
    prefix = sys.argv[1] if len(sys.argv) > 1 else "/opt/wineprefix"
    user_reg = os.path.join(prefix, "user.reg")
    if not os.path.exists(user_reg):
        print(f"No user.reg at {user_reg}, skipping", file=sys.stderr)
        return

    with open(user_reg, "r", encoding="utf-8", errors="replace") as f:
        reg = f.read()

    # Desktop-managed X11 windows so IceWM Win11-Light draws crisp Win11 titlebars
    reg = upsert_section(reg, r"Software\\Wine\\X11 Driver", {
        "Managed": '"Y"',
        "Decorated": '"Y"',
        "GrabFullscreen": '"N"',
    })
    # Disable any Wine virtual desktop override
    reg = re.sub(r'^"Desktop"=.*$\n?', '', reg, flags=re.MULTILINE)

    # Windows 11 Fluent Light color palette (#f3f4f6 surface, #ffffff window, #0067c0 accent)
    reg = upsert_section(reg, r"Control Panel\\Colors", {
        "ActiveBorder": '"214 218 224"',
        "ActiveTitle": '"243 244 246"',
        "AppWorkSpace": '"243 244 246"',
        "Background": '"219 233 247"',
        "ButtonAlternateFace": '"248 249 250"',
        "ButtonDkShadow": '"196 202 210"',
        "ButtonFace": '"243 244 246"',
        "ButtonHilight": '"255 255 255"',
        "ButtonLight": '"250 250 252"',
        "ButtonShadow": '"214 218 224"',
        "ButtonText": '"26 28 30"',
        "GradientActiveTitle": '"243 244 246"',
        "GradientInactiveTitle": '"236 238 241"',
        "GrayText": '"134 142 150"',
        "Hilight": '"0 103 192"',
        "HilightText": '"255 255 255"',
        "HotTrackingColor": '"0 103 192"',
        "InactiveBorder": '"224 228 234"',
        "InactiveTitle": '"236 238 241"',
        "InactiveTitleText": '"107 114 128"',
        "InfoText": '"26 28 30"',
        "InfoWindow": '"255 255 255"',
        "Menu": '"249 250 251"',
        "MenuBar": '"243 244 246"',
        "MenuHilight": '"0 103 192"',
        "MenuText": '"26 28 30"',
        "Scrollbar": '"243 244 246"',
        "TitleText": '"26 28 30"',
        "Window": '"255 255 255"',
        "WindowFrame": '"214 218 224"',
        "WindowText": '"26 28 30"',
    })

    # ClearType font smoothing + modern flat menus
    reg = upsert_section(reg, r"Control Panel\\Desktop", {
        "FontSmoothing": '"2"',
        "FontSmoothingGamma": "dword:00000578",
        "FontSmoothingOrientation": "dword:00000001",
        "FontSmoothingType": "dword:00000002",
        "UserPreferencesMask": "hex:be,3e,07,80,12,00,00,00",
    })

    # Clean modern sans font substitutes
    reg = upsert_section(reg, r"Software\\Microsoft\\Windows NT\\CurrentVersion\\FontSubstitutes", {
        "MS Shell Dlg": '"Inter"',
        "MS Shell Dlg 2": '"Inter"',
        "Segoe UI": '"Inter"',
        "Tahoma": '"Inter"',
        "Arial": '"Liberation Sans"',
        "Courier New": '"JetBrains Mono"',
    })

    with open(user_reg, "w", encoding="utf-8") as f:
        f.write(reg)

    # Also drop a welcome document on C:\welcome.txt
    drive_c = os.path.join(prefix, "drive_c")
    if os.path.isdir(drive_c):
        with open(os.path.join(drive_c, "welcome.txt"), "w", encoding="utf-8") as f:
            f.write(
                "ComputaCo Browser Windows 11 (Wine 10.0 + Box64 on unkernel)\r\n"
                "\r\n"
                "Real Win32 / PE applications running directly inside your browser\r\n"
                "tab at $0 cloud compute cost.\r\n"
                "\r\n"
                "- Click Notepad, File Explorer, Settings, or Terminal on the taskbar\r\n"
                "- Type here or use File -> New / Save As inside C:\\\r\n"
            )
    print(f"Patched Wine prefix {prefix} for Windows 11 Fluent Light")


if __name__ == "__main__":
    main()
