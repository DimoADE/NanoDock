use rune::{Color, El, Shadow};

use crate::AppsLauncherState;
use crate::colors::{
    GlassMaterialVariant, apply_glass_surface,
    apply_popover_dual_hairline_bezel_with_accessibility, host_backdrop_unavailable_surface_fill,
};
use crate::surface_material::{SurfaceMaterial, SurfaceShadow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchpadGlassRole {
    SearchBar,
    FolderTile,
    FolderPanel,
}

pub(super) fn configure_launchpad_liquid_spec(
    spec: &mut macos_optical::LiquidGlassSpec,
    dark: bool,
    role: LaunchpadGlassRole,
) {
    let tinted = spec.base_fills[0].0[3] > 0.01;
    spec.directional_specular_rim = true;
    // Fullscreen Launchpad sits atop its own `HostBackdropController` blur + dimmed veil;
    // keep `lip_bezel = false` so `OpticalPass` never routes Launchpad chrome or expanded
    // folder panels to an external raw-desktop `lens_source` (which would punch straight
    // through the Launchpad backdrop).
    spec.lip_bezel = false;
    spec.corner_smoothing = 0.6;
    spec.inside_stroke = None;
    spec.frost_radius = match role {
        LaunchpadGlassRole::FolderPanel => spec.frost_radius.max(12.0),
        LaunchpadGlassRole::SearchBar | LaunchpadGlassRole::FolderTile => 0.0,
    };
    if !dark {
        // In Light Launchpad, Dock's downward-darkening Luminosity fill (`172.5/255`) combined
        // with the translucent Launchpad surface shifts opened folders into murky dark gray.
        // Use a unified luminous light glass coating across SearchBar, closed FolderTile, and
        // expanded FolderPanel so opening a folder preserves a stable Light glass background.
        let light_alpha = match (role, tinted) {
            (LaunchpadGlassRole::SearchBar, true) => 0.42,
            (LaunchpadGlassRole::SearchBar, false) => 0.30,
            (_, true) => 0.48,
            (_, false) => 0.36,
        };
        spec.base_fills = Default::default();
        spec.base_fills[0] = (
            [1.0, 1.0, 1.0, light_alpha],
            macos_optical::FigmaBlendMode::Normal,
        );
    }
    if let Some(physical) = &mut spec.physical {
        if !dark {
            physical.tint_alpha = 0.0;
        }
        match role {
            LaunchpadGlassRole::SearchBar => {
                physical.frost_mix = 0.0;
                physical.bezel_width_pt = 10.0;
                physical.glass_thickness_pt = 16.0;
                physical.specular_opacity = if dark { 0.84 } else { 0.88 };
                physical.opposite_rim_gain = 0.48;
            }
            LaunchpadGlassRole::FolderTile => {
                physical.frost_mix = 0.0;
                physical.bezel_width_pt = 9.0;
                physical.glass_thickness_pt = 15.0;
                physical.specular_opacity = if dark { 0.82 } else { 0.85 };
                physical.opposite_rim_gain = 0.45;
            }
            LaunchpadGlassRole::FolderPanel => {
                // Sample & blur the in-window Launchpad backdrop so fading desktop tiles
                // softly refract beneath the expanded folder without ever leaking raw desktop.
                physical.frost_mix = 0.45;
                physical.bezel_width_pt = 16.0;
                physical.glass_thickness_pt = 22.0;
                physical.specular_opacity = if dark { 0.88 } else { 0.92 };
                physical.opposite_rim_gain = 0.50;
            }
        }
    }
}

/// Luminous translucent glass gradient for `SearchBar` and `FolderTile` surfaces seated atop
/// Launchpad's fullscreen `HostBackdropController` blur, avoiding in-window `split_for_backdrop`
/// render-pass splits while preserving crisp macOS glass sheen in Dark and Light modes.
#[inline]
fn native_launchpad_glass_gradient(
    dark: bool,
    tinted: bool,
    role: LaunchpadGlassRole,
) -> (Color, Color) {
    match (dark, tinted, role) {
        (true, true, LaunchpadGlassRole::SearchBar) => {
            (Color::WHITE.alpha(0.15), Color::WHITE.alpha(0.09))
        }
        (true, false, LaunchpadGlassRole::SearchBar) => {
            (Color::WHITE.alpha(0.11), Color::WHITE.alpha(0.06))
        }
        (true, true, _) => (Color::WHITE.alpha(0.18), Color::WHITE.alpha(0.11)),
        (true, false, _) => (Color::WHITE.alpha(0.14), Color::WHITE.alpha(0.08)),
        (false, true, LaunchpadGlassRole::SearchBar) => {
            (Color::WHITE.alpha(0.46), Color::WHITE.alpha(0.36))
        }
        (false, false, LaunchpadGlassRole::SearchBar) => {
            (Color::WHITE.alpha(0.34), Color::WHITE.alpha(0.24))
        }
        (false, true, _) => (Color::WHITE.alpha(0.52), Color::WHITE.alpha(0.42)),
        (false, false, _) => (Color::WHITE.alpha(0.40), Color::WHITE.alpha(0.30)),
    }
}

/// Applies Launchpad glass chrome for search bar, folder preview tiles, and expanded folder
/// panels, with automatic Frosted and Reduce Transparency fallbacks.
///
/// `SearchBar` and `FolderTile` sit directly over the window's `HostBackdropController` blur and
/// use lightweight native continuous-corner translucent glass + dual hairline specular bezels so
/// they batch inside the main render pass with **0** `split_for_backdrop` copies. Only the single
/// expanded `FolderPanel` mounts the full `LiquidGlass` shader to softly refract and blur the
/// fading desktop tiles underneath.
pub(crate) fn launchpad_glass(
    base: El,
    s: &AppsLauncherState,
    scale: f32,
    role: LaunchpadGlassRole,
) -> El {
    let dark = s.dark;
    let reduced = s.reduce_transparency;
    if reduced || s.surface_style.is_frosted() {
        let styled = apply_glass_surface(
            base.continuous_corners(),
            GlassMaterialVariant::Regular,
            dark,
            reduced,
        );
        return apply_popover_dual_hairline_bezel_with_accessibility(styled, scale, dark, reduced);
    }

    if matches!(
        role,
        LaunchpadGlassRole::SearchBar | LaunchpadGlassRole::FolderTile
    ) {
        let tinted = s.surface_style.glass_tinted;
        let styled = if s.surface_style.host_backdrop_unavailable {
            base.continuous_corners()
                .fill(host_backdrop_unavailable_surface_fill(dark, tinted))
        } else {
            let (top, bottom) = native_launchpad_glass_gradient(dark, tinted, role);
            base.continuous_corners().gradient(top, bottom)
        };
        let rimmed = apply_popover_dual_hairline_bezel_with_accessibility(styled, scale, dark, false);
        return rimmed.box_shadow(Shadow::core_animation(
            0.0,
            1.0,
            3.0,
            Color::BLACK.alpha(if dark { 0.15 } else { 0.09 }),
        ));
    }

    SurfaceMaterial::card(s.surface_style, dark, false)
        .with_dpi_scale(scale)
        .with_shadow(SurfaceShadow::Dock)
        .map_liquid_spec(|spec| configure_launchpad_liquid_spec(spec, dark, role))
        .apply(base)
}
