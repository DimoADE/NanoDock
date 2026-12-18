//! Semantic color palette for NanoMonitor and shared GPU vector telemetry charts.
//!
//! All `srgb_rgba(...)` literals live inside `colors/` (Gate 20) and adapt cleanly across
//! Light mode, Dark mode, and `Reduce Transparency` accessibility mode.

use rune::Color;

use super::core::srgb_rgba;

/// Complete semantic color palette for NanoMonitor views and shared telemetry charts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorPalette {
    /// Primary CPU total utilization curve & fill tint (Apple System Blue).
    pub cpu_total: Color,
    /// CPU kernel / privileged time secondary curve (Apple System Purple/Pink-Red).
    pub cpu_kernel: Color,
    /// Single-core saturation / bottleneck highlight (Apple System Amber/Orange).
    pub cpu_bottleneck_amber: Color,
    /// Performance core (P-Core) bar fill.
    pub cpu_p_core: Color,
    /// Efficiency core (E-Core) bar fill.
    pub cpu_e_core: Color,

    /// Nominal memory pressure green (Activity Monitor nominal state).
    pub mem_pressure_green: Color,
    /// Warning memory pressure amber (Activity Monitor warning state).
    pub mem_pressure_amber: Color,
    /// Critical memory pressure red (Activity Monitor critical state).
    pub mem_pressure_red: Color,
    /// Active/working-set memory segment fill.
    pub mem_used: Color,
    /// Cached / standby file memory segment fill.
    pub mem_cached: Color,
    /// Compressed / commit memory segment fill.
    pub mem_compressed: Color,

    /// Primary GPU 3D/compute utilization curve (emerald / teal-green).
    pub gpu_primary: Color,
    /// Secondary GPU video/copy engine curve (cyan).
    pub gpu_secondary: Color,
    /// GPU dedicated VRAM utilization bar fill.
    pub gpu_vram: Color,

    /// Disk read throughput curve color (blue-cyan).
    pub disk_read: Color,
    /// Disk write throughput curve color (warm coral/orange).
    pub disk_write: Color,

    /// Network download / receive throughput curve color (vivid green).
    pub net_download: Color,
    /// Network upload / transmit throughput curve color (violet-blue).
    pub net_upload: Color,

    /// EcoQoS efficiency mode leaf-green foreground.
    pub eco_qos_green: Color,
    /// EcoQoS efficiency mode subtle badge fill.
    pub eco_qos_bg: Color,
    /// Restricted / PPL / SYSTEM process lock foreground.
    pub restricted_lock_fg: Color,
    /// Restricted / PPL / SYSTEM process badge fill.
    pub restricted_lock_bg: Color,
    /// High CPU/memory alert red foreground.
    pub high_load_red: Color,
    /// High CPU/memory alert subtle badge fill.
    pub high_load_bg: Color,
    /// Suspended process amber foreground.
    pub suspended_amber: Color,
    /// Suspended process subtle badge fill.
    pub suspended_bg: Color,

    /// Telemetry card glass / matte surface fill.
    pub card_fill: Color,
    /// Telemetry card delicate 1px rim border.
    pub card_border: Color,
    /// Elevated inner platter / inspector well fill.
    pub card_elevated_fill: Color,
    /// Subtle horizontal reference gridlines inside sparklines.
    pub chart_grid: Color,
    /// Neutral unfilled track behind progress rings, linear gauges, and core bars.
    pub chart_track: Color,
    /// Primary label foreground.
    pub text_primary: Color,
    /// Secondary label / metric subtitle foreground.
    pub text_secondary: Color,
    /// Tertiary caption / axis tick label foreground.
    pub text_tertiary: Color,

    /// Heat-shaded table cell medium-load background (soft amber).
    pub heat_mid_bg: Color,
    /// Heat-shaded table cell medium-load emphasis foreground (amber).
    pub heat_mid_fg: Color,
    /// Heat-shaded table cell high-load background (soft red).
    pub heat_high_bg: Color,
    /// Heat-shaded table cell high-load emphasis foreground (red).
    pub heat_high_fg: Color,
    /// Right collapsible telemetry drawer glass / matte surface fill.
    pub drawer_fill: Color,
    /// Active filter chip / pill soft accent fill.
    pub chip_active_bg: Color,
    /// Active filter chip / pill accent foreground.
    pub chip_active_fg: Color,
    /// Active filter chip / pill accent rim border.
    pub chip_active_border: Color,
    /// Performance core (P-Core) micro-tag pill background.
    pub p_core_bg: Color,
    /// Efficiency core (E-Core) micro-tag pill background.
    pub e_core_bg: Color,
    /// Single-core spike cell amber border highlight.
    pub spike_border: Color,
    /// Modal dialog backdrop dim scrim.
    pub modal_backdrop: Color,
    /// Elevated modal sheet surface fill.
    pub modal_surface: Color,
    /// Elevated modal sheet outer border.
    pub modal_border: Color,
    /// Subtle neutral hover fill for interactive cards and pills.
    pub neutral_hover: Color,
    /// Green takeover badge subtle rim border.
    pub takeover_on_border: Color,
    /// Amber hotkey-only takeover badge subtle rim border.
    pub takeover_warn_border: Color,
}

impl MonitorPalette {
    /// Resolves the semantic NanoMonitor palette for the given polarity and accessibility mode.
    pub fn for_theme(dark: bool, reduce_transparency: bool) -> Self {
        if dark {
            Self::dark_palette(reduce_transparency)
        } else {
            Self::light_palette(reduce_transparency)
        }
    }

    fn dark_palette(reduce_transparency: bool) -> Self {
        let (card_fill, card_border, card_elevated_fill, drawer_fill, modal_surface, modal_border) =
            if reduce_transparency {
                (
                    srgb_rgba(32, 34, 42, 0.98),
                    srgb_rgba(255, 255, 255, 0.16),
                    srgb_rgba(40, 43, 52, 0.98),
                    srgb_rgba(28, 30, 37, 0.99),
                    srgb_rgba(42, 45, 54, 0.99),
                    srgb_rgba(255, 255, 255, 0.22),
                )
            } else {
                (
                    srgb_rgba(34, 37, 46, 0.64),
                    srgb_rgba(255, 255, 255, 0.11),
                    srgb_rgba(255, 255, 255, 0.06),
                    srgb_rgba(29, 31, 38, 0.84),
                    srgb_rgba(44, 47, 57, 0.95),
                    srgb_rgba(255, 255, 255, 0.16),
                )
            };
        Self {
            cpu_total: srgb_rgba(64, 168, 255, 1.0),
            cpu_kernel: srgb_rgba(255, 92, 128, 1.0),
            cpu_bottleneck_amber: srgb_rgba(255, 179, 64, 1.0),
            cpu_p_core: srgb_rgba(64, 168, 255, 1.0),
            cpu_e_core: srgb_rgba(94, 212, 240, 1.0),
            mem_pressure_green: srgb_rgba(52, 215, 96, 1.0),
            mem_pressure_amber: srgb_rgba(255, 180, 48, 1.0),
            mem_pressure_red: srgb_rgba(255, 86, 82, 1.0),
            mem_used: srgb_rgba(64, 168, 255, 1.0),
            mem_cached: srgb_rgba(94, 212, 198, 0.90),
            mem_compressed: srgb_rgba(191, 122, 245, 0.92),
            gpu_primary: srgb_rgba(48, 213, 152, 1.0),
            gpu_secondary: srgb_rgba(100, 210, 255, 1.0),
            gpu_vram: srgb_rgba(124, 196, 255, 1.0),
            disk_read: srgb_rgba(64, 184, 255, 1.0),
            disk_write: srgb_rgba(255, 148, 72, 1.0),
            net_download: srgb_rgba(52, 215, 120, 1.0),
            net_upload: srgb_rgba(164, 128, 255, 1.0),
            eco_qos_green: srgb_rgba(68, 222, 118, 1.0),
            eco_qos_bg: srgb_rgba(48, 209, 88, 0.16),
            restricted_lock_fg: srgb_rgba(194, 198, 210, 0.92),
            restricted_lock_bg: srgb_rgba(255, 255, 255, 0.09),
            high_load_red: srgb_rgba(255, 92, 88, 1.0),
            high_load_bg: srgb_rgba(255, 69, 58, 0.18),
            suspended_amber: srgb_rgba(255, 188, 66, 1.0),
            suspended_bg: srgb_rgba(255, 159, 10, 0.18),
            card_fill,
            card_border,
            card_elevated_fill,
            chart_grid: srgb_rgba(255, 255, 255, 0.10),
            chart_track: srgb_rgba(255, 255, 255, 0.11),
            text_primary: srgb_rgba(246, 248, 252, 0.98),
            text_secondary: srgb_rgba(196, 204, 218, 0.88),
            text_tertiary: srgb_rgba(148, 156, 172, 0.78),
            heat_mid_bg: srgb_rgba(255, 159, 10, 0.16),
            heat_mid_fg: srgb_rgba(255, 188, 66, 1.0),
            heat_high_bg: srgb_rgba(255, 69, 58, 0.22),
            heat_high_fg: srgb_rgba(255, 105, 97, 1.0),
            drawer_fill,
            chip_active_bg: srgb_rgba(10, 132, 255, 0.22),
            chip_active_fg: srgb_rgba(88, 176, 255, 1.0),
            chip_active_border: srgb_rgba(10, 132, 255, 0.44),
            p_core_bg: srgb_rgba(64, 168, 255, 0.18),
            e_core_bg: srgb_rgba(94, 212, 240, 0.18),
            spike_border: srgb_rgba(255, 179, 64, 0.56),
            modal_backdrop: srgb_rgba(0, 0, 0, 0.44),
            modal_surface,
            modal_border,
            neutral_hover: srgb_rgba(255, 255, 255, 0.08),
            takeover_on_border: srgb_rgba(52, 215, 96, 0.38),
            takeover_warn_border: srgb_rgba(255, 180, 48, 0.42),
        }
    }

    fn light_palette(reduce_transparency: bool) -> Self {
        let (card_fill, card_border, card_elevated_fill, drawer_fill, modal_surface, modal_border) =
            if reduce_transparency {
                (
                    srgb_rgba(250, 251, 254, 0.99),
                    srgb_rgba(0, 0, 0, 0.12),
                    srgb_rgba(241, 244, 249, 0.99),
                    srgb_rgba(255, 255, 255, 1.0),
                    srgb_rgba(255, 255, 255, 0.99),
                    srgb_rgba(0, 0, 0, 0.16),
                )
            } else {
                (
                    srgb_rgba(255, 255, 255, 0.76),
                    srgb_rgba(0, 0, 0, 0.08),
                    srgb_rgba(0, 0, 0, 0.04),
                    srgb_rgba(255, 255, 255, 1.0),
                    srgb_rgba(255, 255, 255, 0.96),
                    srgb_rgba(0, 0, 0, 0.12),
                )
            };
        Self {
            cpu_total: srgb_rgba(0, 114, 235, 1.0),
            cpu_kernel: srgb_rgba(214, 46, 92, 1.0),
            cpu_bottleneck_amber: srgb_rgba(212, 112, 0, 1.0),
            cpu_p_core: srgb_rgba(0, 114, 235, 1.0),
            cpu_e_core: srgb_rgba(18, 148, 186, 1.0),
            mem_pressure_green: srgb_rgba(24, 152, 64, 1.0),
            mem_pressure_amber: srgb_rgba(202, 110, 0, 1.0),
            mem_pressure_red: srgb_rgba(210, 38, 38, 1.0),
            mem_used: srgb_rgba(0, 114, 235, 1.0),
            mem_cached: srgb_rgba(22, 158, 142, 0.92),
            mem_compressed: srgb_rgba(142, 68, 198, 0.92),
            gpu_primary: srgb_rgba(18, 156, 104, 1.0),
            gpu_secondary: srgb_rgba(14, 136, 192, 1.0),
            gpu_vram: srgb_rgba(32, 124, 224, 1.0),
            disk_read: srgb_rgba(0, 124, 218, 1.0),
            disk_write: srgb_rgba(218, 96, 22, 1.0),
            net_download: srgb_rgba(24, 154, 72, 1.0),
            net_upload: srgb_rgba(116, 72, 214, 1.0),
            eco_qos_green: srgb_rgba(20, 142, 58, 1.0),
            eco_qos_bg: srgb_rgba(40, 176, 78, 0.14),
            restricted_lock_fg: srgb_rgba(88, 96, 112, 0.94),
            restricted_lock_bg: srgb_rgba(0, 0, 0, 0.06),
            high_load_red: srgb_rgba(208, 36, 36, 1.0),
            high_load_bg: srgb_rgba(220, 44, 44, 0.12),
            suspended_amber: srgb_rgba(188, 98, 0, 1.0),
            suspended_bg: srgb_rgba(232, 134, 0, 0.14),
            card_fill,
            card_border,
            card_elevated_fill,
            chart_grid: srgb_rgba(0, 0, 0, 0.08),
            chart_track: srgb_rgba(0, 0, 0, 0.08),
            text_primary: srgb_rgba(20, 22, 28, 0.96),
            text_secondary: srgb_rgba(68, 76, 92, 0.90),
            text_tertiary: srgb_rgba(108, 116, 132, 0.84),
            heat_mid_bg: srgb_rgba(232, 134, 0, 0.14),
            heat_mid_fg: srgb_rgba(186, 94, 0, 1.0),
            heat_high_bg: srgb_rgba(220, 44, 44, 0.15),
            heat_high_fg: srgb_rgba(204, 32, 32, 1.0),
            drawer_fill,
            chip_active_bg: srgb_rgba(0, 122, 255, 0.13),
            chip_active_fg: srgb_rgba(0, 108, 226, 1.0),
            chip_active_border: srgb_rgba(0, 122, 255, 0.38),
            p_core_bg: srgb_rgba(0, 114, 235, 0.12),
            e_core_bg: srgb_rgba(18, 148, 186, 0.14),
            spike_border: srgb_rgba(212, 112, 0, 0.50),
            modal_backdrop: srgb_rgba(15, 23, 42, 0.30),
            modal_surface,
            modal_border,
            neutral_hover: srgb_rgba(15, 23, 42, 0.055),
            takeover_on_border: srgb_rgba(24, 152, 64, 0.34),
            takeover_warn_border: srgb_rgba(202, 110, 0, 0.36),
        }
    }
}

/// Convenience helper returning the semantic [`MonitorPalette`] for the active theme.
#[inline]
pub fn monitor_palette(dark: bool, reduce_transparency: bool) -> MonitorPalette {
    MonitorPalette::for_theme(dark, reduce_transparency)
}
