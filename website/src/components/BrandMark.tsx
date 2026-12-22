import { useId } from "react";

export function BrandMark({ size = 26 }: { size?: number }) {
  const gradId = useId();
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 256 256"
      xmlns="http://www.w3.org/2000/svg"
      className="shrink-0"
      aria-hidden
    >
      <defs>
        <linearGradient
          id={gradId}
          x1="128"
          y1="16"
          x2="128"
          y2="240"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#FFFFFF" />
          <stop offset="100%" stopColor="#E7E5E4" />
        </linearGradient>
      </defs>
      <rect x="16" y="16" width="224" height="224" rx="54" fill={`url(#${gradId})`} />
      <rect
        x="17.5"
        y="17.5"
        width="221"
        height="221"
        rx="52.5"
        fill="none"
        stroke="#18181B"
        strokeOpacity="0.12"
        strokeWidth="3"
      />
      <rect x="48" y="146" width="160" height="44" rx="22" fill="#18181B" />
      <rect
        x="66"
        y="102"
        width="30"
        height="30"
        rx="9"
        fill="#18181B"
        fillOpacity="0.22"
      />
      <rect x="108" y="88" width="40" height="40" rx="12" fill="#EA580C" />
      <rect
        x="160"
        y="102"
        width="30"
        height="30"
        rx="9"
        fill="#18181B"
        fillOpacity="0.22"
      />
      <circle cx="128" cy="168" r="6" fill="#FFFFFF" />
    </svg>
  );
}
