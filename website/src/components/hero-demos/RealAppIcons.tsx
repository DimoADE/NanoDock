import { useId } from "react";
import { BrandMark } from "@/components/BrandMark";

export type RealIconId =
  | "launchpad"
  | "nanofiles"
  | "nanodock"
  | "edge"
  | "vscode"
  | "terminal"
  | "nanosearch"
  | "nanomonitor"
  | "nanoshot"
  | "nanoarchive"
  | "nanoappmgr"
  | "widgets"
  | "settings"
  | "wechat"
  | "downloads"
  | "trash";

const LAUNCHPAD_GRID = [
  "#FF453A",
  "#FF9F0A",
  "#FFD60A",
  "#30D158",
  "#40C8E0",
  "#0A84FF",
  "#5E5CE6",
  "#BF5AF2",
  "#FF375F",
] as const;

export function RealAppIcon({
  id,
  size = 44,
}: {
  id: RealIconId;
  size?: number;
}) {
  const uid = useId().replace(/:/g, "");

  if (id === "nanodock") {
    return <BrandMark size={size} />;
  }

  switch (id) {
    /* 1:1 recreation of procedural_icons.rs build_apps_launcher_icon */
    case "launchpad":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`lp-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#FDFEFF" />
              <stop offset="100%" stopColor="#B8C8DF" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#lp-${uid})`} stroke="rgba(255,255,255,0.9)" strokeWidth="1.5" />
          {LAUNCHPAD_GRID.map((c, i) => {
            const gx = i % 3;
            const gy = Math.floor(i / 3);
            return (
              <rect
                key={c}
                x={12 + gx * 14}
                y={12 + gy * 14}
                width="11"
                height="11"
                rx="3"
                fill={c}
              />
            );
          })}
        </svg>
      );

    /* Classic Finder / NanoFiles dual-tone blue-white smiling squircle */
    case "nanofiles":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`nf-l-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#38BDF8" />
              <stop offset="100%" stopColor="#0066E8" />
            </linearGradient>
            <linearGradient id={`nf-r-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#F8FBFF" />
              <stop offset="100%" stopColor="#CFE4FA" />
            </linearGradient>
            <clipPath id={`nf-c-${uid}`}>
              <rect x="3" y="3" width="58" height="58" rx="14" />
            </clipPath>
          </defs>
          <g clipPath={`url(#nf-c-${uid})`}>
            <rect x="3" y="3" width="58" height="58" fill={`url(#nf-r-${uid})`} />
            <path d="M3 3 H35 C30 18 28 28 33 36 H27 L31 61 H3 Z" fill={`url(#nf-l-${uid})`} />
            <path d="M35 3 C30 18 28 28 33 36 H27 L31 61" fill="none" stroke="rgba(0,40,110,0.16)" strokeWidth="1.4" />
          </g>
          <rect x="19" y="19" width="3.5" height="9" rx="1.75" fill="#0B2240" />
          <rect x="41.5" y="19" width="3.5" height="9" rx="1.75" fill="#0B2240" />
          <path d="M18 41 C24 48 40 48 46 41" fill="none" stroke="#0B2240" strokeWidth="3" strokeLinecap="round" />
          <rect x="3.5" y="3.5" width="57" height="57" rx="13.5" fill="none" stroke="rgba(255,255,255,0.65)" strokeWidth="1.2" />
        </svg>
      );

    /* Authentic Microsoft Edge ocean swirl */
    case "edge":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`ed-a-${uid}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#38F2B0" />
              <stop offset="55%" stopColor="#0EA5E9" />
              <stop offset="100%" stopColor="#1D4ED8" />
            </linearGradient>
            <linearGradient id={`ed-b-${uid}`} x1="0" y1="1" x2="1" y2="0">
              <stop offset="0%" stopColor="#0A3B8E" />
              <stop offset="100%" stopColor="#0284C7" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill="#FFFFFF" stroke="rgba(0,0,0,0.08)" strokeWidth="1" />
          <circle cx="32" cy="32" r="21" fill={`url(#ed-b-${uid})`} />
          <path d="M13 31 C13 18 24 11 35 11 C47 11 53 19 53 27 C53 33 48 36 41 36 C33 36 29 31 32 25 C27 25 22 30 22 36 C22 44 30 49 41 47 C36 52 27 53 20 49 C15 45 13 39 13 31 Z" fill={`url(#ed-a-${uid})`} />
          <circle cx="33" cy="32" r="6.5" fill="#FFFFFF" />
        </svg>
      );

    /* Authentic VS Code ribbon */
    case "vscode":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`vs-bg-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#1E293B" />
              <stop offset="100%" stopColor="#0F172A" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#vs-bg-${uid})`} stroke="rgba(255,255,255,0.22)" strokeWidth="1.2" />
          <path d="M44 13 L51 16.5 V47.5 L44 51 L24 32 Z" fill="#007ACC" />
          <path d="M44 13 L18 37 L13 33.5 L44 13 Z" fill="#1F9CF0" />
          <path d="M44 51 L18 27 L13 30.5 L44 51 Z" fill="#0065A9" />
          <path d="M44 13 L44 51 L51 47.5 V16.5 Z" fill="#38BDF8" />
        </svg>
      );

    /* Authentic Windows Terminal */
    case "terminal":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`tm-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#3F3F46" />
              <stop offset="100%" stopColor="#18181B" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#tm-${uid})`} stroke="rgba(255,255,255,0.25)" strokeWidth="1.2" />
          <rect x="9" y="10" width="46" height="9" rx="4" fill="rgba(255,255,255,0.08)" />
          <circle cx="15" cy="14.5" r="1.8" fill="#FF5F57" />
          <circle cx="21" cy="14.5" r="1.8" fill="#FEBC2E" />
          <circle cx="27" cy="14.5" r="1.8" fill="#28C840" />
          <path d="M16 29 L26 36 L16 43" fill="none" stroke="#FAFAFA" strokeWidth="3.4" strokeLinecap="round" strokeLinejoin="round" />
          <line x1="30" y1="43" x2="45" y2="43" stroke="#38BDF8" strokeWidth="3.4" strokeLinecap="round" />
        </svg>
      );

    /* NanoSearch Sapphire Spotlight Lens */
    case "nanosearch":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`ns-${uid}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#60A5FA" />
              <stop offset="50%" stopColor="#3B82F6" />
              <stop offset="100%" stopColor="#1D4ED8" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#ns-${uid})`} stroke="rgba(255,255,255,0.55)" strokeWidth="1.3" />
          <circle cx="29" cy="29" r="12" fill="rgba(255,255,255,0.2)" stroke="#FFFFFF" strokeWidth="3.8" />
          <line x1="38" y1="38" x2="49" y2="49" stroke="#FFFFFF" strokeWidth="4.4" strokeLinecap="round" />
        </svg>
      );

    /* NanoMonitor Emerald Activity Gauge */
    case "nanomonitor":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`nm-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#1E293B" />
              <stop offset="100%" stopColor="#090D16" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#nm-${uid})`} stroke="rgba(52,211,153,0.45)" strokeWidth="1.3" />
          <path d="M10 36 H20 L26 20 L34 45 L41 28 L46 36 H54" fill="none" stroke="#34D399" strokeWidth="3.5" strokeLinecap="round" strokeLinejoin="round" />
          <circle cx="46" cy="36" r="3" fill="#6EE7B7" />
        </svg>
      );

    /* NanoShot Rainbow Aperture Camera */
    case "nanoshot":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`nsh-${uid}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#FBBF24" />
              <stop offset="50%" stopColor="#F97316" />
              <stop offset="100%" stopColor="#E11D48" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#nsh-${uid})`} stroke="rgba(255,255,255,0.55)" strokeWidth="1.3" />
          <path d="M16 24 V18 C16 16.9 16.9 16 18 16 H24 M40 16 H46 C47.1 16 48 16.9 48 18 V24 M48 40 V46 C48 47.1 47.1 48 46 48 H40 M24 48 H18 C16.9 48 16 47.1 16 46 V40" fill="none" stroke="#FFFFFF" strokeWidth="3.2" strokeLinecap="round" />
          <circle cx="32" cy="32" r="9" fill="rgba(255,255,255,0.22)" stroke="#FFFFFF" strokeWidth="3" />
          <circle cx="32" cy="32" r="3" fill="#FFFFFF" />
        </svg>
      );

    /* NanoArchive Zipper Box */
    case "nanoarchive":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`na-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#38BDF8" />
              <stop offset="100%" stopColor="#0369A1" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#na-${uid})`} stroke="rgba(255,255,255,0.55)" strokeWidth="1.3" />
          <rect x="27" y="9" width="10" height="46" rx="3" fill="rgba(255,255,255,0.2)" />
          {[14, 21, 28, 35].map((y, idx) => (
            <rect key={y} x={idx % 2 === 0 ? 28 : 32} y={y} width="4" height="3.5" rx="1" fill="#FFFFFF" />
          ))}
          <rect x="26" y="42" width="12" height="10" rx="3" fill="#FFFFFF" />
          <circle cx="32" cy="47" r="2" fill="#0369A1" />
        </svg>
      );

    /* NanoAppManager Cube */
    case "nanoappmgr":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`nam-${uid}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#EC4899" />
              <stop offset="100%" stopColor="#7C3AED" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#nam-${uid})`} stroke="rgba(255,255,255,0.5)" strokeWidth="1.3" />
          <rect x="14" y="14" width="15" height="15" rx="4" fill="#FFFFFF" fillOpacity="0.95" />
          <rect x="35" y="14" width="15" height="15" rx="4" fill="#FFFFFF" fillOpacity="0.6" />
          <rect x="14" y="35" width="15" height="15" rx="4" fill="#FFFFFF" fillOpacity="0.6" />
          <rect x="35" y="35" width="15" height="15" rx="4" fill="#FFFFFF" fillOpacity="0.95" />
        </svg>
      );

    /* WeChat authentic green bubbles */
    case "wechat":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`wc-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#2EE66B" />
              <stop offset="100%" stopColor="#07C160" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#wc-${uid})`} stroke="rgba(255,255,255,0.45)" strokeWidth="1.2" />
          <ellipse cx="26" cy="28" rx="13" ry="10.5" fill="#FFFFFF" />
          <circle cx="22" cy="26.5" r="1.8" fill="#07C160" />
          <circle cx="30" cy="26.5" r="1.8" fill="#07C160" />
          <ellipse cx="39" cy="38" rx="11" ry="9" fill="#DCFCE7" stroke="#07C160" strokeWidth="1.2" />
          <circle cx="35.5" cy="37" r="1.5" fill="#07C160" />
          <circle cx="42.5" cy="37" r="1.5" fill="#07C160" />
        </svg>
      );

    /* Settings macOS precision gear */
    case "settings":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`st-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#E4E4E7" />
              <stop offset="100%" stopColor="#94A3B8" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#st-${uid})`} stroke="rgba(255,255,255,0.75)" strokeWidth="1.3" />
          <circle cx="32" cy="32" r="17" fill="#334155" stroke="#F8FAFC" strokeWidth="3.5" strokeDasharray="6 4" />
          <circle cx="32" cy="32" r="9.5" fill="#E2E8F0" stroke="#475569" strokeWidth="2.5" />
          <circle cx="32" cy="32" r="4" fill="#334155" />
        </svg>
      );

    /* Widgets Violet Glass */
    case "widgets":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`wg-${uid}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#818CF8" />
              <stop offset="100%" stopColor="#4F46E5" />
            </linearGradient>
          </defs>
          <rect x="3" y="3" width="58" height="58" rx="14" fill={`url(#wg-${uid})`} stroke="rgba(255,255,255,0.5)" strokeWidth="1.3" />
          <rect x="13" y="14" width="17" height="17" rx="5" fill="#FFFFFF" fillOpacity="0.92" />
          <rect x="34" y="14" width="17" height="17" rx="5" fill="#38BDF8" />
          <rect x="13" y="35" width="38" height="15" rx="5" fill="#FFFFFF" fillOpacity="0.72" />
        </svg>
      );

    /* Sky-blue macOS Downloads folder */
    case "downloads":
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`dl-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#7DD3FC" />
              <stop offset="100%" stopColor="#0284C7" />
            </linearGradient>
          </defs>
          <path d="M6 16 C6 12 9 9 13 9 H25 L30 14 H51 C55 14 58 17 58 21 V49 C58 53 55 56 51 56 H13 C9 56 6 53 6 49 Z" fill={`url(#dl-${uid})`} stroke="rgba(255,255,255,0.65)" strokeWidth="1.3" />
          <path d="M32 25 V43 M24 36 L32 44 L40 36" fill="none" stroke="#FFFFFF" strokeWidth="3.5" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      );

    /* Frosted Glass Trash Bin */
    default:
      return (
        <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
          <defs>
            <linearGradient id={`tr-${uid}`} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stopColor="#F8FAFC" />
              <stop offset="100%" stopColor="#CBD5E1" />
            </linearGradient>
          </defs>
          <path d="M16 17 H48 L44 53 C43.6 56 41 58 38 58 H26 C23 58 20.4 56 20 53 Z" fill={`url(#tr-${uid})`} stroke="rgba(15,23,42,0.22)" strokeWidth="1.5" />
          <ellipse cx="32" cy="17" rx="16" ry="4" fill="#E2E8F0" stroke="rgba(15,23,42,0.22)" strokeWidth="1.5" />
          <line x1="25" y1="25" x2="26.5" y2="50" stroke="#94A3B8" strokeWidth="2.2" strokeLinecap="round" />
          <line x1="32" y1="25" x2="32" y2="50" stroke="#94A3B8" strokeWidth="2.2" strokeLinecap="round" />
          <line x1="39" y1="25" x2="37.5" y2="50" stroke="#94A3B8" strokeWidth="2.2" strokeLinecap="round" />
        </svg>
      );
  }
}
