use shell_widget_ir::{
    CallbackToken, CrossAlign, FontRole, KeyedWidgetNode, SemanticRole, SfSymbol,
    WidgetAppearancePolicy, WidgetBackground, WidgetManifest, WidgetNode, WidgetRenderMode,
    WidgetSize, WidgetTree, contains_forbidden_emoji,
};

#[test]
fn widget_sizes_and_concentric_geometry_match_apple_hig() {
    assert_eq!(WidgetSize::Small.dimensions_dip(), (164.0, 164.0));
    assert_eq!(WidgetSize::Medium.dimensions_dip(), (344.0, 164.0));
    assert_eq!(WidgetSize::Large.dimensions_dip(), (344.0, 344.0));
    assert_eq!(WidgetSize::XLarge.dimensions_dip(), (704.0, 344.0));
    assert_eq!(WidgetSize::AccCircular.dimensions_dip(), (76.0, 76.0));
    assert_eq!(WidgetSize::AccCorner.dimensions_dip(), (76.0, 76.0));
    assert_eq!(WidgetSize::AccRect.dimensions_dip(), (168.0, 76.0));
    assert_eq!(WidgetSize::AccInline.dimensions_dip(), (344.0, 32.0));

    for size in WidgetSize::ALL_STANDARD {
        assert!(!size.is_accessory());
        assert_eq!(size.outer_radius_dip(), 22.0);
        assert_eq!(size.inner_padding_dip(), 14.0);
        assert_eq!(size.inner_radius_dip(), 8.0);
    }
    for size in WidgetSize::ALL_ACCESSORY {
        assert!(size.is_accessory());
    }
}

#[test]
fn emoji_detector_blocks_pictographs_and_allows_typography() {
    assert!(contains_forbidden_emoji("Sunny ☀️"));
    assert!(contains_forbidden_emoji("Alert 🔥"));
    assert!(contains_forbidden_emoji("Done ✓"));
    assert!(contains_forbidden_emoji("\u{E001}"));
    assert!(!contains_forbidden_emoji("22°C · ↑12% · 09:41 — Mon • Shanghai"));
}

#[test]
fn appearance_policy_and_ir_tree_basics() {
    assert_eq!(
        WidgetAppearancePolicy::default(),
        WidgetAppearancePolicy::AlwaysFullColor
    );
    assert_eq!(
        WidgetAppearancePolicy::AlwaysFullColor.resolve(false),
        WidgetRenderMode::FullColor
    );
    assert_eq!(
        WidgetAppearancePolicy::Auto.resolve(true),
        WidgetRenderMode::FullColor
    );
    assert_eq!(
        WidgetAppearancePolicy::Auto.resolve(false),
        WidgetRenderMode::Vibrant
    );
    let tree = WidgetTree {
        manifest_id: "weather_air".to_string(),
        size: WidgetSize::Medium,
        background: WidgetBackground::SystemGlass,
        root: KeyedWidgetNode::new(
            "root",
            WidgetNode::Column {
                gap_dip: 8.0,
                padding_dip: 14.0,
                align: CrossAlign::Start,
                children: vec![KeyedWidgetNode::new(
                    "btn",
                    WidgetNode::Button {
                        label: "Refresh".to_string(),
                        icon: Some(SfSymbol::Refresh),
                        token: CallbackToken::new(1, 2, "refresh"),
                        min_width_dip: 28.0,
                        min_height_dip: 28.0,
                        role: SemanticRole::Primary,
                        pill: true,
                    },
                )],
            },
        ),
        next_refresh_secs: 300,
        smart_relevance_score: 0.8,
        skeleton_loading: false,
    };
    assert_eq!(tree.size, WidgetSize::Medium);
    assert_eq!(WidgetManifest::default().accent_rgb, [0, 122, 255]);
    assert_eq!(FontRole::Micro.default_size_dip(), 11.0);
}

#[test]
fn island_widget_sizes_geometry_str_roundtrip_and_compat() {
    assert_eq!(WidgetSize::ALL_STANDARD.len(), 4);
    assert_eq!(WidgetSize::ALL_ACCESSORY.len(), 4);
    assert_eq!(WidgetSize::ALL_ISLAND.len(), 4);
    assert_eq!(WidgetSize::ALL.len(), 12);

    assert_eq!(WidgetSize::IslandCompact.dimensions_dip(), (240.0, 36.0));
    assert_eq!(WidgetSize::IslandCompact.outer_radius_dip(), 18.0);
    assert_eq!(WidgetSize::IslandCompact.inner_padding_dip(), 6.0);
    assert_eq!(WidgetSize::IslandCompact.inner_radius_dip(), 12.0);
    assert_eq!(WidgetSize::IslandCompact.grid_span(), (2, 1));

    assert_eq!(WidgetSize::IslandExpanded.dimensions_dip(), (340.0, 168.0));
    assert_eq!(WidgetSize::IslandExpanded.outer_radius_dip(), 28.0);
    assert_eq!(WidgetSize::IslandExpanded.inner_padding_dip(), 14.0);
    assert_eq!(WidgetSize::IslandExpanded.inner_radius_dip(), 14.0);
    assert_eq!(WidgetSize::IslandExpanded.grid_span(), (2, 1));

    assert_eq!(WidgetSize::IslandVertical.dimensions_dip(), (40.0, 180.0));
    assert_eq!(WidgetSize::IslandVertical.outer_radius_dip(), 20.0);
    assert_eq!(WidgetSize::IslandVertical.inner_padding_dip(), 6.0);
    assert_eq!(WidgetSize::IslandVertical.inner_radius_dip(), 14.0);
    assert_eq!(WidgetSize::IslandVertical.grid_span(), (1, 2));

    assert_eq!(WidgetSize::IslandDetached.dimensions_dip(), (184.0, 72.0));
    assert_eq!(WidgetSize::IslandDetached.outer_radius_dip(), 20.0);
    assert_eq!(WidgetSize::IslandDetached.inner_padding_dip(), 10.0);
    assert_eq!(WidgetSize::IslandDetached.inner_radius_dip(), 10.0);
    assert_eq!(WidgetSize::IslandDetached.grid_span(), (1, 1));

    for size in WidgetSize::ALL_STANDARD {
        assert!(!size.is_island());
        assert!(!size.is_accessory());
    }
    for size in WidgetSize::ALL_ACCESSORY {
        assert!(!size.is_island());
        assert!(size.is_accessory());
    }
    for size in WidgetSize::ALL_ISLAND {
        assert!(size.is_island());
        assert!(!size.is_accessory());
    }

    for size in WidgetSize::ALL {
        let id = size.as_str_id();
        assert_eq!(WidgetSize::from_str_id(id), Some(size));
        assert_eq!(WidgetSize::from_str_id(&id.to_ascii_uppercase()), Some(size));
    }

    assert!(WidgetSize::Small < WidgetSize::AccInline);
    assert!(WidgetSize::AccInline < WidgetSize::IslandCompact);
    assert!(WidgetSize::IslandCompact < WidgetSize::IslandDetached);

    assert_eq!(WidgetSize::from_str_id("island-compact"), Some(WidgetSize::IslandCompact));
    assert_eq!(WidgetSize::from_str_id("island-expanded"), Some(WidgetSize::IslandExpanded));
    assert_eq!(WidgetSize::from_str_id("island-vertical"), Some(WidgetSize::IslandVertical));
    assert_eq!(WidgetSize::from_str_id("island-detached"), Some(WidgetSize::IslandDetached));
    assert_eq!(WidgetSize::from_str_id("small"), Some(WidgetSize::Small));
    assert_eq!(WidgetSize::from_str_id("acc_inline"), Some(WidgetSize::AccInline));
}

#[test]
fn manifest_supports_island_and_island_symbols_roundtrip() {
    let mut manifest = WidgetManifest::default();
    assert!(!manifest.supports_island());

    manifest.supported_sizes.push(WidgetSize::IslandCompact);
    assert!(manifest.supports_island());

    for (sym, aliases) in [
        (SfSymbol::Waveform, &["waveform", "waveform.path"][..]),
        (SfSymbol::QuoteBubble, &["quote.bubble", "quote_bubble", "lyrics"][..]),
        (
            SfSymbol::ArrowUpArrowDown,
            &["arrow.up.arrow.down", "arrow_up_arrow_down", "swap"][..],
        ),
        (SfSymbol::Bag, &["bag", "bag.fill", "shelf"][..]),
        (SfSymbol::Pin, &["pin", "pin.fill"][..]),
        (
            SfSymbol::RectangleOnRectangle,
            &["rectangle.on.rectangle", "rectangle_on_rectangle", "detach"][..],
        ),
    ] {
        assert_eq!(SfSymbol::from_name(sym.as_name()), Some(sym));
        for alias in aliases {
            assert_eq!(SfSymbol::from_name(alias), Some(sym), "alias `{alias}`");
        }
    }
}
