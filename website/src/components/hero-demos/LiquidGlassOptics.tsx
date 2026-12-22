"use client";

import { useEffect, useState } from "react";

/**
 * Computes a physically-motivated convex-bezel refraction displacement map
 * modeled after `macos-optical/shaders/liquid_glass.wgsl` (Snell refraction along
 * the rounded capsule bezel, clear flat optical core in the interior).
 *
 * Encodes dX in R (128 = 0) and dY in G (128 = 0) for SVG `<feDisplacementMap>`.
 */
function buildConvexBezelMap(
  width: number,
  height: number,
  radius: number,
  bezelPx: number,
): string {
  if (typeof document === "undefined") return "";
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return "";

  const img = ctx.createImageData(width, height);
  const data = img.data;
  const hx = width * 0.5;
  const hy = height * 0.5;
  const rx = Math.max(1, hx - radius);
  const ry = Math.max(1, hy - radius);

  for (let y = 0; y < height; y += 1) {
    const py = y + 0.5 - hy;
    const ay = Math.abs(py);
    const sy = py >= 0 ? 1 : -1;

    for (let x = 0; x < width; x += 1) {
      const px = x + 0.5 - hx;
      const ax = Math.abs(px);
      const sx = px >= 0 ? 1 : -1;

      const qx = ax - rx;
      const qy = ay - ry;
      const mx = Math.max(qx, 0);
      const my = Math.max(qy, 0);
      const outLen = Math.hypot(mx, my);
      const inDist = Math.min(Math.max(qx, qy), 0);
      const sd = outLen + inDist - radius; // negative inside shape

      let dx = 0;
      let dy = 0;

      if (sd < 0 && sd > -bezelPx) {
        // Normalized bezel depth t in [0 (outer edge) .. 1 (inner flat core)]
        const t = -sd / bezelPx;
        // Convex lens surface slope: steep near outer rim, zero at flat interior
        const slope = Math.pow(1 - t, 1.85) * Math.sin(t * Math.PI * 0.5 + 0.35);

        let nx = 0;
        let ny = 0;
        if (outLen > 1e-4) {
          nx = (mx / outLen) * sx;
          ny = (my / outLen) * sy;
        } else if (qx > qy) {
          nx = sx;
        } else {
          ny = sy;
        }

        // Snell inward refraction bends background samples toward the center
        dx = -nx * slope;
        dy = -ny * slope;
      }

      const idx = (y * width + x) * 4;
      data[idx] = Math.max(0, Math.min(255, Math.round(128 + dx * 127)));
      data[idx + 1] = Math.max(0, Math.min(255, Math.round(128 + dy * 127)));
      data[idx + 2] = 128;
      data[idx + 3] = 255;
    }
  }

  ctx.putImageData(img, 0, 0);
  return canvas.toDataURL("image/png");
}

export function LiquidGlassOptics() {
  const [maps, setMaps] = useState<{ dock: string; panel: string } | null>(null);

  useEffect(() => {
    const dock = buildConvexBezelMap(512, 84, 34, 22);
    const panel = buildConvexBezelMap(320, 220, 28, 22);
    setMaps({ dock, panel });
  }, []);

  if (!maps) return null;

  return (
    <svg
      aria-hidden
      width="0"
      height="0"
      className="pointer-events-none fixed left-0 top-0 h-0 w-0 overflow-hidden"
    >
      <defs>
        {/* Convex Bezel Physical Refraction Filter for Floating Liquid Glass Dock */}
        <filter
          id="nano-refract-dock"
          x="0%"
          y="0%"
          width="100%"
          height="100%"
          colorInterpolationFilters="sRGB"
        >
          <feImage
            href={maps.dock}
            preserveAspectRatio="none"
            result="bezelMap"
          />
          <feDisplacementMap
            in="SourceGraphic"
            in2="bezelMap"
            scale="24"
            xChannelSelector="R"
            yChannelSelector="G"
            result="refracted"
          />
          <feColorMatrix
            in="refracted"
            type="saturate"
            values="1.35"
          />
        </filter>

        {/* Convex Bezel Refraction Filter for Liquid Glass Widgets & Popovers */}
        <filter
          id="nano-refract-panel"
          x="0%"
          y="0%"
          width="100%"
          height="100%"
          colorInterpolationFilters="sRGB"
        >
          <feImage
            href={maps.panel}
            preserveAspectRatio="none"
            result="panelMap"
          />
          <feDisplacementMap
            in="SourceGraphic"
            in2="panelMap"
            scale="18"
            xChannelSelector="R"
            yChannelSelector="G"
            result="refracted"
          />
          <feColorMatrix
            in="refracted"
            type="saturate"
            values="1.25"
          />
        </filter>
      </defs>
    </svg>
  );
}
