#!/usr/bin/env python3
"""Generate silky, studio-grade 1024x640 wallpapers + pre-blurred frosted layers
for the Linux (unkernel.dev), Windows 11 (Bloom), and macOS (Sequoia/Sonoma) browser VMs."""

import math
import os
import random
import sys
import cairo
from PIL import Image, ImageChops, ImageFilter

W, H = 1024, 640


def surface_to_pil(surf: cairo.ImageSurface) -> Image.Image:
    buf = surf.get_data()
    return Image.frombuffer("RGBA", (surf.get_width(), surf.get_height()), buf, "raw", "BGRA", 0, 1).copy()


def add_subtle_dither(img: Image.Image) -> Image.Image:
    """Prevent 8-bit gradient banding on smooth atmospheric wallpapers."""
    rng = random.Random(1337)
    noise = Image.frombytes("L", (W, H), bytes(rng.randrange(126, 130) for _ in range(W * H)))
    r, g, b = img.convert("RGB").split()
    def blend(ch):
        return ImageChops.add(ImageChops.subtract(ch, Image.new("L", (W, H), 2)), noise, scale=1, offset=-126)
    return Image.merge("RGB", (blend(r), blend(g), blend(b)))


def save_with_frosts(img: Image.Image, out_dir: str, name: str):
    rgb = add_subtle_dither(img)
    rgb.save(os.path.join(out_dir, f"{name}.png"), optimize=True)

    # Pre-blurred frosted light layer (Windows 11 Mica / macOS menu bar & Dock)
    blurred_l = rgb.filter(ImageFilter.GaussianBlur(radius=24)).convert("RGBA")
    frost_l = Image.new("RGBA", (W, H), (246, 248, 252, 186))
    Image.alpha_composite(blurred_l, frost_l).convert("RGB").save(
        os.path.join(out_dir, f"{name}-frosted-light.png"), optimize=True
    )

    # Frosted light acrylic body matching unkernel.dev's signature terminal glass
    blurred_t = rgb.filter(ImageFilter.GaussianBlur(radius=28)).convert("RGBA")
    frost_t = Image.new("RGBA", (W, H), (218, 224, 230, 198))
    Image.alpha_composite(blurred_t, frost_t).convert("RGB").save(
        os.path.join(out_dir, f"{name}-frosted-term.png"), optimize=True
    )

    # Pre-blurred frosted dark layer (unkernel.dev dark top status bar)
    blurred_d = rgb.filter(ImageFilter.GaussianBlur(radius=18)).convert("RGBA")
    frost_d = Image.new("RGBA", (W, H), (10, 15, 22, 192))
    Image.alpha_composite(blurred_d, frost_d).convert("RGB").save(
        os.path.join(out_dir, f"{name}-frosted-dark.png"), optimize=True
    )


def gen_linux_unkernel() -> Image.Image:
    """Atmospheric twilight harbor / misty nocturnal ridge (unkernel.dev aesthetic)."""
    rng = random.Random(2026)
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, W, H)
    ctx = cairo.Context(surf)
    horizon = 398

    # Deep moody nocturnal blue-slate sky
    sky = cairo.LinearGradient(0, 0, W * 0.2, horizon)
    sky.add_color_stop_rgb(0.00, 0.032, 0.056, 0.086)
    sky.add_color_stop_rgb(0.45, 0.058, 0.112, 0.158)
    sky.add_color_stop_rgb(0.84, 0.125, 0.205, 0.250)
    sky.add_color_stop_rgb(1.00, 0.205, 0.270, 0.295)
    ctx.set_source(sky)
    ctx.rectangle(0, 0, W, horizon)
    ctx.fill()

    # Soft twilight haze blooms across center-upper sky (makes frosted glass glow!)
    for gx, gy, r, col in [
        (460, 250, 380, (0.48, 0.62, 0.70, 0.26)),
        (680, 310, 320, (0.62, 0.56, 0.46, 0.18)),
        (240, 330, 290, (0.42, 0.54, 0.62, 0.18)),
    ]:
        g = cairo.RadialGradient(gx, gy, 10, gx, gy, r)
        g.add_color_stop_rgba(0, *col)
        g.add_color_stop_rgba(1, col[0], col[1], col[2], 0.0)
        ctx.set_source(g)
        ctx.rectangle(0, 0, W, horizon)
        ctx.fill()

    # Soft distant misty mountain / bridge headland silhouettes (organic, not boxy)
    def silhouette(pts, rgba):
        ctx.new_path()
        ctx.move_to(0, horizon)
        for i, (x, y) in enumerate(pts):
            if i == 0:
                ctx.line_to(x, y)
            else:
                px, py = pts[i - 1]
                mx = (px + x) * 0.5
                ctx.curve_to(mx, py, mx, y, x, y)
        ctx.line_to(W, horizon)
        ctx.close_path()
        ctx.set_source_rgba(*rgba)
        ctx.fill()

    silhouette(
        [(0, 310), (140, 265), (320, 332), (540, 355), (760, 295), (910, 258), (1024, 292)],
        (0.055, 0.095, 0.130, 0.78),
    )
    silhouette(
        [(0, 345), (120, 318), (260, 362), (480, 382), (730, 342), (880, 305), (1024, 330)],
        (0.032, 0.058, 0.082, 0.92),
    )

    # Subtle architectural skyline silhouettes on far left and far right edges (like unkernel.dev)
    towers = [
        (0, 36, 98), (32, 28, 124), (56, 34, 88), (88, 22, 138), (108, 30, 96), (136, 24, 72),
        (820, 26, 76), (844, 32, 112), (874, 24, 146), (896, 38, 102), (932, 30, 128), (960, 36, 94), (992, 36, 118),
    ]
    for bx, bw, bh in towers:
        by = horizon - bh
        ctx.set_source_rgba(0.020, 0.038, 0.055, 0.96)
        ctx.rectangle(bx, by, bw, bh)
        ctx.fill()
        # Tiny crisp architectural window slits
        for wy in range(by + 8, horizon - 10, 7):
            for wx in range(bx + 4, bx + bw - 5, 6):
                if rng.random() < 0.22:
                    if rng.random() < 0.72:
                        ctx.set_source_rgba(0.98, 0.84, 0.56, rng.uniform(0.35, 0.85))
                    else:
                        ctx.set_source_rgba(0.75, 0.88, 0.98, rng.uniform(0.25, 0.60))
                    ctx.rectangle(wx, wy, 2.4, 2.0)
                    ctx.fill()

    # Subtle irregular distant harbor pinpoints (tiny, atmospheric, NOT uniform balls)
    for _ in range(42):
        lx = rng.choice([rng.uniform(8, 230), rng.uniform(760, 1016), rng.uniform(230, 760)])
        ly = horizon - rng.uniform(2, 14)
        rad = rng.uniform(3.5, 9.0)
        g = cairo.RadialGradient(lx, ly, 0.5, lx, ly, rad)
        g.add_color_stop_rgba(0.0, 1.0, 0.88, 0.62, rng.uniform(0.45, 0.85))
        g.add_color_stop_rgba(1.0, 1.0, 0.74, 0.36, 0.0)
        ctx.set_source(g)
        ctx.arc(lx, ly, rad, 0, math.tau)
        ctx.fill()

    # Smooth glassy water reflection below horizon
    img = surface_to_pil(surf).convert("RGB")
    wh = H - horizon
    sky_crop = img.crop((0, horizon - wh, W, horizon)).transpose(Image.FLIP_TOP_BOTTOM)
    # Vertical soft blur + horizontal shimmer for calm night water
    refl = sky_crop.filter(ImageFilter.GaussianBlur(radius=3.5))
    src = refl.load()
    water = Image.new("RGB", (W, wh))
    dst = water.load()
    for y in range(wh):
        t = y / max(1, wh - 1)
        shift = int(round(math.sin(y * 0.22) * (1.5 + 4.5 * t) + math.sin(y * 0.55) * 1.5))
        fade = 0.68 - 0.38 * (t ** 1.1)
        shimmer = 1.0 + 0.05 * math.sin(y * 0.85)
        for x in range(W):
            r, g, b = src[(x + shift) % W, y]
            dst[x, y] = (
                min(255, int(r * fade * shimmer)),
                min(255, int((g * 1.05 + 3) * fade * shimmer)),
                min(255, int((b * 1.12 + 7) * fade * shimmer)),
            )
    img.paste(water, (0, horizon))
    return img.filter(ImageFilter.GaussianBlur(radius=0.6))


def gen_windows_11() -> Image.Image:
    """Silky photorealistic Windows 11 Bloom wallpaper (soft 3D layered blue silk petals)."""
    scale = 2
    sw, sh = W * scale, H * scale
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, sw, sh)
    ctx = cairo.Context(surf)
    ctx.scale(scale, scale)

    # Studio luminous light-blue backdrop
    bg = cairo.RadialGradient(540, 290, 20, 512, 320, 740)
    bg.add_color_stop_rgb(0.00, 0.945, 0.972, 0.998)
    bg.add_color_stop_rgb(0.50, 0.855, 0.922, 0.980)
    bg.add_color_stop_rgb(1.00, 0.720, 0.840, 0.950)
    ctx.set_source(bg)
    ctx.rectangle(0, 0, W, H)
    ctx.fill()

    def petal_layer(cx, cy, rx, ry, angle_deg, c1, c2, c3, shadow_alpha=0.22):
        # Soft blurred drop shadow on separate surface for silky 3D depth
        sh_surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, sw, sh)
        sctx = cairo.Context(sh_surf)
        sctx.scale(scale, scale)
        sctx.translate(cx + 8, cy + 18)
        sctx.rotate(math.radians(angle_deg))
        sctx.move_to(-rx, 0)
        sctx.curve_to(-rx * 0.68, -ry * 1.25, rx * 0.48, -ry * 1.15, rx, -ry * 0.08)
        sctx.curve_to(rx * 0.76, ry * 1.05, -rx * 0.45, ry * 1.18, -rx, 0)
        sctx.close_path()
        sctx.set_source_rgba(0.02, 0.14, 0.40, shadow_alpha)
        sctx.fill()
        sh_img = surface_to_pil(sh_surf).filter(ImageFilter.GaussianBlur(radius=22))

        p_surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, sw, sh)
        pctx = cairo.Context(p_surf)
        pctx.scale(scale, scale)
        pctx.translate(cx, cy)
        pctx.rotate(math.radians(angle_deg))
        pctx.move_to(-rx, 0)
        pctx.curve_to(-rx * 0.68, -ry * 1.25, rx * 0.48, -ry * 1.15, rx, -ry * 0.08)
        pctx.curve_to(rx * 0.76, ry * 1.05, -rx * 0.45, ry * 1.18, -rx, 0)
        pctx.close_path()
        lg = cairo.LinearGradient(-rx, -ry * 0.9, rx, ry * 0.85)
        lg.add_color_stop_rgba(0.00, *c1)
        lg.add_color_stop_rgba(0.50, *c2)
        lg.add_color_stop_rgba(1.00, *c3)
        pctx.set_source(lg)
        pctx.fill()
        # Soft translucent top highlight sheen (zero hard stroke!)
        hg = cairo.RadialGradient(-rx * 0.25, -ry * 0.35, 8, -rx * 0.1, -ry * 0.2, rx * 0.95)
        hg.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.28)
        hg.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.0)
        pctx.set_operator(cairo.OPERATOR_ATOP)
        pctx.set_source(hg)
        pctx.rectangle(-rx * 1.2, -ry * 1.4, rx * 2.4, ry * 2.8)
        pctx.fill()
        p_img = surface_to_pil(p_surf).filter(ImageFilter.GaussianBlur(radius=1.2))
        return sh_img, p_img

    canvas = surface_to_pil(surf)
    petals = [
        (540, 370, 275, 138, -20, (0.01, 0.19, 0.56, 0.96), (0.04, 0.35, 0.78, 0.96), (0.14, 0.54, 0.92, 0.92)),
        (448, 326, 250, 130, 22,  (0.02, 0.24, 0.64, 0.95), (0.08, 0.45, 0.86, 0.96), (0.28, 0.68, 0.98, 0.92)),
        (615, 292, 240, 124, -34, (0.05, 0.34, 0.78, 0.95), (0.16, 0.58, 0.95, 0.96), (0.50, 0.82, 1.00, 0.94)),
        (492, 256, 215, 118, -6,  (0.07, 0.42, 0.86, 0.92), (0.26, 0.68, 0.98, 0.95), (0.66, 0.89, 1.00, 0.95)),
        (566, 338, 195, 102, 14,  (0.12, 0.52, 0.94, 0.90), (0.40, 0.78, 1.00, 0.94), (0.80, 0.94, 1.00, 0.96)),
        (518, 294, 152, 82,  -22, (0.22, 0.64, 0.98, 0.88), (0.58, 0.86, 1.00, 0.94), (0.91, 0.97, 1.00, 0.97)),
    ]
    for p in petals:
        sh_img, p_img = petal_layer(*p)
        canvas = Image.alpha_composite(canvas, sh_img)
        canvas = Image.alpha_composite(canvas, p_img)

    return canvas.resize((W, H), Image.Resampling.LANCZOS).convert("RGB")


def gen_macos_sequoia() -> Image.Image:
    """macOS Big Sur / Sonoma / Sequoia velvety silk gradient folds (zero hard outlines)."""
    scale = 2
    sw, sh = W * scale, H * scale
    surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, sw, sh)
    ctx = cairo.Context(surf)
    ctx.scale(scale, scale)

    # Luminous Apple-grade twilight sky gradient
    sky = cairo.LinearGradient(0, 0, W * 0.8, H)
    sky.add_color_stop_rgb(0.00, 0.055, 0.165, 0.340)
    sky.add_color_stop_rgb(0.35, 0.120, 0.390, 0.575)
    sky.add_color_stop_rgb(0.68, 0.340, 0.640, 0.720)
    sky.add_color_stop_rgb(1.00, 0.960, 0.760, 0.580)
    ctx.set_source(sky)
    ctx.rectangle(0, 0, W, H)
    ctx.fill()

    canvas = surface_to_pil(surf)

    def silk_fold(pts, stops, blur_r=14, shadow_alpha=0.22):
        # Soft drop shadow
        sh_surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, sw, sh)
        sctx = cairo.Context(sh_surf)
        sctx.scale(scale, scale)
        sctx.move_to(-20, H + 40)
        sctx.line_to(-20, pts[0][1] - 6)
        for i in range(len(pts) - 1):
            x0, y0 = pts[i]
            x1, y1 = pts[i + 1]
            mx = (x0 + x1) * 0.5
            sctx.curve_to(mx, y0 - 6, mx, y1 - 6, x1, y1 - 6)
        sctx.line_to(W + 20, H + 40)
        sctx.close_path()
        sctx.set_source_rgba(0.04, 0.06, 0.16, shadow_alpha)
        sctx.fill()
        sh_img = surface_to_pil(sh_surf).filter(ImageFilter.GaussianBlur(radius=blur_r * 1.6))

        w_surf = cairo.ImageSurface(cairo.FORMAT_ARGB32, sw, sh)
        wctx = cairo.Context(w_surf)
        wctx.scale(scale, scale)
        wctx.move_to(-20, H + 40)
        wctx.line_to(-20, pts[0][1])
        for i in range(len(pts) - 1):
            x0, y0 = pts[i]
            x1, y1 = pts[i + 1]
            mx = (x0 + x1) * 0.5
            wctx.curve_to(mx, y0, mx, y1, x1, y1)
        wctx.line_to(W + 20, H + 40)
        wctx.close_path()
        min_y = min(y for _, y in pts)
        lg = cairo.LinearGradient(0, min_y - 10, W * 0.45, H)
        for s, r, g, b, a in stops:
            lg.add_color_stop_rgba(s, r, g, b, a)
        wctx.set_source(lg)
        wctx.fill()
        w_img = surface_to_pil(w_surf).filter(ImageFilter.GaussianBlur(radius=blur_r))
        return sh_img, w_img

    folds = [
        ([(0, 210), (220, 118), (500, 224), (790, 96), (1044, 178)],
         [(0.0, 0.99, 0.56, 0.46, 0.92), (0.38, 0.88, 0.34, 0.56, 0.95), (0.80, 0.34, 0.22, 0.58, 0.98)], 6),
        ([(0, 310), (260, 218), (560, 316), (835, 202), (1044, 272)],
         [(0.0, 0.98, 0.72, 0.44, 0.88), (0.34, 0.24, 0.68, 0.76, 0.94), (0.76, 0.12, 0.36, 0.62, 0.98)], 5),
        ([(0, 412), (290, 336), (600, 424), (865, 318), (1044, 382)],
         [(0.0, 0.16, 0.56, 0.78, 0.96), (0.48, 0.11, 0.32, 0.60, 0.98), (1.0, 0.06, 0.15, 0.34, 1.0)], 4),
        ([(0, 512), (320, 456), (650, 528), (900, 444), (1044, 492)],
         [(0.0, 0.08, 0.30, 0.48, 0.98), (0.55, 0.05, 0.16, 0.30, 1.0), (1.0, 0.03, 0.08, 0.18, 1.0)], 3),
    ]
    for pts, stops, br in folds:
        sh_img, w_img = silk_fold(pts, stops, blur_r=br)
        canvas = Image.alpha_composite(canvas, sh_img)
        canvas = Image.alpha_composite(canvas, w_img)

    return canvas.resize((W, H), Image.Resampling.LANCZOS).convert("RGB")


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/computaco/wallpapers"
    os.makedirs(out_dir, exist_ok=True)
    save_with_frosts(gen_linux_unkernel(), out_dir, "linux-unkernel")
    save_with_frosts(gen_windows_11(), out_dir, "windows-11")
    save_with_frosts(gen_macos_sequoia(), out_dir, "macos-sequoia")
    print(f"Generated wallpapers in {out_dir}")


if __name__ == "__main__":
    main()
