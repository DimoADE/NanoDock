#!/usr/bin/env python3
"""Generate multi-resolution macOS-style NanoArchive file association icons (.ico).

Produces five color-coded rounded-document archive icons in packaging/windows/assets/:
  - archive-zip.ico     (macOS Blue  #0A84FF, "ZIP")
  - archive-7z.ico      (Purple      #7C3AED, "7Z")
  - archive-rar.ico     (Amber       #D97706, "RAR")
  - archive-tar.ico     (Teal        #0D9488, "TAR")
  - archive-generic.ico (Slate       #475569, "ARC")

Pure Python standard library (zero third-party dependencies) so CI and local
builds reproduce every icon deterministically.
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

SIZES = [256, 128, 64, 48, 32, 24, 16]

VARIANTS: list[tuple[str, str, str, str]] = [
    ("archive-zip.ico", "ZIP", "#0A84FF", "#0060DF"),
    ("archive-7z.ico", "7Z", "#7C3AED", "#5B21B6"),
    ("archive-rar.ico", "RAR", "#D97706", "#B45309"),
    ("archive-tar.ico", "TAR", "#0D9488", "#0F766E"),
    ("archive-generic.ico", "ARC", "#475569", "#334155"),
]


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else hi if v > hi else v


def smoothstep(edge0: float, edge1: float, x: float) -> float:
    t = clamp((x - edge0) / (edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)


def mix(a: float, b: float, t: float) -> float:
    return a * (1.0 - t) + b * t


def blend_over(
    dst: tuple[float, float, float, float], src: tuple[float, float, float, float]
) -> tuple[float, float, float, float]:
    sr, sg, sb, sa = src
    if sa <= 1e-6:
        return dst
    dr, dg, db, da = dst
    inv = 1.0 - sa
    out_a = sa + da * inv
    if out_a <= 1e-6:
        return (0.0, 0.0, 0.0, 0.0)
    out_r = (sr * sa + dr * da * inv) / out_a
    out_g = (sg * sa + dg * da * inv) / out_a
    out_b = (sb * sa + db * da * inv) / out_a
    return (out_r, out_g, out_b, out_a)


def hex_rgb(hex_str: str) -> tuple[float, float, float]:
    h = hex_str.lstrip("#")
    return (
        int(h[0:2], 16) / 255.0,
        int(h[2:4], 16) / 255.0,
        int(h[4:6], 16) / 255.0,
    )


def sd_rounded_rect(
    x: float, y: float, left: float, top: float, width: float, height: float, radius: float
) -> float:
    cx = left + width * 0.5
    cy = top + height * 0.5
    bx = width * 0.5 - radius
    by = height * 0.5 - radius
    qx = abs(x - cx) - bx
    qy = abs(y - cy) - by
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - radius


def sd_segment(
    px: float, py: float, ax: float, ay: float, bx: float, by: float
) -> float:
    pax = px - ax
    pay = py - ay
    bax = bx - ax
    bay = by - ay
    denom = bax * bax + bay * bay
    h = clamp((pax * bax + pay * bay) / denom) if denom > 1e-9 else 0.0
    return math.hypot(pax - bax * h, pay - bay * h)


def sd_arc_right(
    px: float, py: float, cx: float, cy: float, radius: float
) -> float:
    """Right half-circle centered at (cx, cy) with given radius."""
    dx = px - cx
    dy = py - cy
    if dx >= 0.0:
        return abs(math.hypot(dx, dy) - radius)
    return min(math.hypot(dx, dy - radius), math.hypot(dx, dy + radius))


def sd_arc_left(
    px: float, py: float, cx: float, cy: float, radius: float
) -> float:
    """Left half-circle centered at (cx, cy) with given radius."""
    dx = px - cx
    dy = py - cy
    if dx <= 0.0:
        return abs(math.hypot(dx, dy) - radius)
    return min(math.hypot(dx, dy - radius), math.hypot(dx, dy + radius))


def sd_glyph(ch: str, u: float, v: float) -> float:
    """Normalized glyph SDF in box u in [0, 1], v in [0, 1] (top=0, bottom=1)."""
    if ch == "Z":
        return min(
            sd_segment(u, v, 0.08, 0.10, 0.92, 0.10),
            sd_segment(u, v, 0.92, 0.10, 0.08, 0.90),
            sd_segment(u, v, 0.08, 0.90, 0.92, 0.90),
        )
    if ch == "I":
        return min(
            sd_segment(u, v, 0.50, 0.10, 0.50, 0.90),
            sd_segment(u, v, 0.24, 0.10, 0.76, 0.10),
            sd_segment(u, v, 0.24, 0.90, 0.76, 0.90),
        )
    if ch == "P":
        return min(
            sd_segment(u, v, 0.16, 0.10, 0.16, 0.90),
            sd_segment(u, v, 0.16, 0.10, 0.58, 0.10),
            sd_segment(u, v, 0.16, 0.54, 0.58, 0.54),
            sd_arc_right(u, v, 0.58, 0.32, 0.22),
        )
    if ch == "7":
        return min(
            sd_segment(u, v, 0.08, 0.10, 0.92, 0.10),
            sd_segment(u, v, 0.92, 0.10, 0.34, 0.90),
        )
    if ch == "R":
        return min(
            sd_segment(u, v, 0.14, 0.10, 0.14, 0.90),
            sd_segment(u, v, 0.14, 0.10, 0.56, 0.10),
            sd_segment(u, v, 0.14, 0.52, 0.56, 0.52),
            sd_arc_right(u, v, 0.56, 0.31, 0.21),
            sd_segment(u, v, 0.52, 0.52, 0.86, 0.90),
        )
    if ch == "A":
        return min(
            sd_segment(u, v, 0.50, 0.10, 0.10, 0.90),
            sd_segment(u, v, 0.50, 0.10, 0.90, 0.90),
            sd_segment(u, v, 0.25, 0.64, 0.75, 0.64),
        )
    if ch == "T":
        return min(
            sd_segment(u, v, 0.08, 0.10, 0.92, 0.10),
            sd_segment(u, v, 0.50, 0.10, 0.50, 0.90),
        )
    if ch == "C":
        return min(
            sd_arc_left(u, v, 0.56, 0.50, 0.40),
            sd_segment(u, v, 0.56, 0.10, 0.84, 0.16),
            sd_segment(u, v, 0.56, 0.90, 0.84, 0.84),
        )
    return 10.0


def sd_label(label: str, x: float, y: float) -> float:
    """Signed distance to centered geometric label inside pill (x in 24..232, y in 154..220)."""
    n = len(label)
    glyph_h = 36.0
    glyph_w = 27.0 if n == 3 else 31.0
    gap = 10.0 if n == 3 else 12.0
    total_w = n * glyph_w + (n - 1) * gap
    start_x = 128.0 - total_w * 0.5
    top_y = 187.0 - glyph_h * 0.5
    stroke_r = 3.9

    if y < top_y - stroke_r - 4.0 or y > top_y + glyph_h + stroke_r + 4.0:
        return 100.0
    if x < start_x - stroke_r - 4.0 or x > start_x + total_w + stroke_r + 4.0:
        return 100.0

    best = 100.0
    scale_xy = min(glyph_w, glyph_h)
    v = (y - top_y) / glyph_h
    for idx, ch in enumerate(label):
        gx0 = start_x + idx * (glyph_w + gap)
        u = (x - gx0) / glyph_w
        if -0.35 <= u <= 1.35:
            d_norm = sd_glyph(ch, u, v)
            best = min(best, d_norm * scale_xy - stroke_r)
    return best


PAGE_TOP = hex_rgb("#FFFFFF")
PAGE_BOT = hex_rgb("#E8EDF3")
FOLD_TOP = hex_rgb("#F8FAFC")
FOLD_BOT = hex_rgb("#CBD5E1")
CHARCOAL = hex_rgb("#1E293B")
ZIP_TRACK = hex_rgb("#94A3B8")
ZIP_TOOTH = hex_rgb("#475569")
WHITE = (1.0, 1.0, 1.0)


def sd_document(x: float, y: float) -> float:
    """Rounded vertical document with 45-degree dog-ear cut at top-right."""
    d_rect = sd_rounded_rect(x, y, 38.0, 14.0, 180.0, 228.0, 24.0)
    # Cut plane: x + y <= 166 + 14 + 52 = 232 -> (x - 166) + (y - 66) <= 0
    d_cut = ((x - 166.0) + (y - 66.0)) * 0.70710678
    return max(d_rect, d_cut)


def sample_pixel(
    x: float,
    y: float,
    aa: float,
    label: str,
    pill_top: tuple[float, float, float],
    pill_bot: tuple[float, float, float],
) -> tuple[float, float, float, float]:
    """Evaluate macOS-style archive document icon in canonical 256x256 space."""
    if x < 16.0 or x > 240.0 or y < 8.0 or y > 250.0:
        return (0.0, 0.0, 0.0, 0.0)

    col = (0.0, 0.0, 0.0, 0.0)

    # 1. Soft document drop shadow
    d_doc_sh = sd_document(x, y - 4.0)
    if d_doc_sh < 10.0:
        sh_cov = (1.0 - smoothstep(-2.0, 10.0, d_doc_sh)) * 0.16
        col = blend_over(col, (0.05, 0.08, 0.14, sh_cov))

    # 2. Main porcelain document sheet
    d_doc = sd_document(x, y)
    doc_cov = 1.0 - smoothstep(-aa, aa, d_doc)
    if doc_cov > 0.0:
        t_y = clamp((y - 14.0) / 228.0)
        bg_r = mix(PAGE_TOP[0], PAGE_BOT[0], t_y)
        bg_g = mix(PAGE_TOP[1], PAGE_BOT[1], t_y)
        bg_b = mix(PAGE_TOP[2], PAGE_BOT[2], t_y)
        col = blend_over(col, (bg_r, bg_g, bg_b, doc_cov))

        # Subtle crisp 2px border
        d_rim = abs(d_doc + 1.2) - 1.2
        rim_cov = (1.0 - smoothstep(-aa, aa, d_rim)) * doc_cov
        if rim_cov > 0.0:
            col = blend_over(col, (CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], 0.13 * rim_cov))

        # Top-right folded corner flap (x >= 166, y <= 66)
        if x >= 158.0 and y <= 76.0:
            # Shadow cast by fold onto sheet
            d_flap_sh = max(
                sd_rounded_rect(x, y - 3.0, 166.0, 14.0, 52.0, 52.0, 10.0),
                -(((x - 166.0) + (y - 69.0)) * 0.70710678),
            )
            if d_flap_sh < 7.0:
                fsh = (1.0 - smoothstep(-1.0, 7.0, d_flap_sh)) * 0.12 * doc_cov
                col = blend_over(col, (CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], fsh))

            d_flap = max(
                sd_rounded_rect(x, y, 166.0, 14.0, 52.0, 52.0, 10.0),
                -(((x - 166.0) + (y - 66.0)) * 0.70710678),
            )
            flap_cov = (1.0 - smoothstep(-aa, aa, d_flap)) * doc_cov
            if flap_cov > 0.0:
                ft = clamp(((x - 166.0) + (66.0 - y)) / 52.0)
                fr = mix(FOLD_TOP[0], FOLD_BOT[0], ft)
                fg = mix(FOLD_TOP[1], FOLD_BOT[1], ft)
                fb = mix(FOLD_TOP[2], FOLD_BOT[2], ft)
                col = blend_over(col, (fr, fg, fb, flap_cov))

        # 3. Central zipper spine (y = 26..140, centered at x = 118 for balance with dog-ear)
        zx = 120.0
        if abs(x - zx) < 26.0 and 22.0 <= y <= 148.0:
            # Recessed vertical guide track
            d_track = sd_rounded_rect(x, y, zx - 3.5, 24.0, 7.0, 86.0, 3.5)
            tr_cov = (1.0 - smoothstep(-aa, aa, d_track)) * doc_cov
            if tr_cov > 0.0:
                col = blend_over(col, (ZIP_TRACK[0], ZIP_TRACK[1], ZIP_TRACK[2], 0.32 * tr_cov))

            # Alternating zipper teeth
            if 26.0 <= y <= 104.0:
                row = int((y - 26.0) // 13.0)
                if 0 <= row < 6:
                    ty = 26.0 + row * 13.0
                    tx = zx - 14.0 if (row % 2 == 0) else zx + 1.0
                    d_tooth = sd_rounded_rect(x, y, tx, ty, 13.0, 7.5, 3.5)
                    t_cov = (1.0 - smoothstep(-aa, aa, d_tooth)) * doc_cov
                    if t_cov > 0.0:
                        col = blend_over(
                            col, (ZIP_TOOTH[0], ZIP_TOOTH[1], ZIP_TOOTH[2], 0.85 * t_cov)
                        )

            # Metallic zipper slider pull tab at y = 106..142
            d_pull_outer = sd_rounded_rect(x, y, zx - 13.5, 106.0, 27.0, 34.0, 9.0)
            d_pull_hole = sd_rounded_rect(x, y, zx - 5.5, 123.0, 11.0, 10.0, 4.5)
            d_pull = max(d_pull_outer, -d_pull_hole)
            p_cov = (1.0 - smoothstep(-aa, aa, d_pull)) * doc_cov
            if p_cov > 0.0:
                pt = clamp((y - 106.0) / 34.0)
                pr = mix(pill_top[0], pill_bot[0], pt)
                pg = mix(pill_top[1], pill_bot[1], pt)
                pb = mix(pill_top[2], pill_bot[2], pt)
                col = blend_over(col, (pr, pg, pb, p_cov))

    # 4. Color-coded format pill badge (x=22..234, y=154..220, rx=22)
    if 16.0 <= x <= 240.0 and 148.0 <= y <= 232.0:
        d_pill_sh = sd_rounded_rect(x, y - 4.0, 22.0, 154.0, 212.0, 66.0, 22.0)
        if d_pill_sh < 10.0:
            psh = (1.0 - smoothstep(-2.0, 10.0, d_pill_sh)) * 0.22
            col = blend_over(col, (0.04, 0.06, 0.12, psh))

        d_pill = sd_rounded_rect(x, y, 22.0, 154.0, 212.0, 66.0, 22.0)
        pill_cov = 1.0 - smoothstep(-aa, aa, d_pill)
        if pill_cov > 0.0:
            pt = clamp((y - 154.0) / 66.0)
            pr = mix(pill_top[0], pill_bot[0], pt)
            pg = mix(pill_top[1], pill_bot[1], pt)
            pb = mix(pill_top[2], pill_bot[2], pt)
            col = blend_over(col, (pr, pg, pb, pill_cov))

            # Subtle specular highlight band along top of pill
            if y < 164.0:
                hi_cov = (1.0 - smoothstep(154.0, 163.0, y)) * 0.16 * pill_cov
                col = blend_over(col, (1.0, 1.0, 1.0, hi_cov))

            # Crisp white geometric format label
            d_txt = sd_label(label, x, y)
            txt_cov = (1.0 - smoothstep(-aa, aa, d_txt)) * pill_cov
            if txt_cov > 0.0:
                col = blend_over(col, (WHITE[0], WHITE[1], WHITE[2], txt_cov))

    return col


def render_rgba(
    size: int,
    label: str,
    pill_top: tuple[float, float, float],
    pill_bot: tuple[float, float, float],
) -> bytes:
    """Render RGBA8888 icon at `size x size` with analytical AA + supersampling."""
    scale = 256.0 / size
    aa = 0.65 * scale
    offsets = (-0.25, 0.25) if size >= 128 else (-0.375, -0.125, 0.125, 0.375)
    inv_samples = 1.0 / (len(offsets) * len(offsets))
    out = bytearray(size * size * 4)
    idx = 0
    for py in range(size):
        for px in range(size):
            ar = ag = ab = aa_sum = 0.0
            for oy in offsets:
                y = (py + 0.5 + oy) * scale
                for ox in offsets:
                    x = (px + 0.5 + ox) * scale
                    r, g, b, a = sample_pixel(x, y, aa, label, pill_top, pill_bot)
                    ar += r * a
                    ag += g * a
                    ab += b * a
                    aa_sum += a
            a_avg = aa_sum * inv_samples
            if a_avg > 1e-6:
                r_avg = clamp(ar / aa_sum)
                g_avg = clamp(ag / aa_sum)
                b_avg = clamp(ab / aa_sum)
            else:
                r_avg = g_avg = b_avg = 0.0
            out[idx] = int(round(r_avg * 255.0))
            out[idx + 1] = int(round(g_avg * 255.0))
            out[idx + 2] = int(round(b_avg * 255.0))
            out[idx + 3] = int(round(clamp(a_avg) * 255.0))
            idx += 4
    return bytes(out)


def encode_png(width: int, height: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    raw = bytearray()
    stride = width * 4
    for y in range(height):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(raw), level=9)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", idat)
        + chunk(b"IEND", b"")
    )


def encode_ico(images: list[tuple[int, bytes]]) -> bytes:
    count = len(images)
    header = struct.pack("<HHH", 0, 1, count)
    offset = 6 + 16 * count
    entries = bytearray()
    payloads = bytearray()
    for size, png_data in images:
        dim = 0 if size >= 256 else size
        entries.extend(
            struct.pack(
                "<BBBBHHII",
                dim,
                dim,
                0,
                0,
                1,
                32,
                len(png_data),
                offset,
            )
        )
        payloads.extend(png_data)
        offset += len(png_data)
    return header + bytes(entries) + bytes(payloads)


def main() -> None:
    assets_dir = Path(__file__).resolve().parent
    for filename, label, top_hex, bot_hex in VARIANTS:
        pill_top = hex_rgb(top_hex)
        pill_bot = hex_rgb(bot_hex)
        ico_entries: list[tuple[int, bytes]] = []
        for size in SIZES:
            rgba = render_rgba(size, label, pill_top, pill_bot)
            png = encode_png(size, size, rgba)
            ico_entries.append((size, png))
        ico_path = assets_dir / filename
        ico_path.write_bytes(encode_ico(ico_entries))
        print(f"Generated {ico_path} ({ico_path.stat().st_size} bytes, sizes={SIZES})")


if __name__ == "__main__":
    main()
