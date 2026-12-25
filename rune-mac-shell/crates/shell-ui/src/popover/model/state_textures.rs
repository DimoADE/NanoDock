use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use rune::Pixels;

use crate::state::load_straight_rgba;
use crate::tokens::{DOWNLOADS_STACK_MAX_ITEMS, WINDOW_FAN_MAX_CARDS};

use super::PopoverActiveRuntime;
use super::content::{PopoverAction, PopoverContent, RgbaImage};
use super::state::PopoverState;

/// Cached texture entry storing `(width, height, content_hash)` alongside the uploaded [`Pixels`]
/// handle so repeated refreshes skip redundant `rgba.clone()` and GPU texture uploads.
pub(crate) type CachedTextureSig = (u32, u32, u64);

/// Fast O(1) deterministic content fingerprint for an [`RgbaImage`].
///
/// Small icons (`<= 1024` bytes) are hashed in full; larger thumbnails/images hash `(width, height,
/// len)` plus the first 256 bytes, 32 evenly strided 16-byte interior slices, and the last 256
/// bytes (~1 KB max) in 8-byte words so texture sync takes microseconds instead of scanning
/// multi-megabyte buffers byte-by-byte.
pub(crate) fn rgba_image_sig(img: &RgbaImage) -> CachedTextureSig {
    const FULL_HASH_MAX_BYTES: usize = 1024;
    const EDGE_SAMPLE_BYTES: usize = 256;
    const STRIDE_SAMPLES: usize = 32;
    const STRIDE_CHUNK_BYTES: usize = 16;

    let mut hasher = Fnv1a64::new();
    img.width.hash(&mut hasher);
    img.height.hash(&mut hasher);
    let bytes = img.rgba.as_slice();
    bytes.len().hash(&mut hasher);
    if bytes.len() <= FULL_HASH_MAX_BYTES {
        hasher.write_words(bytes);
    } else {
        hasher.write_words(&bytes[..EDGE_SAMPLE_BYTES]);
        let mid_start = EDGE_SAMPLE_BYTES;
        let mid_end = bytes.len() - EDGE_SAMPLE_BYTES;
        let mid_span = mid_end.saturating_sub(mid_start);
        if mid_span >= STRIDE_CHUNK_BYTES {
            let step = (mid_span - STRIDE_CHUNK_BYTES) / STRIDE_SAMPLES.max(1);
            for i in 0..STRIDE_SAMPLES {
                let off = mid_start + (i * step).min(mid_span - STRIDE_CHUNK_BYTES);
                hasher.write_words(&bytes[off..off + STRIDE_CHUNK_BYTES]);
            }
        } else {
            hasher.write_words(&bytes[mid_start..mid_end]);
        }
        hasher.write_words(&bytes[mid_end..]);
    }
    (img.width, img.height, hasher.finish())
}

struct Fnv1a64(u64);

impl Fnv1a64 {
    #[inline]
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }

    #[inline]
    fn write_words(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for &chunk in chunks {
            h ^= u64::from_le_bytes(chunk);
            h = h.wrapping_mul(0x100000001b3);
        }
        for &b in remainder {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        self.0 = h;
    }
}

impl Hasher for Fnv1a64 {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.write_words(bytes);
    }
}

impl PopoverState {
    /// Releases all GPU texture handles (`window_fan_*`, `downloads_stack_*`, `notification_icons`,
    /// `photo_cache`, `gallery_drag_tree`) and large cached preview trees without altering
    /// `self.content` variant identity.
    pub fn clear_cached_textures(&mut self) {
        self.active_runtime.clear_cached_textures();
        self.tray_overflow_icons.clear();
        self.tray_overflow_icon_sigs.clear();
        if let PopoverContent::WidgetGallery(gal) = &mut self.content {
            gal.preview_cache.clear();
            gal.active_drag = None;
        }
    }

    /// Releases cached textures and resets `self.content` to a lightweight empty default when the
    /// popover is closed, freeing large backing payloads between show cycles.
    pub fn clear_hidden_content(&mut self) {
        self.clear_cached_textures();
        if !self.is_open {
            self.content = PopoverContent::default();
            self.active_runtime = PopoverActiveRuntime::None;
        }
    }

    pub(crate) fn sync_window_fan_textures(&mut self) {
        let (PopoverContent::WindowFan { windows, .. }, PopoverActiveRuntime::WindowFan(rt)) =
            (&self.content, &mut self.active_runtime)
        else {
            if let PopoverActiveRuntime::WindowFan(rt) = &mut self.active_runtime {
                rt.clear_textures();
            }
            return;
        };
        let visible = &windows[..windows.len().min(WINDOW_FAN_MAX_CARDS)];
        let live_hwnds: HashSet<isize> = visible.iter().map(|c| c.hwnd).collect();
        rt.thumbs.retain(|hwnd, _| live_hwnds.contains(hwnd));
        rt.thumb_sigs.retain(|hwnd, _| live_hwnds.contains(hwnd));
        rt.icons.retain(|hwnd, _| live_hwnds.contains(hwnd));
        rt.icon_sigs.retain(|hwnd, _| live_hwnds.contains(hwnd));

        for card in visible {
            if let Some(ref thumb) = card.thumbnail
                && thumb.is_valid()
            {
                let sig = rgba_image_sig(thumb);
                if rt.thumb_sigs.get(&card.hwnd) != Some(&sig)
                    || !rt.thumbs.contains_key(&card.hwnd)
                {
                    let px = rt.thumbs.entry(card.hwnd).or_default();
                    px.set(thumb.width, thumb.height, thumb.rgba.clone());
                    rt.thumb_sigs.insert(card.hwnd, sig);
                }
            } else {
                rt.thumbs.remove(&card.hwnd);
                rt.thumb_sigs.remove(&card.hwnd);
            }

            if let Some(ref icon_img) = card.app_icon
                && icon_img.is_valid()
            {
                let sig = rgba_image_sig(icon_img);
                if rt.icon_sigs.get(&card.hwnd) != Some(&sig)
                    || !rt.icons.contains_key(&card.hwnd)
                {
                    let px = rt.icons.entry(card.hwnd).or_default();
                    let _ = load_straight_rgba(
                        px,
                        icon_img.width,
                        icon_img.height,
                        icon_img.rgba.clone(),
                    );
                    rt.icon_sigs.insert(card.hwnd, sig);
                }
            } else {
                rt.icons.remove(&card.hwnd);
                rt.icon_sigs.remove(&card.hwnd);
            }
        }
    }

    /// Registers an optional callback invoked with `(hwnd, is_minimized)` when a card's top-right
    /// Maximize button inside [`PopoverContent::WindowFan`] is clicked.
    pub fn set_on_window_fan_maximize(
        &mut self,
        cb: Option<super::super::window_fan::WindowFanSelectCallback>,
    ) {
        self.on_window_fan_maximize = cb;
    }

    /// Registers an optional callback invoked with `(hwnd)` when a card's top-right Close button
    /// inside [`PopoverContent::WindowFan`] is clicked.
    pub fn set_on_window_fan_close(
        &mut self,
        cb: Option<super::super::window_fan::WindowFanCloseCallback>,
    ) {
        self.on_window_fan_close = cb;
    }

    pub(crate) fn emit_window_fan_maximize(&self, hwnd: isize, is_minimized: bool) {
        if let Some(cb) = &self.on_window_fan_maximize {
            cb(hwnd, is_minimized);
        } else {
            let id = format!(
                "{}{hwnd}:{}",
                super::super::window_fan::WINDOW_FAN_MAXIMIZE_PREFIX,
                u8::from(is_minimized)
            );
            self.callbacks.emit_action(PopoverAction::MenuAction(id));
        }
        self.callbacks.emit_action(PopoverAction::Dismiss);
    }

    pub(crate) fn emit_window_fan_close(&mut self, hwnd: isize) {
        let remaining = self.remove_window_fan_card(hwnd);
        if let Some(cb) = &self.on_window_fan_close {
            cb(hwnd);
        } else {
            let id = format!("{}{hwnd}", super::super::window_fan::WINDOW_FAN_CLOSE_PREFIX);
            self.callbacks.emit_action(PopoverAction::MenuAction(id));
        }
        if remaining == 0 {
            self.callbacks.emit_action(PopoverAction::Dismiss);
        }
    }

    /// Removes a closed window card from the active [`PopoverContent::WindowFan`] in place and
    /// returns the number of remaining visible cards.
    pub fn remove_window_fan_card(&mut self, hwnd: isize) -> usize {
        let remaining = {
            let PopoverContent::WindowFan {
                ref mut windows, ..
            } = self.content
            else {
                return 0;
            };
            let removed_pos = windows.iter().position(|c| c.hwnd == hwnd);
            if let Some(pos) = removed_pos {
                windows.remove(pos);
            }
            if let PopoverActiveRuntime::WindowFan(rt) = &mut self.active_runtime {
                if let Some(pos) = removed_pos
                    && pos < rt.lifts.len()
                {
                    rt.lifts.remove(pos);
                }
                rt.thumbs.remove(&hwnd);
                rt.thumb_sigs.remove(&hwnd);
                rt.icons.remove(&hwnd);
                rt.icon_sigs.remove(&hwnd);
                rt.hovered = None;
                rt.top = None;
            }
            windows.len()
        };
        if let Some(cb) = &self.on_window_fan_preview {
            cb(None);
        }
        remaining
    }

    pub(crate) fn sync_downloads_stack_icons(&mut self) {
        let (
            PopoverContent::DownloadsStack { items, .. },
            PopoverActiveRuntime::DownloadsStack(rt),
        ) = (&self.content, &mut self.active_runtime)
        else {
            if let PopoverActiveRuntime::DownloadsStack(rt) = &mut self.active_runtime {
                rt.clear_textures();
            }
            return;
        };
        let visible = &items[..items.len().min(DOWNLOADS_STACK_MAX_ITEMS)];
        let mut live_paths: HashSet<&str> = HashSet::with_capacity(visible.len());
        for item in visible {
            if item.icon.as_ref().is_some_and(RgbaImage::is_valid) {
                live_paths.insert(item.full_path.as_str());
            }
        }
        rt.icons.retain(|k, _| live_paths.contains(k.as_str()));
        rt.icon_sigs.retain(|k, _| live_paths.contains(k.as_str()));

        for item in visible {
            let Some(ref img) = item.icon else {
                continue;
            };
            if !img.is_valid() {
                continue;
            }
            let sig = rgba_image_sig(img);
            if rt.icon_sigs.get(&item.full_path) == Some(&sig)
                && rt.icons.contains_key(&item.full_path)
            {
                continue;
            }
            let px = rt.icons.entry(item.full_path.clone()).or_default();
            if load_straight_rgba(px, img.width, img.height, img.rgba.clone()) {
                rt.icon_sigs.insert(item.full_path.clone(), sig);
            } else {
                rt.icons.remove(&item.full_path);
                rt.icon_sigs.remove(&item.full_path);
            }
        }
    }

    pub(crate) fn sync_tray_overflow_icons(&mut self) {
        let PopoverContent::TrayOverflow { ref items, .. } = self.content else {
            self.tray_overflow_icons.clear();
            self.tray_overflow_icon_sigs.clear();
            return;
        };
        let mut live_ids: HashSet<&str> = HashSet::with_capacity(items.len());
        for item in items {
            if !item.is_blank_frame && item.icon.as_ref().is_some_and(RgbaImage::is_valid) {
                live_ids.insert(item.id.as_str());
            }
        }
        self.tray_overflow_icons
            .retain(|k, _| live_ids.contains(k.as_str()));
        self.tray_overflow_icon_sigs
            .retain(|k, _| live_ids.contains(k.as_str()));

        for item in items {
            if item.is_blank_frame {
                continue;
            }
            let Some(ref img) = item.icon else {
                continue;
            };
            if !img.is_valid() {
                continue;
            }
            let sig = rgba_image_sig(img);
            if self.tray_overflow_icon_sigs.get(&item.id) == Some(&sig)
                && self.tray_overflow_icons.contains_key(&item.id)
            {
                continue;
            }
            let px = self
                .tray_overflow_icons
                .entry(item.id.clone())
                .or_default();
            if load_straight_rgba(px, img.width, img.height, img.rgba.clone()) {
                self.tray_overflow_icon_sigs.insert(item.id.clone(), sig);
            } else {
                self.tray_overflow_icons.remove(&item.id);
                self.tray_overflow_icon_sigs.remove(&item.id);
            }
        }
    }

    pub(crate) fn sync_notification_icons(&mut self) {
        let (
            PopoverContent::NotificationCenter(nc),
            PopoverActiveRuntime::NotificationCenter(rt),
        ) = (&self.content, &mut self.active_runtime)
        else {
            if let PopoverActiveRuntime::NotificationCenter(rt) = &mut self.active_runtime {
                rt.icons.clear();
            }
            return;
        };
        let mut live_keys: HashSet<&str> = HashSet::new();
        for item in &nc.items {
            if !item.icon_key.is_empty() && item.icon.as_ref().is_some_and(RgbaImage::is_valid) {
                live_keys.insert(item.icon_key.as_str());
            }
        }
        rt.icons.retain(|k, _| live_keys.contains(k.as_str()));

        for item in &nc.items {
            if item.icon_key.is_empty() {
                continue;
            }
            if let Some(ref img) = item.icon
                && img.is_valid()
                && !rt.icons.contains_key(&item.icon_key)
            {
                let px = Pixels::new();
                if load_straight_rgba(&px, img.width, img.height, img.rgba.clone()) {
                    rt.icons.insert(item.icon_key.clone(), px);
                }
            }
        }
    }

    pub(crate) fn sync_sheet_live_handles(&self) {
        let progress = self.sheet_anim.pos.clamp(0.0, 1.0);
        let reduce_motion =
            crate::motion::ShellMotionProfile::from_config(&self.motion_config, self.reduce_motion)
                .reduce_motion;
        let (_, card_h) = super::super::layout::compute_popover_size_dip(&self.content);
        let [ox, oy, ow, oh] = self.sheet_origin_rect_dip;
        let remaining = if reduce_motion { 0.0 } else { 1.0 - progress };
        let dx = (ox + ow * 0.5 - crate::tokens::CONTROL_CENTER_WIDTH_DIP * 0.5) * remaining;
        let dy = (oy + oh * 0.5 - card_h * 0.5) * remaining + self.sheet_push_up_dy.min(0.0) * 0.65;
        let zoom = 1.0 - 0.48 * remaining;
        let raw_opacity = ((progress - 0.15) / 0.7).clamp(0.0, 1.0);
        let sheet_opacity = if raw_opacity >= 0.99 { 1.0 } else { raw_opacity };
        let bento_opacity = (1.0 - progress / 0.45).max(0.0);
        let bento_scale = if reduce_motion {
            1.0
        } else {
            1.0 - progress * 0.12
        };

        self.sheet_live_offset.snap([dx, dy]);
        self.sheet_live_scale.snap(zoom);
        self.sheet_live_opacity.snap(sheet_opacity);
        self.bento_live_opacity.snap(bento_opacity);
        self.bento_live_scale.snap(bento_scale);
    }
}
