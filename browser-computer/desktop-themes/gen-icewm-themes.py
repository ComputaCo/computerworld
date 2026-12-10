#!/usr/bin/env python3
"""Generate crisp full-color IceWM themes (Unkernel-Light, Win11-Light, macOS-Light)
with authentic window buttons rendered via Cairo -> XPM."""

import math
import os
import sys
import cairo


def surface_to_xpm(surf: cairo.ImageSurface, name: str) -> str:
    """Convert an ARGB32 Cairo surface to a compact full-color XPM3 string."""
    w, h = surf.get_width(), surf.get_height()
    data = bytes(surf.get_data())
    palette = {}
    grid = []
    # 2-char printable symbols excluding quotes and backslash
    chars = [chr(c) for c in range(33, 127) if chr(c) not in ('"', '\\')]
    def sym(idx):
        return chars[idx // len(chars)] + chars[idx % len(chars)]

    for y in range(h):
        row = []
        for x in range(w):
            off = (y * w + x) * 4
            b, g, r, a = data[off], data[off + 1], data[off + 2], data[off + 3]
            if a < 16:
                col = "None"
            else:
                # Un-premultiply if needed
                if a < 255:
                    r = min(255, int(r * 255 / a))
                    g = min(255, int(g * 255 / a))
                    b = min(255, int(b * 255 / a))
                # Quantize slightly (4-step) to keep XPM compact & crisp
                r = (r // 4) * 4
                g = (g // 4) * 4
                b = (b // 4) * 4
                col = f"#{r:02x}{g:02x}{b:02x}"
            if col not in palette:
                palette[col] = sym(len(palette))
            row.append(palette[col])
        grid.append("".join(row))

    lines = [
        "/* XPM */",
        f"static char * {name}_xpm[] = {{",
        f'"{w} {h} {len(palette)} 2",',
    ]
    for col, code in palette.items():
        lines.append(f'"{code} c {col}",')
    for i, row in enumerate(grid):
        comma = "," if i < len(grid) - 1 else ""
        lines.append(f'"{row}"{comma}')
    lines.append("};")
    return "\n".join(lines) + "\n"


def make_double_button_xpm(w: int, h: int, draw_fn, out_path: str, name: str):
    """IceWM button XPMs are stacked vertically: top half = normal, bottom half = pressed."""
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, w, h * 2)
    ctx = cairo.Context(surf)
    draw_fn(ctx, w, h, False)
    ctx.save()
    ctx.translate(0, h)
    draw_fn(ctx, w, h, True)
    ctx.restore()
    with open(out_path, "w") as f:
        f.write(surface_to_xpm(surf, name))


def make_solid_xpm(w: int, h: int, rgb, out_path: str, name: str, border_top=None, border_bottom=None):
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, w, h)
    ctx = cairo.Context(surf)
    ctx.set_source_rgb(*rgb)
    ctx.rectangle(0, 0, w, h)
    ctx.fill()
    if border_top:
        ctx.set_source_rgb(*border_top)
        ctx.rectangle(0, 0, w, 1)
        ctx.fill()
    if border_bottom:
        ctx.set_source_rgb(*border_bottom)
        ctx.rectangle(0, h - 1, w, 1)
        ctx.fill()
    with open(out_path, "w") as f:
        f.write(surface_to_xpm(surf, name))


def build_win11_theme(base_dir: str):
    tdir = os.path.join(base_dir, "Win11-Light")
    os.makedirs(tdir, exist_ok=True)
    H = 32
    bg_a = (0.953, 0.957, 0.965)   # #f3f4f6 Win11 Fluent Light header
    bg_i = (0.925, 0.933, 0.945)

    for suffix, rgb in [("A", bg_a), ("I", bg_i)]:
        for part in ("title", "titleB", "titleL", "titleM", "titleP", "titleQ", "titleR", "titleS", "titleT", "titleJ"):
            make_solid_xpm(8, H, rgb, os.path.join(tdir, f"{part}{suffix}.xpm"), f"{part}{suffix}",
                           border_bottom=(0.89, 0.90, 0.92))

    def draw_win_btn(kind, active):
        def fn(ctx, w, h, pressed):
            bg = bg_a if active else bg_i
            if pressed:
                bg = (0.769, 0.169, 0.110) if kind == "close" else (0.86, 0.87, 0.89)
            ctx.set_source_rgb(*bg)
            ctx.rectangle(0, 0, w, h)
            ctx.fill()
            # Subtle bottom border
            ctx.set_source_rgb(0.89, 0.90, 0.92)
            ctx.rectangle(0, h - 1, w, 1)
            ctx.fill()
            fg = (1.0, 1.0, 1.0) if (pressed and kind == "close") else ((0.12, 0.13, 0.15) if active else (0.48, 0.50, 0.54))
            ctx.set_source_rgb(*fg)
            ctx.set_line_width(1.25)
            cx, cy = w / 2.0, h / 2.0
            if kind == "min":
                ctx.move_to(cx - 5, cy + 0.5)
                ctx.line_to(cx + 5, cy + 0.5)
                ctx.stroke()
            elif kind == "max":
                ctx.rectangle(cx - 4.5, cy - 4.5, 9, 9)
                ctx.stroke()
            elif kind == "restore":
                ctx.rectangle(cx - 4.5, cy - 2.5, 7, 7)
                ctx.stroke()
                ctx.move_to(cx - 2.5, cy - 4.5)
                ctx.line_to(cx + 4.5, cy - 4.5)
                ctx.line_to(cx + 4.5, cy + 2.5)
                ctx.stroke()
            elif kind == "close":
                ctx.move_to(cx - 4.5, cy - 4.5)
                ctx.line_to(cx + 4.5, cy + 4.5)
                ctx.move_to(cx + 4.5, cy - 4.5)
                ctx.line_to(cx - 4.5, cy + 4.5)
                ctx.stroke()
        return fn

    for suffix, act in [("A", True), ("I", False)]:
        make_double_button_xpm(42, H, draw_win_btn("close", act), os.path.join(tdir, f"close{suffix}.xpm"), f"close{suffix}")
        make_double_button_xpm(42, H, draw_win_btn("max", act), os.path.join(tdir, f"maximize{suffix}.xpm"), f"max{suffix}")
        make_double_button_xpm(42, H, draw_win_btn("restore", act), os.path.join(tdir, f"restore{suffix}.xpm"), f"res{suffix}")
        make_double_button_xpm(42, H, draw_win_btn("min", act), os.path.join(tdir, f"minimize{suffix}.xpm"), f"min{suffix}")

    with open(os.path.join(tdir, "default.theme"), "w") as f:
        f.write("""ThemeDescription="Windows 11 Fluent Light"
ThemeAuthor="ComputaCo"
Look=pixmap
Gradients=""
TitleBarHeight=32
TitleBarJustify=0
TitleBarHorzOffset=12
TitleBarVertOffset=0
BorderSizeX=1
BorderSizeY=1
DlgBorderSizeX=1
DlgBorderSizeY=1
CornerSizeX=12
CornerSizeY=12
TitleButtonsLeft=""
TitleButtonsRight="xmi"
TitleButtonsSupported="xmi"
ColorActiveBorder="#c8cdd4"
ColorNormalBorder="#d6dae0"
ColorActiveTitleBar="#f3f4f6"
ColorNormalTitleBar="#eceef1"
ColorActiveTitleBarText="#1a1c1e"
ColorNormalTitleBarText="#6b7280"
ColorActiveTitleBarShadow=""
ColorNormalTitleBarShadow=""
TitleFontNameXft="Inter:size=10:style=Medium"
MenuFontNameXft="Inter:size=10"
StatusFontNameXft="Inter:size=10"
ColorNormalMenu="#f9fafb"
ColorActiveMenuItem="#0067c0"
ColorNormalMenuItemText="#1a1c1e"
ColorActiveMenuItemText="#ffffff"
""")


def build_macos_theme(base_dir: str):
    tdir = os.path.join(base_dir, "macOS-Light")
    os.makedirs(tdir, exist_ok=True)
    H = 30
    bg_a = (0.961, 0.961, 0.969)   # #f5f5f7 Apple light titlebar
    bg_i = (0.933, 0.933, 0.941)

    for suffix, rgb in [("A", bg_a), ("I", bg_i)]:
        for part in ("title", "titleB", "titleL", "titleM", "titleP", "titleQ", "titleR", "titleS", "titleT", "titleJ"):
            make_solid_xpm(8, H, rgb, os.path.join(tdir, f"{part}{suffix}.xpm"), f"{part}{suffix}",
                           border_bottom=(0.85, 0.85, 0.87))

    def draw_traffic(kind, active):
        colors = {
            "close":   ((1.000, 0.373, 0.341), (0.878, 0.267, 0.243)),  # #ff5f57
            "min":     ((0.996, 0.737, 0.180), (0.875, 0.620, 0.118)),  # #febc2e
            "max":     ((0.157, 0.784, 0.251), (0.106, 0.659, 0.188)),  # #28c840
            "restore": ((0.157, 0.784, 0.251), (0.106, 0.659, 0.188)),
        }
        def fn(ctx, w, h, pressed):
            bg = bg_a if active else bg_i
            ctx.set_source_rgb(*bg)
            ctx.rectangle(0, 0, w, h)
            ctx.fill()
            ctx.set_source_rgb(0.85, 0.85, 0.87)
            ctx.rectangle(0, h - 1, w, 1)
            ctx.fill()
            if active:
                fill, rim = colors[kind]
                if pressed:
                    fill = tuple(max(0.0, c * 0.82) for c in fill)
            else:
                fill, rim = (0.82, 0.82, 0.84), (0.74, 0.74, 0.76)
            cx, cy = w / 2.0 + (2.0 if kind == "close" else 0.0), h / 2.0
            ctx.set_source_rgb(*fill)
            ctx.arc(cx, cy, 5.8, 0, math.tau)
            ctx.fill()
            ctx.set_source_rgb(*rim)
            ctx.set_line_width(0.9)
            ctx.arc(cx, cy, 5.8, 0, math.tau)
            ctx.stroke()
        return fn

    for suffix, act in [("A", True), ("I", False)]:
        make_double_button_xpm(22, H, draw_traffic("close", act), os.path.join(tdir, f"close{suffix}.xpm"), f"close{suffix}")
        make_double_button_xpm(20, H, draw_traffic("min", act), os.path.join(tdir, f"minimize{suffix}.xpm"), f"min{suffix}")
        make_double_button_xpm(20, H, draw_traffic("max", act), os.path.join(tdir, f"maximize{suffix}.xpm"), f"max{suffix}")
        make_double_button_xpm(20, H, draw_traffic("restore", act), os.path.join(tdir, f"restore{suffix}.xpm"), f"res{suffix}")

    with open(os.path.join(tdir, "default.theme"), "w") as f:
        f.write("""ThemeDescription="macOS Sequoia Light"
ThemeAuthor="ComputaCo"
Look=pixmap
Gradients=""
TitleBarHeight=30
TitleBarJustify=50
TitleBarHorzOffset=8
TitleBarVertOffset=0
BorderSizeX=1
BorderSizeY=1
DlgBorderSizeX=1
DlgBorderSizeY=1
CornerSizeX=12
CornerSizeY=12
TitleButtonsLeft="xim"
TitleButtonsRight=""
TitleButtonsSupported="xim"
ColorActiveBorder="#c8c8cc"
ColorNormalBorder="#d8d8dc"
ColorActiveTitleBar="#f5f5f7"
ColorNormalTitleBar="#eeeeef"
ColorActiveTitleBarText="#1d1d1f"
ColorNormalTitleBarText="#7c7c82"
ColorActiveTitleBarShadow=""
ColorNormalTitleBarShadow=""
TitleFontNameXft="Inter:size=10:style=SemiBold"
MenuFontNameXft="Inter:size=10"
StatusFontNameXft="Inter:size=10"
ColorNormalMenu="#f5f5f7"
ColorActiveMenuItem="#007aff"
ColorNormalMenuItemText="#1d1d1f"
ColorActiveMenuItemText="#ffffff"
""")


def build_unkernel_theme(base_dir: str):
    tdir = os.path.join(base_dir, "Unkernel-Light")
    os.makedirs(tdir, exist_ok=True)
    H = 32
    bg_a = (0.985, 0.988, 0.992)
    bg_i = (0.945, 0.950, 0.958)

    for suffix, rgb in [("A", bg_a), ("I", bg_i)]:
        for part in ("title", "titleB", "titleL", "titleM", "titleP", "titleQ", "titleR", "titleS", "titleT", "titleJ"):
            make_solid_xpm(8, H, rgb, os.path.join(tdir, f"{part}{suffix}.xpm"), f"{part}{suffix}",
                           border_bottom=(0.88, 0.90, 0.92))

    def draw_btn(kind, active):
        def fn(ctx, w, h, pressed):
            ctx.set_source_rgb(*(bg_a if active else bg_i))
            ctx.rectangle(0, 0, w, h)
            ctx.fill()
            ctx.set_source_rgb(0.88, 0.90, 0.92)
            ctx.rectangle(0, h - 1, w, 1)
            ctx.fill()
            fg = (0.28, 0.32, 0.36) if active else (0.55, 0.58, 0.62)
            ctx.set_source_rgb(*fg)
            ctx.set_line_width(1.25)
            cx, cy = w / 2.0, h / 2.0
            if kind == "min":
                ctx.move_to(cx - 4.5, cy + 0.5)
                ctx.line_to(cx + 4.5, cy + 0.5)
                ctx.stroke()
            elif kind in ("max", "restore"):
                ctx.rectangle(cx - 4, cy - 4, 8, 8)
                ctx.stroke()
            elif kind == "close":
                ctx.move_to(cx - 4, cy - 4)
                ctx.line_to(cx + 4, cy + 4)
                ctx.move_to(cx + 4, cy - 4)
                ctx.line_to(cx - 4, cy + 4)
                ctx.stroke()
        return fn

    for suffix, act in [("A", True), ("I", False)]:
        make_double_button_xpm(30, H, draw_btn("close", act), os.path.join(tdir, f"close{suffix}.xpm"), f"close{suffix}")
        make_double_button_xpm(30, H, draw_btn("max", act), os.path.join(tdir, f"maximize{suffix}.xpm"), f"max{suffix}")
        make_double_button_xpm(30, H, draw_btn("restore", act), os.path.join(tdir, f"restore{suffix}.xpm"), f"res{suffix}")
        make_double_button_xpm(30, H, draw_btn("min", act), os.path.join(tdir, f"minimize{suffix}.xpm"), f"min{suffix}")

    with open(os.path.join(tdir, "default.theme"), "w") as f:
        f.write("""ThemeDescription="unkernel Clean Light"
ThemeAuthor="ComputaCo"
Look=pixmap
Gradients=""
TitleBarHeight=32
TitleBarJustify=0
TitleBarHorzOffset=12
TitleBarVertOffset=0
BorderSizeX=1
BorderSizeY=1
DlgBorderSizeX=1
DlgBorderSizeY=1
CornerSizeX=10
CornerSizeY=10
TitleButtonsLeft=""
TitleButtonsRight="xmi"
TitleButtonsSupported="xmi"
ColorActiveBorder="#cfd6de"
ColorNormalBorder="#dde2e8"
ColorActiveTitleBar="#fbfcfd"
ColorNormalTitleBar="#f1f3f5"
ColorActiveTitleBarText="#182026"
ColorNormalTitleBarText="#6e7781"
ColorActiveTitleBarShadow=""
ColorNormalTitleBarShadow=""
TitleFontNameXft="Inter:size=10:style=Medium"
MenuFontNameXft="Inter:size=10"
StatusFontNameXft="Inter:size=10"
""")


def main():
    base_dir = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/icewm/themes"
    build_unkernel_theme(base_dir)
    build_win11_theme(base_dir)
    build_macos_theme(base_dir)
    print(f"Generated IceWM themes in {base_dir}")


if __name__ == "__main__":
    main()
