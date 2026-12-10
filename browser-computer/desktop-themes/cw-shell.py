#!/usr/bin/env python3
"""ComputaCo native X11 GTK3+Cairo OS desktop shells for unkernel WebAssembly VMs:
  --os linux   : unkernel.dev aesthetic (dark top bar, frosted floating pill dock,
                 centered frosted-glass multi-tab real VTE bash terminal)
  --os windows : Windows 11 Fluent Light centered Mica taskbar + tray + real Wine launchers
  --os macos   : macOS Sequoia translucent top menu bar + floating glass Dock + GNUstep launchers
"""

import argparse
import math
import os
import subprocess
import sys
import time

import cairo
import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk, Pango

try:
    gi.require_version("Vte", "2.91")
    from gi.repository import Vte
except Exception:
    Vte = None

WP_DIR = "/usr/share/computaco/wallpapers"
SCREEN_W, SCREEN_H = 1024, 640


def load_png(name: str) -> cairo.ImageSurface:
    path = os.path.join(WP_DIR, name)
    return cairo.ImageSurface.create_from_png(path)


def rrect(ctx: cairo.Context, x: float, y: float, w: float, h: float, r: float):
    r = min(r, w / 2.0, h / 2.0)
    ctx.new_sub_path()
    ctx.arc(x + w - r, y + r, r, -math.pi / 2, 0)
    ctx.arc(x + w - r, y + h - r, r, 0, math.pi / 2)
    ctx.arc(x + r, y + h - r, r, math.pi / 2, math.pi)
    ctx.arc(x + r, y + r, r, math.pi, 3 * math.pi / 2)
    ctx.close_path()


def draw_cropped(ctx: cairo.Context, surf: cairo.ImageSurface, ox: float, oy: float, w: float, h: float):
    ctx.save()
    ctx.set_source_surface(surf, -ox, -oy)
    ctx.rectangle(0, 0, w, h)
    ctx.fill()
    ctx.restore()


def set_dock_hints(win: Gtk.Window, x: int, y: int, w: int, h: int, strut_side: str = ""):
    win.set_decorated(False)
    win.set_type_hint(Gdk.WindowTypeHint.DOCK)
    win.set_skip_taskbar_hint(True)
    win.set_skip_pager_hint(True)
    win.set_resizable(False)
    win.set_default_size(w, h)
    win.set_size_request(w, h)
    win.move(x, y)

    def on_realize(_w):
        win.move(x, y)
        if not strut_side:
            return
        gdk_win = win.get_window()
        if not gdk_win:
            return
        # [left, right, top, bottom, l_s, l_e, r_s, r_e, t_s, t_e, b_s, b_e]
        vals = [0] * 12
        if strut_side == "top":
            vals[2] = h
            vals[8] = x
            vals[9] = x + w - 1
        elif strut_side == "bottom":
            vals[3] = h
            vals[10] = x
            vals[11] = x + w - 1
        try:
            Gdk.property_change(
                gdk_win,
                Gdk.Atom.intern("_NET_WM_STRUT_PARTIAL", False),
                Gdk.Atom.intern("CARDINAL", False),
                32,
                Gdk.PropMode.REPLACE,
                vals,
            )
            Gdk.property_change(
                gdk_win,
                Gdk.Atom.intern("_NET_WM_STRUT", False),
                Gdk.Atom.intern("CARDINAL", False),
                32,
                Gdk.PropMode.REPLACE,
                vals[:4],
            )
        except Exception:
            pass

    win.connect("realize", on_realize)


def spawn_detached(cmd: list[str], env_extra: dict | None = None):
    env = os.environ.copy()
    if env_extra:
        env.update(env_extra)
    try:
        subprocess.Popen(
            cmd,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
    except Exception:
        pass


def read_sys_stats():
    mem_used, mem_total = 48, 1024
    try:
        info = {}
        with open("/proc/meminfo") as f:
            for line in f:
                parts = line.split()
                if len(parts) >= 2:
                    info[parts[0].rstrip(":")] = int(parts[1])
        mem_total = max(1, info.get("MemTotal", 1048576) // 1024)
        avail = info.get("MemAvailable", info.get("MemFree", 524288)) // 1024
        mem_used = max(1, mem_total - avail)
    except Exception:
        pass
    load = "0.04"
    try:
        with open("/proc/loadavg") as f:
            load = f.read().split()[0]
    except Exception:
        pass
    return mem_used, mem_total, load


# ---------------------------------------------------------------------------
# 1. LINUX (unkernel.dev aesthetic)
# ---------------------------------------------------------------------------

def build_linux_shell():
    wp = load_png("linux-unkernel.png")
    frost_dark = load_png("linux-unkernel-frosted-dark.png")
    frost_light = load_png("linux-unkernel-frosted-light.png")
    frost_term = load_png("linux-unkernel-frosted-term.png")

    # A. Top Dark Translucent Status Bar (1024 x 28)
    top_win = Gtk.Window()
    set_dock_hints(top_win, 0, 0, SCREEN_W, 28, strut_side="top")
    top_da = Gtk.DrawingArea()
    top_win.add(top_da)

    def draw_top(_da, ctx: cairo.Context):
        draw_cropped(ctx, frost_dark, 0, 0, SCREEN_W, 28)
        # Subtle bottom hairline
        ctx.set_source_rgba(1, 1, 1, 0.08)
        ctx.rectangle(0, 27, SCREEN_W, 1)
        ctx.fill()

        # Left: >_  Terminal   Console
        ctx.set_source_rgba(0.92, 0.95, 0.98, 0.92)
        ctx.set_line_width(1.5)
        ctx.move_to(12, 10)
        ctx.line_to(16, 14)
        ctx.line_to(12, 18)
        ctx.stroke()
        ctx.move_to(18, 18)
        ctx.line_to(22, 18)
        ctx.stroke()

        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
        ctx.set_font_size(11.5)
        ctx.set_source_rgba(0.96, 0.97, 0.99, 0.96)
        ctx.move_to(29, 18)
        ctx.show_text("Terminal")

        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        ctx.set_source_rgba(0.72, 0.78, 0.84, 0.85)
        ctx.move_to(84, 18)
        ctx.show_text("Console")

        # Right: Live CPU / RAM / Disk / Net minimal icons & readouts
        mem_u, mem_t, load = read_sys_stats()
        clock = time.strftime("%H:%M")
        ctx.set_font_size(10.8)
        ctx.set_source_rgba(0.84, 0.89, 0.94, 0.88)
        status = f"CPU {load}   ·   RAM {mem_u}/{mem_t} MiB   ·   unkernel 7.3+   ·   {clock}"
        ext = ctx.text_extents(status)
        ctx.move_to(SCREEN_W - ext.width - 14, 18)
        ctx.show_text(status)
        return False

    top_da.connect("draw", draw_top)
    GLib.timeout_add_seconds(3, lambda: (top_da.queue_draw(), True)[1])

    # B. Center Frosted-Glass unkernel.dev Terminal Window (760 x 458)
    tw, th = 760, 458
    tx, ty = (SCREEN_W - tw) // 2, 66
    term_win = Gtk.Window()
    term_win.set_title("unkernel · Terminal")
    term_win.set_decorated(False)
    term_win.set_app_paintable(True)
    term_win.set_default_size(tw, th)
    term_win.set_size_request(tw, th)
    term_win.move(tx, ty)
    win_pos = [tx, ty]
    tabs = []
    active_tab = [0]
    vte_widgets = []

    css = Gtk.CssProvider()
    css.load_from_data(b"window, box, notebook, notebook stack { background-color: transparent; background-image: none; border: none; }")
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )

    root_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
    term_win.add(root_box)

    # Custom Cairo header bar (38px white rounded top with tab pills)
    hdr_da = Gtk.DrawingArea()
    hdr_da.set_size_request(tw, 38)
    hdr_da.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
    root_box.pack_start(hdr_da, False, False, 0)

    # Notebook holding real VTE bash sessions over frosted acrylic glass
    notebook = Gtk.Notebook()
    notebook.set_show_tabs(False)
    notebook.set_show_border(False)
    root_box.pack_start(notebook, True, True, 0)

    def paint_term_bg(_widget, ctx: cairo.Context):
        alloc = _widget.get_allocation()
        w, h = alloc.width, alloc.height
        ox, oy = win_pos[0], win_pos[1] + 38
        # Draw unblurred wallpaper at bottom corners for anti-aliased rounded corners
        draw_cropped(ctx, wp, ox, oy, w, h)
        # Clip to bottom-rounded rectangle for frosted glass terminal body
        r = 11
        ctx.new_sub_path()
        ctx.move_to(0, 0)
        ctx.line_to(w, 0)
        ctx.line_to(w, h - r)
        ctx.arc(w - r, h - r, r, 0, math.pi / 2)
        ctx.line_to(r, h)
        ctx.arc(r, h - r, r, math.pi / 2, math.pi)
        ctx.close_path()
        ctx.save()
        ctx.clip()
        draw_cropped(ctx, frost_term, ox, oy, w, h)
        ctx.restore()
        # Subtle glass edge highlight (counter-clockwise along bottom corners!)
        ctx.set_source_rgba(1, 1, 1, 0.35)
        ctx.set_line_width(1.0)
        ctx.new_sub_path()
        ctx.move_to(0.5, 0)
        ctx.line_to(0.5, h - r)
        ctx.arc_negative(r, h - r, r - 0.5, math.pi, math.pi / 2)
        ctx.line_to(w - r, h - 0.5)
        ctx.arc_negative(w - r, h - r, r - 0.5, math.pi / 2, 0)
        ctx.line_to(w - 0.5, 0)
        ctx.stroke()
        return False

    def add_vte_tab(label: str, init_cmd: str | None = None):
        wrap = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        wrap.set_app_paintable(True)
        wrap.connect("draw", paint_term_bg)
        if Vte is not None:
            vte = Vte.Terminal()
            vte.set_clear_background(False)
            vte.set_scrollback_lines(2000)
            vte.set_margin_start(14)
            vte.set_margin_end(14)
            vte.set_margin_top(10)
            vte.set_margin_bottom(12)
            font = Pango.FontDescription("JetBrains Mono 10.2")
            vte.set_font(font)
            fg = Gdk.RGBA(0.09, 0.13, 0.17, 1.0)
            bg = Gdk.RGBA(0.0, 0.0, 0.0, 0.0)
            palette = [
                Gdk.RGBA(0.11, 0.14, 0.18, 1.0),  # black
                Gdk.RGBA(0.76, 0.18, 0.20, 1.0),  # red
                Gdk.RGBA(0.11, 0.50, 0.24, 1.0),  # green ([  OK  ])
                Gdk.RGBA(0.68, 0.45, 0.05, 1.0),  # yellow
                Gdk.RGBA(0.12, 0.38, 0.74, 1.0),  # blue
                Gdk.RGBA(0.52, 0.24, 0.64, 1.0),  # magenta
                Gdk.RGBA(0.08, 0.48, 0.56, 1.0),  # cyan
                Gdk.RGBA(0.38, 0.44, 0.50, 1.0),  # white/muted
                Gdk.RGBA(0.36, 0.42, 0.48, 1.0),
                Gdk.RGBA(0.84, 0.22, 0.24, 1.0),
                Gdk.RGBA(0.14, 0.58, 0.28, 1.0),
                Gdk.RGBA(0.78, 0.52, 0.06, 1.0),
                Gdk.RGBA(0.18, 0.46, 0.84, 1.0),
                Gdk.RGBA(0.60, 0.28, 0.72, 1.0),
                Gdk.RGBA(0.10, 0.56, 0.64, 1.0),
                Gdk.RGBA(0.08, 0.11, 0.15, 1.0),
            ]
            vte.set_colors(fg, bg, palette)
            vte.set_color_cursor(Gdk.RGBA(0.10, 0.14, 0.19, 1.0))
            vte.set_app_paintable(True)
            vte.connect("contents-changed", lambda *_: wrap.queue_draw())
            vte_widgets.append(vte)
            argv = ["/bin/bash", "-l"] if not init_cmd else ["/bin/bash", "-c", init_cmd]
            try:
                vte.spawn_async(
                    Vte.PtyFlags.DEFAULT,
                    "/root",
                    argv,
                    ["TERM=xterm-256color", "HOME=/root", "LANG=C.UTF-8"],
                    GLib.SpawnFlags.DEFAULT,
                    None,
                    None,
                    -1,
                    None,
                    None,
                )
            except Exception:
                pass
            wrap.pack_start(vte, True, True, 0)
            vte.show()
        wrap.show()
        idx = notebook.append_page(wrap, Gtk.Label(label=label))
        tabs.append(label)
        active_tab[0] = idx
        notebook.set_current_page(idx)
        hdr_da.queue_draw()
        return idx

    def draw_header(_da, ctx: cairo.Context):
        alloc = _da.get_allocation()
        w, h = alloc.width, alloc.height
        ox, oy = win_pos[0], win_pos[1]
        draw_cropped(ctx, wp, ox, oy, w, h)
        # Crisp white rounded top titlebar matching unkernel.dev
        r = 11
        ctx.new_sub_path()
        ctx.move_to(0, h)
        ctx.line_to(0, r)
        ctx.arc(r, r, r, math.pi, 3 * math.pi / 2)
        ctx.line_to(w - r, 0)
        ctx.arc(w - r, r, r, 3 * math.pi / 2, math.tau)
        ctx.line_to(w, h)
        ctx.close_path()
        ctx.set_source_rgb(0.985, 0.988, 0.992)
        ctx.fill()
        # Hairline divider below header
        ctx.set_source_rgba(0.12, 0.16, 0.22, 0.10)
        ctx.rectangle(0, h - 1, w, 1)
        ctx.fill()

        # Left terminal glyph + tabs
        ctx.set_source_rgba(0.35, 0.40, 0.46, 0.85)
        ctx.set_line_width(1.4)
        ctx.move_to(14, 15)
        ctx.line_to(18, 19)
        ctx.line_to(14, 23)
        ctx.stroke()
        ctx.move_to(19.5, 23)
        ctx.line_to(23.5, 23)
        ctx.stroke()

        tx_cur = 32
        ctx.select_font_face("JetBrains Mono", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        ctx.set_font_size(11.5)
        for i, name in enumerate(tabs):
            tw_tab = max(46, len(name) * 8 + 20)
            if i == active_tab[0]:
                rrect(ctx, tx_cur, 7, tw_tab, 24, 6)
                ctx.set_source_rgba(0.08, 0.12, 0.18, 0.08)
                ctx.fill()
                ctx.set_source_rgb(0.12, 0.16, 0.20)
            else:
                ctx.set_source_rgba(0.35, 0.40, 0.46, 0.80)
            ctx.move_to(tx_cur + 10, 23)
            ctx.show_text(name)
            tx_cur += tw_tab + 4

        # '+' new tab icon
        ctx.set_source_rgba(0.35, 0.40, 0.46, 0.85)
        ctx.set_line_width(1.4)
        px = tx_cur + 10
        ctx.move_to(px - 4, 19)
        ctx.line_to(px + 4, 19)
        ctx.move_to(px, 15)
        ctx.line_to(px, 23)
        ctx.stroke()

        # Right minimal window buttons (-, [])
        ctx.set_source_rgba(0.32, 0.37, 0.43, 0.85)
        ctx.set_line_width(1.3)
        ctx.move_to(w - 50, 19)
        ctx.line_to(w - 41, 19)
        ctx.stroke()
        ctx.rectangle(w - 26, 15, 8.5, 8.5)
        ctx.stroke()
        return False

    def on_hdr_click(_da, ev):
        w = _da.get_allocation().width
        # Check '+' click or tab clicks
        tx_cur = 32
        for i, name in enumerate(tabs):
            tw_tab = max(46, len(name) * 8 + 20)
            if tx_cur <= ev.x <= tx_cur + tw_tab:
                active_tab[0] = i
                notebook.set_current_page(i)
                hdr_da.queue_draw()
                return True
            tx_cur += tw_tab + 4
        if tx_cur <= ev.x <= tx_cur + 24:
            add_vte_tab(f"sh{len(tabs)}")
            return True
        if ev.x < w - 60:
            term_win.begin_move_drag(ev.button, int(ev.x_root), int(ev.y_root), ev.time)
        return True

    hdr_da.connect("draw", draw_header)
    hdr_da.connect("button-press-event", on_hdr_click)

    def on_cfg(_w, ev):
        if win_pos[0] != ev.x or win_pos[1] != ev.y:
            win_pos[0], win_pos[1] = ev.x, ev.y
            hdr_da.queue_draw()
            for i in range(notebook.get_n_pages()):
                notebook.get_nth_page(i).queue_draw()
        return False

    term_win.connect("configure-event", on_cfg)
    add_vte_tab("con", "/usr/local/bin/cw-linux-shell")

    # C. Bottom Centered Floating Frosted-White Pill Dock (204 x 48)
    dw, dh = 204, 48
    dx, dy = (SCREEN_W - dw) // 2, SCREEN_H - dh - 12
    dock_win = Gtk.Window()
    set_dock_hints(dock_win, dx, dy, dw, dh, strut_side="bottom")
    dock_da = Gtk.DrawingArea()
    dock_da.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
    dock_win.add(dock_da)

    def draw_linux_dock(_da, ctx: cairo.Context):
        draw_cropped(ctx, wp, dx, dy, dw, dh)
        rrect(ctx, 1, 1, dw - 2, dh - 2, 15)
        ctx.save()
        ctx.clip()
        draw_cropped(ctx, frost_light, dx, dy, dw, dh)
        ctx.set_source_rgba(1, 1, 1, 0.52)
        ctx.rectangle(0, 0, dw, dh)
        ctx.fill()
        ctx.restore()
        rrect(ctx, 1, 1, dw - 2, dh - 2, 15)
        ctx.set_source_rgba(1, 1, 1, 0.85)
        ctx.set_line_width(1.2)
        ctx.stroke()

        # 4 icons matching unkernel.dev dock: Apps grid, Terminal (active), Settings, Files/Docs
        slots = [28, 76, 128, 176]
        # Active pill behind Terminal icon
        rrect(ctx, slots[1] - 18, 6, 36, 36, 10)
        ctx.set_source_rgba(0.08, 0.11, 0.15, 0.10)
        ctx.fill()

        # 1. Apps 3x3 dots
        ctx.set_source_rgb(0.18, 0.21, 0.25)
        for ry in (-6, 0, 6):
            for rx in (-6, 0, 6):
                ctx.arc(slots[0] + rx, 24 + ry, 1.8, 0, math.tau)
                ctx.fill()

        # 2. Terminal dark rounded tile
        rrect(ctx, slots[1] - 13, 11, 26, 26, 7)
        ctx.set_source_rgb(0.10, 0.12, 0.16)
        ctx.fill()
        ctx.set_source_rgb(0.95, 0.97, 0.99)
        ctx.set_line_width(1.6)
        ctx.move_to(slots[1] - 6, 20)
        ctx.line_to(slots[1] - 2, 24)
        ctx.line_to(slots[1] - 6, 28)
        ctx.stroke()
        ctx.move_to(slots[1] + 0.5, 28)
        ctx.line_to(slots[1] + 6, 28)
        ctx.stroke()

        # 3. Settings gear tile
        ctx.set_source_rgb(0.22, 0.25, 0.29)
        ctx.arc(slots[2], 24, 12, 0, math.tau)
        ctx.fill()
        ctx.set_source_rgb(0.95, 0.96, 0.98)
        ctx.set_line_width(1.7)
        ctx.arc(slots[2], 24, 4.2, 0, math.tau)
        ctx.stroke()
        for a in range(0, 360, 45):
            rad = math.radians(a)
            ctx.move_to(slots[2] + math.cos(rad) * 5.8, 24 + math.sin(rad) * 5.8)
            ctx.line_to(slots[2] + math.cos(rad) * 8.4, 24 + math.sin(rad) * 8.4)
            ctx.stroke()

        # 4. Docs / Files book icon
        ctx.set_source_rgb(0.20, 0.24, 0.28)
        ctx.set_line_width(1.6)
        rrect(ctx, slots[3] - 10, 14, 20, 20, 4)
        ctx.stroke()
        ctx.move_to(slots[3], 15)
        ctx.line_to(slots[3], 33)
        ctx.stroke()
        return False

    def on_dock_click(_da, ev):
        if ev.x < 52:
            spawn_detached(["xcalc"])
        elif ev.x < 102:
            term_win.present()
        elif ev.x < 152:
            add_vte_tab("sys", "uname -a; echo; free -h; echo; ls -la /dev/fb0 /dev/input/; exec bash")
            term_win.present()
        else:
            add_vte_tab("files", "ls -la / /root; exec bash")
            term_win.present()
        return True

    dock_da.connect("draw", draw_linux_dock)
    dock_da.connect("button-press-event", on_dock_click)

    top_win.show_all()
    dock_win.show_all()
    term_win.show_all()
    term_win.present()
    if vte_widgets:
        GLib.idle_add(lambda: (vte_widgets[0].grab_focus(), False)[1])


# ---------------------------------------------------------------------------
# 2. WINDOWS 11 FLUENT LIGHT TASKBAR
# ---------------------------------------------------------------------------

def build_windows_shell():
    frost_light = load_png("windows-11-frosted-light.png")
    th = 46
    ty = SCREEN_H - th
    bar = Gtk.Window()
    set_dock_hints(bar, 0, ty, SCREEN_W, th, strut_side="bottom")
    da = Gtk.DrawingArea()
    da.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
    bar.add(da)

    wine_env = {
        "WINEPREFIX": "/opt/wineprefix",
        "WINEDEBUG": "-all",
        "XDG_RUNTIME_DIR": "/tmp",
    }

    # Centered Win11 taskbar icon layout
    # Start(348), Search pill(384..506), Explorer(528), Notepad(572), Settings/Wine(616), CMD(660)
    def draw_win_bar(_da, ctx: cairo.Context):
        draw_cropped(ctx, frost_light, 0, ty, SCREEN_W, th)
        # Subtle frosted Mica tint & top hairline
        ctx.set_source_rgba(0.96, 0.975, 0.992, 0.58)
        ctx.rectangle(0, 0, SCREEN_W, th)
        ctx.fill()
        ctx.set_source_rgba(0.68, 0.75, 0.84, 0.55)
        ctx.rectangle(0, 0, SCREEN_W, 1)
        ctx.fill()

        # 1. Windows 11 4-pane blue Start logo (x=354)
        sx, sy = 345, 13
        panes = [
            (sx, sy, (0.04, 0.49, 0.86)),
            (sx + 10.5, sy, (0.14, 0.60, 0.93)),
            (sx, sy + 10.5, (0.00, 0.42, 0.80)),
            (sx + 10.5, sy + 10.5, (0.08, 0.54, 0.89)),
        ]
        for px, py, col in panes:
            rrect(ctx, px, py, 9, 9, 1.5)
            ctx.set_source_rgb(*col)
            ctx.fill()

        # 2. Windows 11 Search pill (x=384, w=122)
        rrect(ctx, 384, 9, 122, 28, 14)
        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.82)
        ctx.fill()
        rrect(ctx, 384, 9, 122, 28, 14)
        ctx.set_source_rgba(0.76, 0.80, 0.86, 0.85)
        ctx.set_line_width(1.0)
        ctx.stroke()
        # Magnifying glass
        ctx.set_source_rgb(0.32, 0.36, 0.42)
        ctx.set_line_width(1.4)
        ctx.arc(399, 22, 4.5, 0, math.tau)
        ctx.stroke()
        ctx.move_to(402.5, 25.5)
        ctx.line_to(406, 29)
        ctx.stroke()
        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        ctx.set_font_size(11.5)
        ctx.set_source_rgb(0.36, 0.40, 0.46)
        ctx.move_to(414, 27)
        ctx.show_text("Search")

        # 3. File Explorer golden folder icon (x=532)
        fx, fy = 522, 12
        rrect(ctx, fx, fy + 2, 11, 6, 2)
        ctx.set_source_rgb(0.88, 0.62, 0.14)
        ctx.fill()
        rrect(ctx, fx, fy + 5, 24, 17, 3)
        lg = cairo.LinearGradient(fx, fy + 5, fx, fy + 22)
        lg.add_color_stop_rgb(0, 0.99, 0.82, 0.32)
        lg.add_color_stop_rgb(1, 0.92, 0.66, 0.16)
        ctx.set_source(lg)
        ctx.fill()
        ctx.set_source_rgb(0.16, 0.48, 0.84)
        rrect(ctx, fx + 7, fy + 17, 10, 4.5, 1.5)
        ctx.fill()

        # 4. Notepad icon (active! x=576)
        rrect(ctx, 558, 5, 36, 36, 6)
        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.68)
        ctx.fill()
        nx, ny = 566, 12
        rrect(ctx, nx, ny, 20, 22, 3)
        ctx.set_source_rgb(0.16, 0.56, 0.88)
        ctx.fill()
        ctx.set_source_rgb(0.95, 0.98, 1.0)
        rrect(ctx, nx + 2, ny + 5, 16, 15, 2)
        ctx.fill()
        ctx.set_source_rgb(0.45, 0.65, 0.85)
        for ly in (ny + 9, ny + 13, ny + 17):
            ctx.rectangle(nx + 5, ly, 10, 1.5)
            ctx.fill()
        # Win11 active pill indicator
        rrect(ctx, 569, 41, 14, 3, 1.5)
        ctx.set_source_rgb(0.0, 0.40, 0.75)
        ctx.fill()

        # 5. Settings / Wine gear icon (active! x=620)
        rrect(ctx, 602, 5, 36, 36, 6)
        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.55)
        ctx.fill()
        gx, gy = 620, 23
        ctx.set_source_rgb(0.24, 0.42, 0.64)
        ctx.arc(gx, gy, 9.5, 0, math.tau)
        ctx.fill()
        ctx.set_source_rgb(0.95, 0.97, 1.0)
        ctx.arc(gx, gy, 3.8, 0, math.tau)
        ctx.fill()
        rrect(ctx, 616, 41, 8, 3, 1.5)
        ctx.set_source_rgb(0.42, 0.50, 0.60)
        ctx.fill()

        # 6. Terminal / CMD icon (x=664)
        rrect(ctx, 652, 12, 24, 22, 4)
        ctx.set_source_rgb(0.14, 0.16, 0.20)
        ctx.fill()
        ctx.set_source_rgb(0.92, 0.96, 1.0)
        ctx.set_line_width(1.6)
        ctx.move_to(657, 19)
        ctx.line_to(661, 23)
        ctx.line_to(657, 27)
        ctx.stroke()
        ctx.move_to(663, 27)
        ctx.line_to(669, 27)
        ctx.stroke()

        # Right System Tray: Wi-Fi, Speaker, Battery, 2-line Clock
        ctx.set_source_rgb(0.18, 0.20, 0.24)
        ctx.set_line_width(1.3)
        # Wi-Fi arcs
        wx, wy = 900, 27
        for r in (3, 6, 9):
            ctx.arc(wx, wy, r, -math.pi * 0.78, -math.pi * 0.22)
            ctx.stroke()
        # Battery
        rrect(ctx, 916, 18, 16, 9, 2)
        ctx.stroke()
        ctx.rectangle(918, 20, 11, 5)
        ctx.fill()
        ctx.rectangle(933, 20.5, 2, 4)
        ctx.fill()

        # Stacked Windows 11 clock
        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        ctx.set_font_size(10.8)
        ctx.set_source_rgb(0.12, 0.14, 0.18)
        t_str = time.strftime("%I:%M %p").lstrip("0")
        d_str = time.strftime("%m/%d/%Y")
        te = ctx.text_extents(t_str)
        de = ctx.text_extents(d_str)
        ctx.move_to(SCREEN_W - te.width - 14, 20)
        ctx.show_text(t_str)
        ctx.move_to(SCREEN_W - de.width - 14, 34)
        ctx.show_text(d_str)
        return False

    def on_win_click(_da, ev):
        if 516 <= ev.x <= 552:
            spawn_detached(["wine", "winefile.exe"], wine_env)
        elif 556 <= ev.x <= 596:
            spawn_detached(["wine", "notepad.exe", "C:\\welcome.txt"], wine_env)
        elif 600 <= ev.x <= 640:
            spawn_detached(["wine", "winecfg.exe"], wine_env)
        elif 646 <= ev.x <= 684:
            spawn_detached(["wine", "wineconsole", "cmd"], wine_env)
        return True

    da.connect("draw", draw_win_bar)
    da.connect("button-press-event", on_win_click)
    GLib.timeout_add_seconds(10, lambda: (da.queue_draw(), True)[1])
    bar.show_all()


# ---------------------------------------------------------------------------
# 3. macOS SEQUOIA TOP MENU BAR + FLOATING GLASS DOCK
# ---------------------------------------------------------------------------

def build_macos_shell():
    wp = load_png("macos-sequoia.png")
    frost_light = load_png("macos-sequoia-frosted-light.png")

    gnustep_env = {
        "GNUSTEP_USER_ROOT": "/root/GNUstep",
        "XDG_RUNTIME_DIR": "/tmp",
    }

    # A. Top Translucent macOS Menu Bar (1024 x 26)
    top = Gtk.Window()
    set_dock_hints(top, 0, 0, SCREEN_W, 26, strut_side="top")
    top_da = Gtk.DrawingArea()
    top.add(top_da)

    def draw_mac_bar(_da, ctx: cairo.Context):
        draw_cropped(ctx, frost_light, 0, 0, SCREEN_W, 26)
        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.34)
        ctx.rectangle(0, 0, SCREEN_W, 26)
        ctx.fill()
        ctx.set_source_rgba(0, 0, 0, 0.10)
        ctx.rectangle(0, 25, SCREEN_W, 1)
        ctx.fill()

        # Left: clean geometric Apple/Cocoa emblem (command-leaf) + TextEdit + menus
        ctx.set_source_rgb(0.11, 0.11, 0.13)
        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
        ctx.set_font_size(13)
        ctx.move_to(14, 17.5)
        ctx.show_text("⌘")

        ctx.set_font_size(12.0)
        ctx.move_to(38, 17.5)
        ctx.show_text("TextEdit")

        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        ctx.set_source_rgba(0.11, 0.11, 0.13, 0.90)
        mx = 104
        for item in ("File", "Edit", "Format", "View", "Window", "Help"):
            ctx.move_to(mx, 17.5)
            ctx.show_text(item)
            mx += ctx.text_extents(item).width + 18

        # Right: Wi-Fi, Spotlight, Control Center sliders, macOS date & time
        ctx.set_source_rgb(0.12, 0.12, 0.14)
        ctx.set_line_width(1.3)
        # Wi-Fi
        for r in (2.8, 5.5, 8.2):
            ctx.new_sub_path()
            ctx.arc(822, 18, r, -math.pi * 0.78, -math.pi * 0.22)
            ctx.stroke()
        # Spotlight
        ctx.new_sub_path()
        ctx.arc(845, 12, 4.2, 0, math.tau)
        ctx.stroke()
        ctx.move_to(848.2, 15.2)
        ctx.line_to(851.5, 18.5)
        ctx.stroke()
        # Control Center mini toggles
        rrect(ctx, 862, 8.5, 13, 4.5, 2.2)
        ctx.stroke()
        ctx.new_sub_path()
        ctx.arc(872.5, 10.7, 2.0, 0, math.tau)
        ctx.fill()
        rrect(ctx, 862, 14.5, 13, 4.5, 2.2)
        ctx.stroke()
        ctx.new_sub_path()
        ctx.arc(864.5, 16.7, 2.0, 0, math.tau)
        ctx.fill()

        dt = time.strftime("%a %b %d  %I:%M %p").replace(" 0", " ")
        ctx.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
        ctx.set_font_size(11.8)
        ext = ctx.text_extents(dt)
        ctx.move_to(SCREEN_W - ext.width - 14, 17.5)
        ctx.show_text(dt)
        return False

    top_da.connect("draw", draw_mac_bar)
    GLib.timeout_add_seconds(10, lambda: (top_da.queue_draw(), True)[1])

    # B. Floating Glass Bottom Dock (332 x 56 at bottom center)
    dw, dh = 332, 56
    dx, dy = (SCREEN_W - dw) // 2, SCREEN_H - dh - 8
    dock = Gtk.Window()
    set_dock_hints(dock, dx, dy, dw, dh, strut_side="bottom")
    dock_da = Gtk.DrawingArea()
    dock_da.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
    dock.add(dock_da)

    def draw_mac_dock(_da, ctx: cairo.Context):
        draw_cropped(ctx, wp, dx, dy, dw, dh)
        rrect(ctx, 1, 1, dw - 2, dh - 2, 16)
        ctx.save()
        ctx.clip()
        draw_cropped(ctx, frost_light, dx, dy, dw, dh)
        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.34)
        ctx.rectangle(0, 0, dw, dh)
        ctx.fill()
        ctx.restore()
        rrect(ctx, 1, 1, dw - 2, dh - 2, 16)
        ctx.set_source_rgba(1.0, 1.0, 1.0, 0.62)
        ctx.set_line_width(1.2)
        ctx.stroke()

        iy = 8
        isz = 36

        # 1. Finder (x=16)
        rrect(ctx, 16, iy, isz, isz, 9)
        lg = cairo.LinearGradient(16, iy, 16, iy + isz)
        lg.add_color_stop_rgb(0, 0.25, 0.68, 0.99)
        lg.add_color_stop_rgb(1, 0.08, 0.42, 0.92)
        ctx.set_source(lg)
        ctx.fill()
        # White right half of Finder face
        ctx.save()
        rrect(ctx, 16, iy, isz, isz, 9)
        ctx.clip()
        ctx.set_source_rgb(0.95, 0.97, 1.0)
        ctx.rectangle(34, iy, 20, isz)
        ctx.fill()
        ctx.restore()
        # Smile & eyes
        ctx.set_source_rgb(0.10, 0.24, 0.48)
        ctx.set_line_width(1.8)
        ctx.move_to(26, iy + 11)
        ctx.line_to(26, iy + 16)
        ctx.move_to(42, iy + 11)
        ctx.line_to(42, iy + 16)
        ctx.stroke()
        ctx.arc(34, iy + 20, 9.5, 0.2 * math.pi, 0.8 * math.pi)
        ctx.stroke()

        # 2. TextEdit (x=66, active!)
        rrect(ctx, 66, iy, isz, isz, 9)
        ctx.set_source_rgb(0.98, 0.97, 0.94)
        ctx.fill()
        ctx.set_source_rgb(0.84, 0.82, 0.78)
        for ly in range(iy + 8, iy + 32, 5):
            ctx.rectangle(72, ly, 24, 1.2)
            ctx.fill()
        # Diagonal nib pen
        ctx.set_source_rgb(0.24, 0.36, 0.56)
        ctx.set_line_width(3.2)
        ctx.move_to(82, iy + 27)
        ctx.line_to(96, iy + 11)
        ctx.stroke()
        ctx.set_source_rgb(0.18, 0.20, 0.24)
        ctx.arc(84, iy + isz + 6, 2.0, 0, math.tau)
        ctx.fill()

        # 3. Terminal (x=116, active!)
        rrect(ctx, 116, iy, isz, isz, 9)
        lg = cairo.LinearGradient(116, iy, 116, iy + isz)
        lg.add_color_stop_rgb(0, 0.24, 0.26, 0.30)
        lg.add_color_stop_rgb(1, 0.10, 0.11, 0.14)
        ctx.set_source(lg)
        ctx.fill()
        ctx.set_source_rgb(0.94, 0.96, 0.99)
        ctx.set_line_width(2.0)
        ctx.move_to(124, iy + 13)
        ctx.line_to(130, iy + 18)
        ctx.line_to(124, iy + 23)
        ctx.stroke()
        ctx.move_to(133, iy + 23)
        ctx.line_to(142, iy + 23)
        ctx.stroke()
        ctx.set_source_rgb(0.18, 0.20, 0.24)
        ctx.arc(134, iy + isz + 6, 2.0, 0, math.tau)
        ctx.fill()

        # 4. Calculator (x=166)
        rrect(ctx, 166, iy, isz, isz, 9)
        ctx.set_source_rgb(0.22, 0.23, 0.26)
        ctx.fill()
        ctx.set_source_rgb(0.38, 0.40, 0.44)
        for ry in (15, 22, 29):
            for rx in (172, 179, 186):
                ctx.arc(rx, iy + ry, 2.2, 0, math.tau)
                ctx.fill()
        ctx.set_source_rgb(0.98, 0.56, 0.12)
        for ry in (15, 22, 29):
            ctx.arc(194, iy + ry, 2.3, 0, math.tau)
            ctx.fill()

        # 5. System Settings (x=216)
        rrect(ctx, 216, iy, isz, isz, 9)
        lg = cairo.LinearGradient(216, iy, 216, iy + isz)
        lg.add_color_stop_rgb(0, 0.86, 0.88, 0.91)
        lg.add_color_stop_rgb(1, 0.62, 0.65, 0.70)
        ctx.set_source(lg)
        ctx.fill()
        ctx.set_source_rgb(0.28, 0.30, 0.34)
        ctx.set_line_width(2.6)
        ctx.arc(234, iy + 18, 8.5, 0, math.tau)
        ctx.stroke()

        # Divider hairline
        ctx.set_source_rgba(0.18, 0.20, 0.24, 0.25)
        ctx.rectangle(266, 12, 1.2, 32)
        ctx.fill()

        # 6. Trash (x=280)
        rrect(ctx, 282, iy + 6, 30, 28, 6)
        ctx.set_source_rgba(0.88, 0.90, 0.94, 0.85)
        ctx.fill()
        ctx.set_source_rgba(0.45, 0.48, 0.54, 0.75)
        ctx.set_line_width(1.3)
        for lx in (289, 297, 305):
            ctx.move_to(lx, iy + 11)
            ctx.line_to(lx, iy + 29)
            ctx.stroke()
        return False

    def on_mac_dock_click(_da, ev):
        if 60 <= ev.x <= 108:
            spawn_detached(
                ["/usr/lib/aarch64-linux-gnu/GNUstep/Applications/TextEdit.app/TextEdit", "/tmp/Welcome.txt"],
                gnustep_env,
            )
        elif 110 <= ev.x <= 158:
            spawn_detached(
                ["/usr/lib/aarch64-linux-gnu/GNUstep/Applications/Terminal.app/Terminal"],
                gnustep_env,
            )
        elif 160 <= ev.x <= 208:
            spawn_detached(["xcalc"])
        return True

    dock_da.connect("draw", draw_mac_dock)
    dock_da.connect("button-press-event", on_mac_dock_click)

    top.show_all()
    dock.show_all()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--os", choices=["linux", "windows", "macos"], required=True)
    args = ap.parse_args()

    if args.os == "linux":
        build_linux_shell()
    elif args.os == "windows":
        build_windows_shell()
    elif args.os == "macos":
        build_macos_shell()

    Gtk.main()


if __name__ == "__main__":
    main()
