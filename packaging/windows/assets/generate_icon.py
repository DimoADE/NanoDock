#!/usr/bin/env python3
"""Generate multi-resolution NanoDock Windows application icon (.ico + 256px .png).

Matches packaging/windows/assets/nanodock.svg (Porcelain Minimal design):
  - Warm porcelain rounded-square base (#FFFFFF -> #E7E5E4) with subtle dark rim
  - Minimal charcoal Dock pill (#18181B) with crisp white active dot
  - Three floating geometric tiles (monochrome charcoal 22% sides + warm #EA580C center focal tile)

Pure Python standard library (zero third-party dependencies) so CI and local
builds reproduce the exact icon deterministically.
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

SIZES = [256, 128, 64, 48, 32, 24, 16]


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
    dr, dg, db, da = dst
    out_a = sa + da * (1.0 - sa)
    if out_a <= 1e-6:
        return (0.0, 0.0, 0.0, 0.0)
    out_r = (sr * sa + dr * da * (1.0 - sa)) / out_a
    out_g = (sg * sa + dg * da * (1.0 - sa)) / out_a
    out_b = (sb * sa + db * da * (1.0 - sa)) / out_a
    return (out_r, out_g, out_b, out_a)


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


def hex_rgb(hex_str: str) -> tuple[float, float, float]:
    h = hex_str.lstrip("#")
    return (
        int(h[0:2], 16) / 255.0,
        int(h[2:4], 16) / 255.0,
        int(h[4:6], 16) / 255.0,
    )


BG_TOP = hex_rgb("#FFFFFF")
BG_BOT = hex_rgb("#E7E5E4")
CHARCOAL = hex_rgb("#18181B")
ACCENT_ORANGE = hex_rgb("#EA580C")
WHITE = (1.0, 1.0, 1.0)


def sample_pixel(x: float, y: float, aa: float) -> tuple[float, float, float, float]:
    """Evaluate Porcelain Minimal NanoDock icon in canonical 256x256 SVG coordinates."""
    col = (0.0, 0.0, 0.0, 0.0)

    # Outer porcelain rounded square: x=16..240, y=16..240, rx=54.
    d_base = sd_rounded_rect(x, y, 16.0, 16.0, 224.0, 224.0, 54.0)
    base_cov = 1.0 - smoothstep(-aa, aa, d_base)
    if base_cov <= 0.0:
        return col

    t_y = clamp((y - 16.0) / 224.0)
    bg_r = mix(BG_TOP[0], BG_BOT[0], t_y)
    bg_g = mix(BG_TOP[1], BG_BOT[1], t_y)
    bg_b = mix(BG_TOP[2], BG_BOT[2], t_y)
    col = blend_over(col, (bg_r, bg_g, bg_b, base_cov))

    # Crisp subtle border: rect x=17.5, y=17.5, w=221, h=221, rx=52.5, stroke=3px @ 8% charcoal.
    d_rim_ring = abs(sd_rounded_rect(x, y, 17.5, 17.5, 221.0, 221.0, 52.5)) - 1.5
    rim_cov = (1.0 - smoothstep(-aa, aa, d_rim_ring)) * base_cov
    if rim_cov > 0.0:
        col = blend_over(col, (CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], 0.09 * rim_cov))

    # Minimalist dark Dock pill: x=48..208, y=146..190, rx=22.
    d_dock = sd_rounded_rect(x, y, 48.0, 146.0, 160.0, 44.0, 22.0)
    dock_cov = (1.0 - smoothstep(-aa, aa, d_dock)) * base_cov
    if dock_cov > 0.0:
        col = blend_over(col, (CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], dock_cov))

    # Left monochrome tile: x=66, y=102, w=30, h=30, rx=9, #18181B @ 22%.
    d_left = sd_rounded_rect(x, y, 66.0, 102.0, 30.0, 30.0, 9.0)
    left_cov = (1.0 - smoothstep(-aa, aa, d_left)) * base_cov
    if left_cov > 0.0:
        col = blend_over(col, (CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], 0.22 * left_cov))

    # Right monochrome tile: x=160, y=102, w=30, h=30, rx=9, #18181B @ 22%.
    d_right = sd_rounded_rect(x, y, 160.0, 102.0, 30.0, 30.0, 9.0)
    right_cov = (1.0 - smoothstep(-aa, aa, d_right)) * base_cov
    if right_cov > 0.0:
        col = blend_over(col, (CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], 0.22 * right_cov))

    # Center focal warm orange tile: x=108, y=88, w=40, h=40, rx=12, #EA580C.
    d_mid = sd_rounded_rect(x, y, 108.0, 88.0, 40.0, 40.0, 12.0)
    mid_cov = (1.0 - smoothstep(-aa, aa, d_mid)) * base_cov
    if mid_cov > 0.0:
        col = blend_over(col, (ACCENT_ORANGE[0], ACCENT_ORANGE[1], ACCENT_ORANGE[2], mid_cov))

    # White active indicator dot inside dark dock: cx=128, cy=168, r=6.
    d_dot = math.hypot(x - 128.0, y - 168.0) - 6.0
    dot_cov = (1.0 - smoothstep(-aa, aa, d_dot)) * base_cov
    if dot_cov > 0.0:
        col = blend_over(col, (WHITE[0], WHITE[1], WHITE[2], dot_cov))

    return col


def render_rgba(size: int) -> bytes:
    """Render RGBA8888 image at `size x size` with 4x4 supersampling for crisp edges."""
    scale = 256.0 / size
    aa = 0.65 * scale
    offsets = (-0.375, -0.125, 0.125, 0.375)
    inv_samples = 1.0 / 16.0
    out = bytearray(size * size * 4)
    idx = 0
    for py in range(size):
        for px in range(size):
            ar = ag = ab = aa_sum = 0.0
            for oy in offsets:
                y = (py + 0.5 + oy) * scale
                for ox in offsets:
                    x = (px + 0.5 + ox) * scale
                    r, g, b, a = sample_pixel(x, y, aa)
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
    ico_entries: list[tuple[int, bytes]] = []
    png_256: bytes | None = None
    for size in SIZES:
        rgba = render_rgba(size)
        png = encode_png(size, size, rgba)
        ico_entries.append((size, png))
        if size == 256:
            png_256 = png

    ico_path = assets_dir / "nanodock.ico"
    ico_path.write_bytes(encode_ico(ico_entries))
    if png_256 is not None:
        (assets_dir / "nanodock-256.png").write_bytes(png_256)
    print(f"Generated {ico_path} ({ico_path.stat().st_size} bytes, sizes={SIZES})")


if __name__ == "__main__":
    main()
