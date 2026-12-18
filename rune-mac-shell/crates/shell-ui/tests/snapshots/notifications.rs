use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};
use shell_ui::widget_renderer::DesktopWidgetItemView;
use shell_ui::{
    NotificationCenterState, NotificationItemView, PopoverCallbacks, PopoverContent, PopoverState,
    compute_popover_size_dip, popover_view,
};
use shell_widget_ir::{
    CrossAlign, FontRole, KeyedWidgetNode, SemanticRole, WidgetBackground, WidgetHealthState,
    WidgetNode, WidgetSize, WidgetTree,
};

use crate::helpers::{snapshot_output_dir, write_png};

fn accessory(index: usize, title: &str, value: &str) -> DesktopWidgetItemView {
    let id = format!("sample-{index}");
    let line = |value: &str, size: f32, bold: bool| {
        KeyedWidgetNode::new(
            value,
            WidgetNode::Text {
                value: value.into(),
                font: FontRole::Caption,
                size_dip: size,
                bold,
                tabular_nums: true,
                max_lines: 1,
                role: SemanticRole::Primary,
            },
        )
    };
    let tree = WidgetTree {
        manifest_id: id.clone(),
        size: WidgetSize::AccRect,
        background: WidgetBackground::SystemGlass,
        root: KeyedWidgetNode::new(
            "r",
            WidgetNode::Column {
                gap_dip: 3.0,
                padding_dip: 10.0,
                align: CrossAlign::Start,
                children: vec![line(title, 11.5, false), line(value, 16.0, true)],
            },
        ),
        next_refresh_secs: 60,
        smart_relevance_score: 0.8,
        skeleton_loading: false,
    };
    DesktopWidgetItemView {
        instance_id: index as u64,
        widget_id: id,
        display_name: title.into(),
        enabled: true,
        tree: Some(tree),
        health: WidgetHealthState::Ok { render_us: 100 },
        ui_issues: Vec::new(),
    }
}

#[test]
fn notification_center_independent_glass_snapshots() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping notifications: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let accessory_widgets = [
        ("上海", "17 °C"),
        ("下次会议", "14:30"),
        ("电池", "86%"),
        ("本周活动", "5,326 步"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, value))| accessory(i, title, value))
    .collect();
    let mut nc = NotificationCenterState {
        accessory_widgets,
        ..Default::default()
    };
    for (i, (app, title, body)) in [
        ("日历", "设计评审", "今天 14:30 至 15:00"),
        ("日历", "项目例会", "明天 9:30"),
        ("邮件", "新版本准备就绪", "团队已完成检查，可以发布。"),
    ]
    .into_iter()
    .enumerate()
    {
        nc.items.push(NotificationItemView {
            id: i as u32,
            app_name: app.into(),
            title: title.into(),
            body: body.into(),
            attribution: if i == 2 {
                "通过 Microsoft Edge".into()
            } else {
                String::new()
            },
            relative_time: "5 分钟前".into(),
            ..Default::default()
        });
    }
    for (theme, dark, reduced) in [
        ("dark", true, false),
        ("light", false, false),
        ("rt", true, true),
    ] {
        for style in ["clear", "tinted", "aod", "frosted"] {
            nc.frosted_cards = style == "frosted";
            nc.glass_tinted = style == "tinted";
            nc.aod_mode = style == "aod";
            let content = PopoverContent::NotificationCenter(nc.clone());
            let size = compute_popover_size_dip(&content);
            let mut state = PopoverState::new(content, PopoverCallbacks::default());
            state.dark = dark;
            state.set_reduce_transparency(reduced);
            state.set_shadow_margin_dip(0.0);
            state.snap_open_settled();
            let mut rt = Runtime::new(state, popover_view, size, Env::new(dark, 1.0));
            rt.set_transparent(true);
            rt.frame(0.0);
            let (w, h) = (size.0 as u32, size.1 as u32);
            let target = Offscreen::new(&gpu.device, w, h);
            macos_optical::render_runtime_to_offscreen(
                &mut renderer,
                &gpu.device,
                &gpu.queue,
                &target,
                &mut rt,
            );
            let pixels = target.read(&gpu.device);
            write_png(
                &dir.join(format!("notification_{style}_{theme}.png")),
                w,
                h,
                &pixels,
            );
            let (_, y) = rt.find("nc-acc-0").expect("accessory");
            let alpha = |x: u32| pixels[((y as u32 * w + x) * 4 + 3) as usize];
            let card = alpha(w / 4);
            if reduced || style == "frosted" {
                assert!(card > 128, "missing matte accessory: {card}");
            } else {
                assert!(
                    card <= 8,
                    "mist-backed Liquid Glass card ({style}) must not stack card-level tint: {card}"
                );
            }
            let veil = alpha(w / 2);
            if reduced {
                assert_eq!(veil, 255);
            } else {
                assert!(veil < 48, "the separate mist should leave this gutter clear: {veil}");
            }
            let edit = rt.presented("nc-edit-widgets").unwrap().0;
            let clear = rt.presented("nc-clear-all").unwrap().0;
            assert!((edit[0] + edit[2] * 0.5 - size.0 * 0.5).abs() < 1.0);
            assert!((clear[0] + clear[2] + shell_ui::tokens::CC_PAD_DIP - size.0).abs() < 1.0);
            assert!(pixels[3] <= 4, "panel corners must remain clear");
        }
    }
}
