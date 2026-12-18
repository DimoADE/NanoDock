//! Real-time Key/Mouse HUD tracker and transparent click-through Rune overlay for NanoShot
//! region screen recording.
//!
//! Uses a lightweight 120 Hz `GetAsyncKeyState` edge+latch poller (checking both `0x8000` current
//! down state and `0x0001` pressed-since-last-poll latch) so transient clicks and keystrokes are
//! captured reliably without installing any global `SetWindowsHookExW` hook.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{App, AppHandle, AppSpec, Cx, El, WindowHandle, WindowOptions, WindowSpec};
use shell_capture::SelectionRect;
use shell_compositor::{configure_hud_overlay_window, position_window_px};
use shell_ui::shot::{ShotHudRipple, ShotRecordHudState, shot_record_hud_view};
use shell_win32::get_cursor_pos_px;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetWindowPos,
};

use crate::app::bootstrap::extract_win32_hwnd;
use crate::state::ShellRuntime;

const RIPPLE_TTL_MS: u64 = 480;
const KEY_TTL_MS: u64 = 1500;
const MAX_KEY_BADGES: usize = 4;

const TRACKED_VKS: &[u16] = &[
    0x08, 0x09, 0x0D, 0x1B, 0x20, 0x25, 0x26, 0x27, 0x28, 0x2E, 0x30, 0x31, 0x32, 0x33, 0x34,
    0x35, 0x36, 0x37, 0x38, 0x39, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A,
    0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
    0x5A, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x7B,
];

static HUD_WINDOW_GEN: AtomicU64 = AtomicU64::new(1);

struct HudRippleRecord {
    x_dip: f32,
    y_dip: f32,
    is_right: bool,
    created: Instant,
}

struct HudKeyRecord {
    label: String,
    updated: Instant,
}

struct HudInner {
    rect: SelectionRect,
    dpi_scale: f32,
    held: [bool; 256],
    ripples: Vec<HudRippleRecord>,
    keys: VecDeque<HudKeyRecord>,
}

/// Thread-safe live key/mouse HUD state shared between the input sampler and UI updater.
pub(crate) struct HudSharedState {
    inner: Mutex<HudInner>,
}

impl HudSharedState {
    pub(crate) fn new(rect: SelectionRect, dpi_scale: f32) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(HudInner {
                rect,
                dpi_scale: dpi_scale.clamp(0.5, 4.0),
                held: [false; 256],
                ripples: Vec::new(),
                keys: VecDeque::new(),
            }),
        })
    }

    fn on_mouse_click(&self, px: i32, py: i32, is_right: bool) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !g.rect.contains_point(px, py) {
            return;
        }
        let x_dip = (px - g.rect.left) as f32 / g.dpi_scale;
        let y_dip = (py - g.rect.top) as f32 / g.dpi_scale;
        g.ripples.push(HudRippleRecord {
            x_dip,
            y_dip,
            is_right,
            created: Instant::now(),
        });
        if g.ripples.len() > 8 {
            g.ripples.remove(0);
        }
    }

    fn on_key_edge(&self, vk: u16, down: bool, latched: bool) {
        let idx = vk as usize;
        if idx >= 256 {
            return;
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let was_held = g.held[idx];
        g.held[idx] = down;
        let triggered = (down && !was_held) || (!was_held && latched);
        if !triggered {
            return;
        }
        let Some(name) = vk_to_keycap_name(vk) else {
            return;
        };
        let mut parts = Vec::new();
        if is_vk_down(VK_CONTROL.0) {
            parts.push("Ctrl");
        }
        if is_vk_down(VK_MENU.0) {
            parts.push("Alt");
        }
        if is_vk_down(VK_SHIFT.0) {
            parts.push("Shift");
        }
        parts.push(name);
        let label = parts.join(" + ");
        if g.keys.len() >= MAX_KEY_BADGES {
            g.keys.pop_front();
        }
        g.keys.push_back(HudKeyRecord {
            label,
            updated: Instant::now(),
        });
    }

    pub(crate) fn snapshot(&self) -> (Vec<String>, Vec<ShotHudRipple>) {
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ripple_ttl = Duration::from_millis(RIPPLE_TTL_MS);
        let key_ttl = Duration::from_millis(KEY_TTL_MS);
        g.ripples
            .retain(|r| now.saturating_duration_since(r.created) < ripple_ttl);
        while let Some(front) = g.keys.front() {
            if now.saturating_duration_since(front.updated) >= key_ttl {
                g.keys.pop_front();
            } else {
                break;
            }
        }
        let keys = g.keys.iter().map(|k| k.label.clone()).collect();
        let ripples = g
            .ripples
            .iter()
            .map(|r| {
                let elapsed = now.saturating_duration_since(r.created).as_secs_f32() * 1000.0;
                ShotHudRipple {
                    x_dip: r.x_dip,
                    y_dip: r.y_dip,
                    progress: (elapsed / RIPPLE_TTL_MS as f32).clamp(0.0, 1.0),
                    is_right: r.is_right,
                }
            })
            .collect();
        (keys, ripples)
    }
}

/// Active click-through Key/Mouse HUD window + background input sampler thread.
pub(crate) struct ActiveRecordHud {
    runtime: Arc<ShellRuntime>,
    hwnd: Arc<Mutex<isize>>,
    window_handle: Option<WindowHandle>,
    app_handle: AppHandle<ShotRecordHudState>,
    stop: Arc<AtomicBool>,
}

impl ActiveRecordHud {
    pub(crate) fn start_on_ui_thread(
        runtime: Arc<ShellRuntime>,
        rect: SelectionRect,
        dpi_scale: f32,
        bar_hwnd: isize,
    ) -> Self {
        let scale = dpi_scale.clamp(0.5, 4.0);
        let w_dip = (rect.width() as f32 / scale).max(120.0);
        let h_dip = (rect.height() as f32 / scale).max(80.0);
        let shared = HudSharedState::new(rect, scale);
        let dark = runtime.effective_dark_theme();
        let reduce_tp = runtime.effective_reduce_transparency();

        let init = ShotRecordHudState {
            width_dip: w_dip,
            height_dip: h_dip,
            key_badges: Vec::new(),
            ripples: Vec::new(),
            theme_dark: dark,
            reduce_transparency: reduce_tp,
        };
        let app_spec = AppSpec::new(
            "NanoShot Record HUD",
            (w_dip, h_dip),
            ShotRecordHudState::default,
            hud_host_view,
        );
        let app = App::new(app_spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || init);
        let app_handle = app.handle();

        let hwnd_slot = Arc::new(Mutex::new(0isize));
        let hwnd_slot_cb = Arc::clone(&hwnd_slot);
        let rt_cb = Arc::clone(&runtime);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_cb = Arc::clone(&stop);
        let origin_px = (rect.left, rect.top);
        let size_px = (rect.width().max(1), rect.height().max(1));
        let gen_id = HUD_WINDOW_GEN.fetch_add(1, Ordering::Relaxed);
        let opts = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .always_on_top(true)
            .click_through(true)
            .visible(true)
            .resizable(false)
            .position(origin_px)
            .physical_size(size_px)
            .min_size((0.0, 0.0))
            .windows(|w| {
                w.tool_window(true)
                    .no_activate(true)
                    .composition_topmost(true)
            });

        let win_spec = WindowSpec::from_app(format!("nanoshot_rec_hud_{gen_id}"), app)
            .options(opts)
            .on_created(move |wh| {
                if stop_cb.load(Ordering::Acquire) {
                    wh.close();
                    return;
                }
                if let Some(hwnd) = extract_win32_hwnd(&wh) {
                    rt_cb.register_own_hwnd(hwnd);
                    // True cross-process click-through HUD (`WS_EX_LAYERED | WS_EX_TRANSPARENT |
                    // WS_EX_NOACTIVATE`) so the HUD never intercepts clicks on the recording
                    // control bar or underlying desktop apps.
                    let _ = configure_hud_overlay_window(hwnd);
                    let _ = position_window_px(
                        hwnd,
                        origin_px.0,
                        origin_px.1,
                        size_px.0 as i32,
                        size_px.1 as i32,
                    );
                    unsafe {
                        let _ = SetWindowPos(
                            HWND(hwnd as *mut _),
                            None,
                            origin_px.0,
                            origin_px.1,
                            0,
                            0,
                            SWP_NOSIZE
                                | SWP_NOZORDER
                                | SWP_NOACTIVATE
                                | SWP_SHOWWINDOW
                                | SWP_NOOWNERZORDER,
                        );
                        // Keep the recording control bar strictly above the HUD in Z-order.
                        if bar_hwnd != 0 {
                            let _ = SetWindowPos(
                                HWND(bar_hwnd as *mut _),
                                Some(HWND_TOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                            );
                        }
                    }
                    *hwnd_slot_cb.lock().unwrap_or_else(|e| e.into_inner()) = hwnd;
                }
            });

        let wh = rune::open_window(win_spec);
        spawn_hud_sampler_loop(shared, app_handle.clone(), Arc::clone(&stop));

        Self {
            runtime,
            hwnd: hwnd_slot,
            window_handle: Some(wh),
            app_handle,
            stop,
        }
    }

    pub(crate) fn close(mut self) {
        self.stop.store(true, Ordering::Release);
        self.app_handle.update(|st, _| {
            st.key_badges.clear();
            st.ripples.clear();
        });
        if let Some(wh) = self.window_handle.take() {
            wh.close();
        }
        let hwnd = *self.hwnd.lock().unwrap_or_else(|e| e.into_inner());
        if hwnd != 0 {
            self.runtime.unregister_own_hwnd(hwnd);
        }
    }
}

fn spawn_hud_sampler_loop(
    shared: Arc<HudSharedState>,
    app_handle: AppHandle<ShotRecordHudState>,
    stop: Arc<AtomicBool>,
) {
    let _ = std::thread::Builder::new()
        .name("nanoshot-hud-sampler".into())
        .spawn(move || {
            // Prime key latches so keys pressed before recording do not trigger immediately.
            let _ = poll_vk_state(VK_LBUTTON.0);
            let _ = poll_vk_state(VK_RBUTTON.0);
            for &vk in TRACKED_VKS {
                let _ = poll_vk_state(vk);
            }

            let mut left_held = false;
            let mut right_held = false;
            let mut last_empty = true;
            let mut tick = 0u32;

            while !stop.load(Ordering::Acquire) {
                let (l_down, l_latch) = poll_vk_state(VK_LBUTTON.0);
                if ((l_down && !left_held) || (!left_held && l_latch))
                    && let Some((cx, cy)) = get_cursor_pos_px()
                {
                    shared.on_mouse_click(cx, cy, false);
                }
                left_held = l_down;

                let (r_down, r_latch) = poll_vk_state(VK_RBUTTON.0);
                if ((r_down && !right_held) || (!right_held && r_latch))
                    && let Some((cx, cy)) = get_cursor_pos_px()
                {
                    shared.on_mouse_click(cx, cy, true);
                }
                right_held = r_down;

                for &vk in TRACKED_VKS {
                    let (down, latched) = poll_vk_state(vk);
                    shared.on_key_edge(vk, down, latched);
                }

                tick = tick.wrapping_add(1);
                if tick.is_multiple_of(3) {
                    let (keys, ripples) = shared.snapshot();
                    let is_empty = keys.is_empty() && ripples.is_empty();
                    if !is_empty || !last_empty {
                        last_empty = is_empty;
                        app_handle.update(move |st, _| {
                            st.key_badges = keys;
                            st.ripples = ripples;
                        });
                    }
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        });
}

#[inline]
fn poll_vk_state(vk: u16) -> (bool, bool) {
    let raw = unsafe { GetAsyncKeyState(i32::from(vk)) } as u16;
    ((raw & 0x8000) != 0, (raw & 0x0001) != 0)
}

#[inline]
fn is_vk_down(vk: u16) -> bool {
    (unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000) != 0
}

fn vk_to_keycap_name(vk: u16) -> Option<&'static str> {
    Some(match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x1B => "Esc",
        0x20 => "Space",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2E => "Del",
        0x30 => "0",
        0x31 => "1",
        0x32 => "2",
        0x33 => "3",
        0x34 => "4",
        0x35 => "5",
        0x36 => "6",
        0x37 => "7",
        0x38 => "8",
        0x39 => "9",
        0x41 => "A",
        0x42 => "B",
        0x43 => "C",
        0x44 => "D",
        0x45 => "E",
        0x46 => "F",
        0x47 => "G",
        0x48 => "H",
        0x49 => "I",
        0x4A => "J",
        0x4B => "K",
        0x4C => "L",
        0x4D => "M",
        0x4E => "N",
        0x4F => "O",
        0x50 => "P",
        0x51 => "Q",
        0x52 => "R",
        0x53 => "S",
        0x54 => "T",
        0x55 => "U",
        0x56 => "V",
        0x57 => "W",
        0x58 => "X",
        0x59 => "Y",
        0x5A => "Z",
        0x70 => "F1",
        0x71 => "F2",
        0x72 => "F3",
        0x73 => "F4",
        0x74 => "F5",
        0x75 => "F6",
        0x76 => "F7",
        0x77 => "F8",
        0x78 => "F9",
        0x79 => "F10",
        0x7A => "F11",
        0x7B => "F12",
        _ => return None,
    })
}

fn hud_host_view(state: &ShotRecordHudState, _cx: &mut Cx<ShotRecordHudState>) -> El {
    shot_record_hud_view(state)
}
