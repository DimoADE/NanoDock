import typography from "@tailwindcss/typography";
import type { Config } from "tailwindcss";

const config: Config = {
  darkMode: ["class"],
  content: ["./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        void: "var(--void)",
        ink: "var(--ink)",
        "ink-muted": "var(--ink-muted)",
        "ink-inverse": "var(--ink-inverse)",
        surface: "var(--surface)",
        raised: "var(--raised)",
        accent: "var(--accent)",
        danger: "var(--danger)",
      },
      fontFamily: {
        sans: [
          "var(--font-sans)",
          "-apple-system",
          "BlinkMacSystemFont",
          "PingFang SC",
          "Hiragino Sans GB",
          "Noto Sans SC",
          "Segoe UI",
          "sans-serif",
        ],
        micro: [
          "var(--font-micro)",
          "ui-monospace",
          "SFMono-Regular",
          "Menlo",
          "Monaco",
          "Consolas",
          "monospace",
        ],
        mono: [
          "var(--font-micro)",
          "ui-monospace",
          "SFMono-Regular",
          "Menlo",
          "Monaco",
          "Consolas",
          "monospace",
        ],
      },
      maxWidth: {
        measure: "840px",
      },
      boxShadow: {
        btn: "0 1px 3px #0000001a, 0 1px 2px -1px #0000001a",
        shot: "var(--shot-shadow)",
      },
    },
  },
  plugins: [typography],
};

export default config;
