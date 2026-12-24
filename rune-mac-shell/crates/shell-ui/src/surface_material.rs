//! Single source of truth for NanoDock Liquid Glass & Frosted Glass surface materials.
//!
//! All glass surfaces (Dock pill, Control Center Bento cards, Notification Center cards &
//! accessories, Widget Gallery previews, Desktop Widgets, and floating Popovers) derive from
//! [`SurfaceMaterial`]. Callers inherit global material design automatically and can customize
//! individual surfaces via builder overrides or the polymorphic [`SurfaceMaterialPolicy`] trait.

use macos_kit::{
    materials::magnify_lens_spec_for_component,
    optical::OpticalComponentKind,
    theme::{GlassBackdropMode, MacTheme},
};
use macos_optical::{FigmaBlendMode, LiquidGlassSpec, MacosOpticalElExt};
use rune::{Color, El, Shadow};

use crate::colors::{
    GlassMaterialVariant, apply_dock_liquid_glass_rim_with_accessibility, apply_glass_surface,
    frosted_surface_fill, host_backdrop_unavailable_surface_fill, popover_card_border,
};

/// Default blur strength percentage shared by Dock, cards, and overlays.
pub const DEFAULT_SURFACE_BLUR_PERCENT: u32 = 25;
/// Upper bound on internal optical blur percentage for Liquid Glass cards and popovers
/// (`<= 11.2 DIP`), matching Dock clarity so high global `blur = 100` never washes Liquid Glass
/// cards into flat frosted slabs.
pub const LIQUID_GLASS_MAX_CARD_BLUR_PERCENT: u32 = 28;

/// Global surface material mode selected in Settings -> Global Style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GlobalMaterialMode {
    /// macOS Liquid Glass refraction lens (supports Clear / Tinted styles).
    #[default]
    LiquidGlass,
    /// Traditional Frosted Glass surface without refraction lens distortion.
    Frosted,
}

impl GlobalMaterialMode {
    #[inline]
    pub const fn from_frosted(frosted: bool) -> Self {
        if frosted {
            Self::Frosted
        } else {
            Self::LiquidGlass
        }
    }

    #[inline]
    pub const fn is_frosted(self) -> bool {
        matches!(self, Self::Frosted)
    }

    #[inline]
    pub const fn is_liquid_glass(self) -> bool {
        matches!(self, Self::LiquidGlass)
    }
}

/// Propagated global material state snapshot shared across all NanoDock windows & surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlobalSurfaceStyle {
    pub mode: GlobalMaterialMode,
    pub glass_tinted: bool,
    pub blur_percent: u32,
    /// Integrated / low-bandwidth GPU mode (disables expensive in-window blur lenses).
    pub low_cost_igpu: bool,
    /// True on Windows 10 or when DWM `HostBackdrop` attachment fails so glass/frosted surfaces
    /// elevate to a clean high-opacity matte-frosted backing instead of turning muddy or black.
    pub host_backdrop_unavailable: bool,
}

impl Default for GlobalSurfaceStyle {
    fn default() -> Self {
        Self {
            mode: GlobalMaterialMode::LiquidGlass,
            glass_tinted: true,
            blur_percent: DEFAULT_SURFACE_BLUR_PERCENT,
            low_cost_igpu: false,
            host_backdrop_unavailable: false,
        }
    }
}

impl GlobalSurfaceStyle {
    #[inline]
    pub const fn from_flags(frosted: bool, glass_tinted: bool, blur_percent: u32) -> Self {
        Self {
            mode: GlobalMaterialMode::from_frosted(frosted),
            glass_tinted,
            blur_percent,
            low_cost_igpu: false,
            host_backdrop_unavailable: false,
        }
    }

    #[inline]
    pub const fn with_low_cost_igpu(mut self, low_cost_igpu: bool) -> Self {
        self.low_cost_igpu = low_cost_igpu;
        self
    }

    #[inline]
    pub const fn with_host_backdrop_unavailable(
        mut self,
        host_backdrop_unavailable: bool,
    ) -> Self {
        self.host_backdrop_unavailable = host_backdrop_unavailable;
        self
    }

    #[inline]
    pub const fn is_frosted(self) -> bool {
        self.mode.is_frosted()
    }

    #[inline]
    pub const fn is_liquid_glass(self) -> bool {
        self.mode.is_liquid_glass()
    }

    #[inline]
    pub const fn with_mode(mut self, mode: GlobalMaterialMode) -> Self {
        self.mode = mode;
        self
    }

    #[inline]
    pub const fn with_frosted(mut self, frosted: bool) -> Self {
        self.mode = GlobalMaterialMode::from_frosted(frosted);
        self
    }

    /// Forces Frosted mode when `force_frosted` is true (e.g. per-panel frosted override).
    #[inline]
    pub const fn frosted_or(mut self, force_frosted: bool) -> Self {
        if force_frosted {
            self.mode = GlobalMaterialMode::Frosted;
        }
        self
    }

    #[inline]
    pub const fn with_tinted(mut self, tinted: bool) -> Self {
        self.glass_tinted = tinted;
        self
    }

    #[inline]
    pub const fn with_blur_percent(mut self, blur_percent: u32) -> Self {
        self.blur_percent = blur_percent;
        self
    }
}

/// Semantic surface role determining default shadow, rim, and frosted backing behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceRole {
    Dock,
    Card,
    Popover(GlassMaterialVariant),
}

/// Elevation shadow preset applied by [`SurfaceMaterial`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceShadow {
    None,
    Card,
    Dock,
}

/// Read-only context passed to [`SurfaceMaterialPolicy`] hooks during polymorphic rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceRenderContext {
    pub role: SurfaceRole,
    pub style: GlobalSurfaceStyle,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub dpi_scale: f32,
}

/// Polymorphic extension point allowing specialized surfaces to inherit [`SurfaceMaterial`]
/// while overriding Liquid Glass shader parameters, Frosted styling, or Reduce Transparency output.
pub trait SurfaceMaterialPolicy {
    fn customize_liquid_spec(&self, _spec: &mut LiquidGlassSpec, _ctx: SurfaceRenderContext) {}

    fn customize_frosted_surface(&self, el: El, _ctx: SurfaceRenderContext) -> El {
        el
    }

    fn customize_reduced_surface(&self, el: El, _ctx: SurfaceRenderContext) -> El {
        el
    }
}

/// Default no-op policy that applies the canonical single-source-of-truth material as-is.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultSurfacePolicy;

impl SurfaceMaterialPolicy for DefaultSurfacePolicy {}

/// Desktop capture uses a blur radius in DIP; native Gaussian blur uses half that as sigma.
#[inline]
pub fn frost_radius_for_blur(percent: u32) -> f32 {
    percent.min(100) as f32 * 0.4
}

/// Canonical translucent backdrop track tint under Liquid Glass cards & surfaces.
#[inline]
pub fn lens_track_color(dark: bool) -> Color {
    if dark {
        Color::BLACK.alpha(0.16)
    } else {
        Color::WHITE.alpha(0.13)
    }
}

/// Translucent backing tint specifically for floating menu/popover Liquid Glass cards so Light
/// Mode text and disabled items stay legible over dark desktop wallpapers and during Frame-0
/// before WGC lens capture delivers its first texture.
#[inline]
pub fn popover_lens_track_color(dark: bool, tinted: bool) -> Color {
    if dark {
        Color::BLACK.alpha(if tinted { 0.30 } else { 0.20 })
    } else {
        Color::WHITE.alpha(if tinted { 0.62 } else { 0.42 })
    }
}

/// Single source of truth for the NanoDock Liquid Glass optical specification.
///
/// Editing this function updates every Liquid Glass surface that inherits from [`SurfaceMaterial`].
pub fn base_liquid_glass_spec(dark: bool, tinted: bool, blur_percent: u32) -> LiquidGlassSpec {
    base_liquid_glass_spec_with_backdrop(
        dark,
        tinted,
        blur_percent,
        GlassBackdropMode::ExternalHostBackdrop,
    )
}

/// Builds the canonical NanoDock Liquid Glass spec with an explicit [`GlassBackdropMode`]
/// (for in-window glass overlays such as NanoShot capture toolbars and studio previews).
pub fn base_liquid_glass_spec_with_backdrop(
    dark: bool,
    tinted: bool,
    blur_percent: u32,
    backdrop_mode: GlassBackdropMode,
) -> LiquidGlassSpec {
    let theme = MacTheme {
        dark,
        backdrop_mode,
        ..MacTheme::default()
    };
    let mut spec = magnify_lens_spec_for_component(
        &theme,
        OpticalComponentKind::Switch,
        1.0,
        false,
        [1.0, 1.0, 0.0, 0.0],
    );
    spec.corner_smoothing = 0.6;
    spec.frost_radius = frost_radius_for_blur(blur_percent);
    spec.directional_specular_rim = true;
    spec.inside_stroke = None;
    if tinted {
        if let Some(physical) = &mut spec.physical {
            physical.tint_alpha = 0.0;
        }
        if dark {
            spec.base_fills[0] = (
                [30.0 / 255.0, 30.0 / 255.0, 34.0 / 255.0, 0.42],
                FigmaBlendMode::Luminosity,
            );
            spec.base_fills[1] = (
                [20.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0, 0.14],
                FigmaBlendMode::Normal,
            );
        } else {
            // Exact macOS Light Dock luminance transfer:
            //   out = (7/11) * bg + (4/11) * (172.5 / 255)
            //   #FFFFFF (255) -> #E1E1E1 (225), #F4F4F4 (244) -> #DADADA (218)
            // Using W3C Luminosity blend preserves hue & chroma over colorful wallpapers.
            let target_luma = 172.5 / 255.0;
            spec.base_fills[0] = (
                [target_luma, target_luma, target_luma, 4.0 / 11.0],
                FigmaBlendMode::Luminosity,
            );
        }
    } else if let Some(physical) = &mut spec.physical {
        physical.tint_alpha = if dark { 0.10 } else { 0.065 };
    }
    spec
}

/// Composable surface material descriptor derived from the global material source of truth.
#[derive(Clone, Debug)]
pub struct SurfaceMaterial {
    role: SurfaceRole,
    style: GlobalSurfaceStyle,
    dark: bool,
    reduce_transparency: bool,
    dpi_scale: f32,
    shadow: SurfaceShadow,
    frosted_fill_override: Option<Color>,
    apply_frosted_fill: bool,
    liquid_spec_override: Option<LiquidGlassSpec>,
}

impl SurfaceMaterial {
    /// Creates a Dock pill surface material inheriting the global style.
    pub fn dock(style: GlobalSurfaceStyle, dark: bool, reduce_transparency: bool) -> Self {
        Self {
            role: SurfaceRole::Dock,
            style,
            dark,
            reduce_transparency,
            dpi_scale: 1.0,
            shadow: SurfaceShadow::Dock,
            frosted_fill_override: None,
            apply_frosted_fill: true,
            liquid_spec_override: None,
        }
    }

    /// Creates a floating card material (Control Center, Notification Center, Widget cards)
    /// inheriting the global style.
    pub fn card(style: GlobalSurfaceStyle, dark: bool, reduce_transparency: bool) -> Self {
        Self {
            role: SurfaceRole::Card,
            style,
            dark,
            reduce_transparency,
            dpi_scale: 1.0,
            shadow: SurfaceShadow::Card,
            frosted_fill_override: None,
            apply_frosted_fill: false,
            liquid_spec_override: None,
        }
    }

    /// Creates a Popover / Launcher container material inheriting the global style.
    pub fn popover(
        variant: GlassMaterialVariant,
        style: GlobalSurfaceStyle,
        dark: bool,
        reduce_transparency: bool,
    ) -> Self {
        Self {
            role: SurfaceRole::Popover(variant),
            style,
            dark,
            reduce_transparency,
            dpi_scale: 1.0,
            shadow: SurfaceShadow::None,
            frosted_fill_override: None,
            apply_frosted_fill: true,
            liquid_spec_override: None,
        }
    }

    #[inline]
    pub const fn with_mode(mut self, mode: GlobalMaterialMode) -> Self {
        self.style.mode = mode;
        self
    }

    #[inline]
    pub const fn with_frosted(mut self, frosted: bool) -> Self {
        self.style = self.style.with_frosted(frosted);
        self
    }

    #[inline]
    pub const fn with_tinted(mut self, tinted: bool) -> Self {
        self.style.glass_tinted = tinted;
        self
    }

    #[inline]
    pub const fn with_blur_percent(mut self, blur_percent: u32) -> Self {
        self.style.blur_percent = blur_percent;
        self
    }

    #[inline]
    pub const fn with_dpi_scale(mut self, dpi_scale: f32) -> Self {
        self.dpi_scale = dpi_scale;
        self
    }

    #[inline]
    pub const fn with_shadow(mut self, shadow: SurfaceShadow) -> Self {
        self.shadow = shadow;
        self
    }

    /// Applies the canonical frosted fill directly onto `el` when in Frosted mode.
    #[inline]
    pub const fn with_auto_frosted_fill(mut self, enabled: bool) -> Self {
        self.apply_frosted_fill = enabled;
        self
    }

    /// Overrides the Frosted mode fill color for this specific surface.
    #[inline]
    pub const fn with_frosted_fill(mut self, fill: Color) -> Self {
        self.frosted_fill_override = Some(fill);
        self.apply_frosted_fill = true;
        self
    }

    /// Inherits the canonical [`LiquidGlassSpec`] and applies a custom mutation on top.
    pub fn map_liquid_spec(mut self, f: impl FnOnce(&mut LiquidGlassSpec)) -> Self {
        let mut spec = self.liquid_glass_spec();
        f(&mut spec);
        self.liquid_spec_override = Some(spec);
        self
    }

    #[inline]
    pub const fn is_liquid_glass(&self) -> bool {
        !self.reduce_transparency && self.style.is_liquid_glass()
    }

    #[inline]
    pub const fn is_frosted(&self) -> bool {
        !self.reduce_transparency && self.style.is_frosted()
    }

    /// Resolves the canonical fill color for this surface (Liquid Glass track vs Frosted fill vs
    /// HostBackdrop-unavailable safe matte fill vs Reduce Transparency solid fill).
    pub fn backdrop_fill(&self) -> Color {
        if let Some(fill) = self.frosted_fill_override
            && !self.is_liquid_glass()
        {
            return fill;
        }
        if !self.reduce_transparency && self.style.host_backdrop_unavailable {
            return host_backdrop_unavailable_surface_fill(self.dark, self.style.glass_tinted);
        }
        if self.is_liquid_glass() {
            lens_track_color(self.dark)
        } else {
            frosted_surface_fill(self.dark, self.reduce_transparency, self.style.glass_tinted)
        }
    }

    /// Resolves the effective [`LiquidGlassSpec`] derived from the single source of truth.
    ///
    /// Every surface (Dock, Cards, and Popovers) inherits the exact Dock Liquid Glass design,
    /// including `Clear` / `Tinted` and `blur_percent`, unless explicitly overridden.
    pub fn liquid_glass_spec(&self) -> LiquidGlassSpec {
        self.liquid_spec_override.unwrap_or_else(|| {
            let effective_blur = match self.role {
                SurfaceRole::Dock => self.style.blur_percent,
                SurfaceRole::Card | SurfaceRole::Popover(_) => {
                    self.style.blur_percent.min(LIQUID_GLASS_MAX_CARD_BLUR_PERCENT)
                }
            };
            let mut spec = base_liquid_glass_spec(self.dark, self.style.glass_tinted, effective_blur);
            if matches!(self.role, SurfaceRole::Popover(_)) && !self.dark {
                // Keep Light Mode dropdown/popover menus crisp and legible over dark desktop
                // wallpapers (macOS Tahoe Light menus carry a milky white optical veil above the
                // refracted backdrop, whereas the Dock stays darker to showcase colorful app icons).
                let veil_alpha = if self.style.glass_tinted { 0.56 } else { 0.34 };
                spec.base_fills[1] = (
                    [248.0 / 255.0, 248.0 / 255.0, 252.0 / 255.0, veil_alpha],
                    FigmaBlendMode::Normal,
                );
            }
            spec
        })
    }

    #[inline]
    pub const fn context(&self) -> SurfaceRenderContext {
        SurfaceRenderContext {
            role: self.role,
            style: self.style,
            dark: self.dark,
            reduce_transparency: self.reduce_transparency,
            dpi_scale: self.dpi_scale,
        }
    }

    /// Applies this surface material using the default canonical policy.
    pub fn apply(self, base: El) -> El {
        self.apply_with_policy(base, &DefaultSurfacePolicy)
    }

    /// Applies this surface material with a polymorphic [`SurfaceMaterialPolicy`].
    pub fn apply_with_policy(self, base: El, policy: &impl SurfaceMaterialPolicy) -> El {
        let ctx = self.context();
        let dark = self.dark;
        let styled = if self.reduce_transparency {
            let reduced = match self.role {
                SurfaceRole::Dock => {
                    let matte = apply_glass_surface(base, GlassMaterialVariant::Clear, dark, true);
                    apply_dock_liquid_glass_rim_with_accessibility(
                        matte,
                        self.dpi_scale,
                        dark,
                        true,
                    )
                }
                SurfaceRole::Card => {
                    base.border_gradient(0.75, popover_card_border(dark), Color::TRANSPARENT)
                }
                SurfaceRole::Popover(variant) => apply_glass_surface(base, variant, dark, true),
            };
            policy.customize_reduced_surface(reduced, ctx)
        } else if self.style.is_frosted() {
            let safe_no_backdrop = self.style.host_backdrop_unavailable;
            let frosted = match self.role {
                SurfaceRole::Dock => {
                    let fill = self.frosted_fill_override.unwrap_or_else(|| {
                        if safe_no_backdrop {
                            host_backdrop_unavailable_surface_fill(dark, self.style.glass_tinted)
                        } else {
                            frosted_surface_fill(dark, false, false)
                        }
                    });
                    apply_dock_liquid_glass_rim_with_accessibility(
                        base.fill(fill),
                        self.dpi_scale,
                        dark,
                        false,
                    )
                }
                SurfaceRole::Card => {
                    let card = if self.apply_frosted_fill || safe_no_backdrop {
                        base.fill(self.backdrop_fill())
                    } else {
                        base
                    };
                    card.border_gradient(0.75, popover_card_border(dark), Color::TRANSPARENT)
                }
                SurfaceRole::Popover(variant) => {
                    if let Some(fill) = self.frosted_fill_override {
                        base.fill(fill)
                    } else if safe_no_backdrop {
                        base.fill(host_backdrop_unavailable_surface_fill(
                            dark,
                            self.style.glass_tinted,
                        ))
                    } else {
                        apply_glass_surface(base, variant, dark, false)
                    }
                }
            };
            policy.customize_frosted_surface(frosted, ctx)
        } else {
            let mut spec = self.liquid_glass_spec();
            policy.customize_liquid_spec(&mut spec, ctx);
            let safe_no_backdrop = self.style.host_backdrop_unavailable;
            match self.role {
                SurfaceRole::Popover(_) => {
                    let backing = if safe_no_backdrop {
                        host_backdrop_unavailable_surface_fill(dark, self.style.glass_tinted)
                    } else {
                        popover_lens_track_color(dark, self.style.glass_tinted)
                    };
                    base.continuous_corners().fill(backing).liquid_glass(spec)
                }
                SurfaceRole::Card if safe_no_backdrop => base
                    .continuous_corners()
                    .fill(host_backdrop_unavailable_surface_fill(
                        dark,
                        self.style.glass_tinted,
                    ))
                    .liquid_glass(spec),
                SurfaceRole::Dock | SurfaceRole::Card => {
                    base.continuous_corners().liquid_glass(spec)
                }
            }
        };

        apply_surface_shadow(styled, self.shadow, dark)
    }
}

fn apply_surface_shadow(el: El, shadow: SurfaceShadow, dark: bool) -> El {
    match shadow {
        SurfaceShadow::None => el,
        SurfaceShadow::Card => el.box_shadow(Shadow::core_animation(
            0.0,
            1.0,
            3.0,
            Color::BLACK.alpha(if dark { 0.15 } else { 0.09 }),
        )),
        SurfaceShadow::Dock => el
            .box_shadow(Shadow::core_animation(
                0.0,
                6.0,
                14.0,
                Color::BLACK.alpha(if dark { 0.24 } else { 0.15 }),
            ))
            .box_shadow(Shadow::core_animation(
                0.0,
                1.0,
                3.0,
                Color::BLACK.alpha(if dark { 0.15 } else { 0.09 }),
            )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CustomBlurPolicy(f32);
    impl SurfaceMaterialPolicy for CustomBlurPolicy {
        fn customize_liquid_spec(&self, spec: &mut LiquidGlassSpec, _ctx: SurfaceRenderContext) {
            spec.frost_radius = self.0;
        }
    }

    #[test]
    fn global_surface_style_toggles_liquid_and_frosted() {
        let liquid = GlobalSurfaceStyle::from_flags(false, true, 30);
        assert!(liquid.is_liquid_glass());
        assert!(!liquid.is_frosted());

        let frosted = liquid.with_frosted(true);
        assert!(frosted.is_frosted());
        assert!(!frosted.is_liquid_glass());
        assert_eq!(frosted.blur_percent, 30);
        assert!(frosted.glass_tinted);
    }

    #[test]
    fn surface_material_inherits_and_allows_override() {
        let style = GlobalSurfaceStyle::from_flags(false, true, 20);
        let base = SurfaceMaterial::card(style, true, false);
        let base_spec = base.liquid_glass_spec();
        assert!((base_spec.frost_radius - frost_radius_for_blur(20)).abs() < 1e-4);

        // High global blur (`100%`) is capped on Liquid Glass cards so optical clarity stays
        // cohesive with the Dock instead of washing into a flat frosted slab.
        let high_blur = SurfaceMaterial::card(GlobalSurfaceStyle::from_flags(false, true, 100), true, false);
        assert!(
            (high_blur.liquid_glass_spec().frost_radius
                - frost_radius_for_blur(LIQUID_GLASS_MAX_CARD_BLUR_PERCENT))
            .abs()
                < 1e-4
        );

        let overridden = base.clone().map_liquid_spec(|spec| {
            spec.frost_radius = frost_radius_for_blur(80);
            spec.corner_smoothing = 0.85;
        });
        let over_spec = overridden.liquid_glass_spec();
        assert!((over_spec.frost_radius - frost_radius_for_blur(80)).abs() < 1e-4);
        assert!((over_spec.corner_smoothing - 0.85).abs() < 1e-4);

        let frosted = SurfaceMaterial::card(style.with_frosted(true), true, false);
        assert!(frosted.is_frosted());
        assert_eq!(frosted.backdrop_fill(), frosted_surface_fill(true, false, true));

        let _el = SurfaceMaterial::card(style, false, false)
            .apply_with_policy(rune::el(), &CustomBlurPolicy(12.0));
    }

    #[test]
    fn dock_and_widgets_inherit_single_source_of_truth() {
        let dark_tinted = base_liquid_glass_spec(true, true, DEFAULT_SURFACE_BLUR_PERCENT);
        assert_eq!(dark_tinted, crate::dock::dock_liquid_glass_spec(true));

        let light_clear = base_liquid_glass_spec(false, false, DEFAULT_SURFACE_BLUR_PERCENT);
        assert_eq!(
            light_clear,
            crate::dock::dock_liquid_glass_spec_styled(false, false)
        );

        let mut gallery = crate::popover::gallery_window::Gallery {
            locale: crate::i18n::UiLocale::ZhCn,
            frosted: false,
            ..Default::default()
        };
        assert_eq!(gallery.surface_style().mode, GlobalMaterialMode::LiquidGlass);
        gallery.frosted = true;
        assert_eq!(gallery.surface_style().mode, GlobalMaterialMode::Frosted);

        let mut widgets =
            crate::widget_renderer::DesktopWidgetsState::new([0.0, 0.0, 800.0, 600.0], true, false);
        widgets.frosted = true;
        widgets.glass_tinted = false;
        widgets.blur_percent = 60;
        assert_eq!(
            widgets.surface_style(),
            GlobalSurfaceStyle::from_flags(true, false, 60)
        );
    }

    #[test]
    fn popover_light_liquid_glass_adds_milky_veil_without_altering_dock() {
        let tinted_style = GlobalSurfaceStyle::from_flags(false, true, 100);
        let clear_style = GlobalSurfaceStyle::from_flags(false, false, 100);

        let light_tinted_pop =
            SurfaceMaterial::popover(GlassMaterialVariant::Regular, tinted_style, false, false)
                .liquid_glass_spec();
        let light_clear_pop =
            SurfaceMaterial::popover(GlassMaterialVariant::Regular, clear_style, false, false)
                .liquid_glass_spec();
        let dark_tinted_pop =
            SurfaceMaterial::popover(GlassMaterialVariant::Regular, tinted_style, true, false)
                .liquid_glass_spec();
        let light_dock = SurfaceMaterial::dock(tinted_style, false, false).liquid_glass_spec();

        assert!(
            light_tinted_pop.base_fills[1].0[3] > 0.50,
            "Light Tinted popover must carry a milky white optical veil over dark wallpapers"
        );
        assert!(
            light_clear_pop.base_fills[1].0[3] > 0.30
                && light_clear_pop.base_fills[1].0[3] < light_tinted_pop.base_fills[1].0[3],
            "Light Clear popover veil must stay translucent while more airy than Tinted"
        );
        assert_eq!(
            dark_tinted_pop,
            base_liquid_glass_spec(true, true, LIQUID_GLASS_MAX_CARD_BLUR_PERCENT),
            "Dark popover must preserve the dark Liquid Glass formula"
        );
        assert_eq!(
            light_dock.base_fills[1].0[3], 0.0,
            "Dock Liquid Glass spec must stay untouched by popover readability veil"
        );
        assert!(popover_lens_track_color(false, true).a > popover_lens_track_color(false, false).a);
        assert!(popover_lens_track_color(true, true).a > popover_lens_track_color(true, false).a);
    }

    #[test]
    fn host_backdrop_unavailable_elevates_safe_opacity_and_defaults_false() {
        let def = GlobalSurfaceStyle::default();
        assert!(!def.low_cost_igpu);
        assert!(!def.host_backdrop_unavailable);

        let fallback = def.with_frosted(true).with_low_cost_igpu(true).with_host_backdrop_unavailable(true);
        assert!(fallback.low_cost_igpu && fallback.host_backdrop_unavailable);

        for tinted in [false, true] {
            let light = SurfaceMaterial::popover(GlassMaterialVariant::Regular, fallback.with_tinted(tinted), false, false).backdrop_fill();
            let dark = SurfaceMaterial::popover(GlassMaterialVariant::Regular, fallback.with_tinted(tinted), true, false).backdrop_fill();
            assert!(light.a >= 0.90, "light fallback alpha must be >= 0.90, got {}", light.a);
            assert!(dark.a >= 0.88, "dark fallback alpha must be >= 0.88, got {}", dark.a);
        }
    }
}
