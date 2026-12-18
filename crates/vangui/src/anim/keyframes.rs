//! Keyframe animation clips (port of `src/anim/vg_keyframes.vg` and
//! `include/vangui/anim/vg_keyframes.h`).
//!
//! A clip owns named tracks; each track is an ordered list of keyframes with
//! an easing curve. [`anim_clip_update`] advances the playhead and samples
//! every track, [`Context::anim_clip_draw`] shows the keys and the playhead on
//! one row per track, [`Context::anim_clip_editor`] edits them.

use crate::anim::easing::{ease_value, EaseType};
use crate::core::context::Context;
use crate::core::input_types::MouseButton;
use crate::core::style_types::StyleColor;
use crate::core::types::{length_sq, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;

/// One key of a track (`VgKeyframe`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimKeyframe {
    pub time: f32,
    pub value: f32,
    pub ease: EaseType,
}

/// A named track (`VgAnimTrack`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimTrack {
    pub name: String,
    pub keys: Vec<AnimKeyframe>,
    pub value: f32,
}

/// A clip of tracks with a playhead (`VgAnimClip`).
#[derive(Clone, Debug, PartialEq)]
pub struct AnimClip {
    pub name: String,
    pub duration: f32,
    pub time: f32,
    pub speed: f32,
    pub playing: bool,
    pub loop_: bool,
    pub tracks: Vec<AnimTrack>,
}

impl Default for AnimClip {
    fn default() -> Self {
        AnimClip { name: String::new(), duration: 1.0, time: 0.0, speed: 1.0, playing: false, loop_: true, tracks: Vec::new() }
    }
}

fn find_track_mut<'a>(clip: &'a mut AnimClip, name: &str) -> Option<&'a mut AnimTrack> { clip.tracks.iter_mut().find(|t| t.name == name) }

fn sample_track(track: &AnimTrack, time: f32) -> f32 {
    let (Some(first), Some(last)) = (track.keys.first(), track.keys.last()) else { return track.value };
    if time <= first.time { return first.value; }
    if time >= last.time { return last.value; }
    for i in 1..track.keys.len() {
        if time > track.keys[i].time { continue; }
        let (a, b) = (&track.keys[i - 1], &track.keys[i]);
        let span = (b.time - a.time).max(1e-6);
        let u = ((time - a.time) / span).clamp(0.0, 1.0);
        return a.value + (b.value - a.value) * ease_value(a.ease, u);
    }
    last.value
}

/// Inserts (or replaces) a key at `time` and keeps the track sorted.
pub fn anim_clip_add_key(clip: &mut AnimClip, track_name: &str, time: f32, value: f32, ease: EaseType) {
    let duration = clip.duration;
    if find_track_mut(clip, track_name).is_none() {
        clip.tracks.push(AnimTrack { name: track_name.to_string(), keys: Vec::new(), value });
    }
    let track = find_track_mut(clip, track_name).expect("track");
    let t = time.clamp(0.0, duration.max(0.0));
    for key in &mut track.keys {
        if (key.time - t).abs() < 1e-4 {
            key.value = value;
            key.ease = ease;
            return;
        }
    }
    track.keys.push(AnimKeyframe { time: t, value, ease });
    track.keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
}

/// Moves the playhead and samples every track.
pub fn anim_clip_set_time(clip: &mut AnimClip, time: f32) {
    let end = clip.duration.max(0.0);
    clip.time = time.clamp(0.0, end);
    let t = clip.time;
    for track in &mut clip.tracks { track.value = sample_track(track, t); }
}

/// Advances the playhead (wrapping when looping) and samples every track.
pub fn anim_clip_update(clip: &mut AnimClip, dt: f32) {
    if clip.duration <= 0.0 { return; }
    if !clip.playing {
        let t = clip.time;
        anim_clip_set_time(clip, t);
        return;
    }
    clip.time += dt.max(0.0) * clip.speed;
    if clip.loop_ {
        let wrapped = clip.time % clip.duration;
        clip.time = if wrapped < 0.0 { wrapped + clip.duration } else { wrapped };
    } else {
        clip.time = clip.time.clamp(0.0, clip.duration);
        if clip.time >= clip.duration { clip.playing = false; }
    }
    let t = clip.time;
    for track in &mut clip.tracks { track.value = sample_track(track, t); }
}

/// The sampled value of a track (`fallback` when there is none).
pub fn anim_clip_value(clip: &AnimClip, track: &str, fallback: f32) -> f32 {
    clip.tracks.iter().find(|t| t.name == track).map_or(fallback, |t| t.value)
}

/// A non-looping clip that played to its end.
pub fn anim_clip_finished(clip: &AnimClip) -> bool { !clip.loop_ && !clip.playing && clip.time >= clip.duration }

impl Context {
    /// One row per track with keys and the playhead.
    ///
    /// Uses `size = Vec2::new(0.0, 60.0)`; [`anim_clip_draw_with`](Self::anim_clip_draw_with) takes every argument.
    pub fn anim_clip_draw(&mut self, clip: &AnimClip) { self.anim_clip_draw_with(clip, Vec2::new(0.0, 60.0)) }
    /// [`anim_clip_draw`](Self::anim_clip_draw) with every argument.
    ///
    /// One row per track with keys and the playhead.
    pub fn anim_clip_draw_with(&mut self, clip: &AnimClip, mut size: Vec2) {
        let Some(w) = self.current_window_for_items() else { return };
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = 60.0; }
        let origin = self.win(w).cursor;
        let bb = Rect::new(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        self.dummy(size);
        let child_rounding = self.style.child_rounding;
        let font_size = self.style.font_size;
        let c_bg = self.style_color(StyleColor::ChildBg, 1.0);
        let c_text = self.style_color(StyleColor::TextDisabled, 1.0);
        let c_sep = self.style_color(StyleColor::Separator, 1.0);
        let c_key = self.style_color(StyleColor::PlotLines, 1.0);
        let c_head = self.style_color(StyleColor::SliderGrabActive, 1.0);
        let font = self.current_font_index;
        let atlas = &self.font_atlas;
        let dl = &mut self.windows[w.get()].as_deref_mut().expect("stale window index").draw_list;
        dl.add_rect_filled_with(bb.min, bb.max, c_bg, child_rounding, DrawFlags::NONE);
        dl.push_clip_rect(bb);

        let label_w = 72.0f32;
        let left = bb.min.x + label_w;
        let right = bb.max.x - 8.0;
        let width = (right - left).max(1.0);
        let rows = clip.tracks.len().max(1) as f32;
        let row_h = ((bb.height() - 8.0) / rows).max(12.0);
        let duration = clip.duration.max(1e-4);
        for (i, track) in clip.tracks.iter().enumerate() {
            let y = bb.min.y + 4.0 + row_h * (i as f32 + 0.5);
            dl.add_text_font(atlas, font, Vec2::new(bb.min.x + 4.0, y - font_size * 0.5), c_text, track.name.as_bytes(), 0.0);
            dl.add_line(Vec2::new(left, y), Vec2::new(right, y), c_sep);
            for key in &track.keys {
                let x = left + (key.time / duration).clamp(0.0, 1.0) * width;
                dl.add_circle_filled(Vec2::new(x, y), 3.0, c_key);
            }
        }
        let play_x = left + (clip.time / duration).clamp(0.0, 1.0) * width;
        dl.add_line_with(Vec2::new(play_x, bb.min.y + 2.0), Vec2::new(play_x, bb.max.y - 2.0), c_head, 1.5);
        dl.pop_clip_rect();
    }

    /// Interactive editor: drag keys on time/value axes, add/delete,
    /// play/pause. Returns true when the clip changed. The editor state is
    /// keyed by the clip's address, as in C++.
    ///
    /// Uses `size = Vec2::new(0.0, 180.0)`; [`anim_clip_editor_with`](Self::anim_clip_editor_with) takes every argument.
    pub fn anim_clip_editor(&mut self, clip: &mut AnimClip) -> bool { self.anim_clip_editor_with(clip, Vec2::new(0.0, 180.0)) }
    /// [`anim_clip_editor`](Self::anim_clip_editor) with every argument.
    ///
    /// Interactive editor: drag keys on time/value axes, add/delete,
    /// play/pause. Returns true when the clip changed. The editor state is
    /// keyed by the clip's address, as in C++.
    pub fn anim_clip_editor_with(&mut self, clip: &mut AnimClip, mut size: Vec2) -> bool {
        let Some(window) = self.current_window_for_items() else { return false };
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = 180.0; }
        let origin = self.win(window).cursor;
        let area = Rect::new(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        self.dummy(size);
        let child_rounding = self.style.child_rounding;
        let font_size = self.style.font_size;
        let c_bg = self.style_color(StyleColor::ChildBg, 1.0);
        let c_text = self.style_color(StyleColor::TextDisabled, 1.0);
        let c_sep = self.style_color(StyleColor::Separator, 1.0);
        let c_key = self.style_color(StyleColor::PlotLines, 1.0);
        let c_sel = self.style_color(StyleColor::SliderGrabActive, 1.0);
        {
            let dl = &mut self.win_mut(window).draw_list;
            dl.add_rect_filled_with(area.min, area.max, c_bg, child_rounding, DrawFlags::NONE);
            dl.push_clip_rect(area);
        }
        let label_width = 96.0f32;
        let left = area.min.x + label_width;
        let right = area.max.x - 8.0;
        let width = (right - left).max(1.0);
        let duration = clip.duration.max(1e-4);
        let rows = clip.tracks.len().max(1) as f32;
        let row_height = ((area.height() - 8.0) / rows).max(24.0);

        let key = clip as *const AnimClip as usize as u64;
        let frame = self.frame_count;
        let mut edit = {
            let e = self.enh().key_editors.entry(key).or_default();
            e.last_frame = frame;
            *e
        };
        let mouse = self.input.mouse_pos;
        let clicked = self.is_mouse_clicked(MouseButton::Left);
        let right_clicked = self.is_mouse_clicked(MouseButton::Right);
        let mouse_down = self.is_mouse_down(MouseButton::Left);
        let mut changed = false;

        for track_index in 0..clip.tracks.len() {
            let y = area.min.y + 4.0 + row_height * (track_index as f32 + 0.5);
            {
                let name = clip.tracks[track_index].name.clone();
                self.dl_text(crate::core::context::DrawTarget::Window(window), Vec2::new(area.min.x + 4.0, y - font_size * 0.5), c_text,
                             name.as_bytes(), 0.0);
                self.win_mut(window).draw_list.add_line(Vec2::new(left, y), Vec2::new(right, y), c_sep);
            }
            let track = &mut clip.tracks[track_index];
            let (mut low, mut high) = (track.value, track.value);
            if !track.keys.is_empty() {
                low = track.keys[0].value;
                high = low;
                for k in &track.keys {
                    low = low.min(k.value);
                    high = high.max(k.value);
                }
            }
            if high - low < 1e-4 {
                low -= 1.0;
                high += 1.0;
            }

            let mut hit_key = false;
            let mut key_index = 0usize;
            while key_index < track.keys.len() {
                let k = track.keys[key_index];
                let x = left + (k.time / duration).clamp(0.0, 1.0) * width;
                let selected = edit.track == track_index as i32 && edit.key == key_index as i32;
                if area.contains(mouse) && length_sq(mouse - Vec2::new(x, y)) < 64.0 {
                    hit_key = true;
                    if clicked {
                        edit.track = track_index as i32;
                        edit.key = key_index as i32;
                        edit.dragging = true;
                    }
                    if right_clicked {
                        track.keys.remove(key_index);
                        edit.key = -1;
                        edit.dragging = false;
                        changed = true;
                        break;
                    }
                }
                self.windows[window.get()].as_deref_mut().expect("stale window index").draw_list.add_circle_filled(
                    Vec2::new(x, y), if selected { 5.0 } else { 3.5 }, if selected { c_sel } else { c_key });
                key_index += 1;
            }
            if clicked && !hit_key && area.contains(mouse) && mouse.x >= left && mouse.x <= right && mouse.y >= y - row_height * 0.5
                && mouse.y <= y + row_height * 0.5
            {
                edit.track = track_index as i32;
                edit.key = -1;
                edit.dragging = false;
            }

            if edit.dragging && edit.track == track_index as i32 && edit.key >= 0 && (edit.key as usize) < track.keys.len() {
                if !mouse_down {
                    edit.dragging = false;
                    track.keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
                    edit.key = -1;
                } else {
                    let k = &mut track.keys[edit.key as usize];
                    k.time = ((mouse.x - left) / width * duration).clamp(0.0, duration);
                    let top = y - row_height * 0.5;
                    let vertical = ((mouse.y - top) / row_height).clamp(0.0, 1.0);
                    k.value = high - vertical * (high - low);
                    changed = true;
                }
            }
        }

        let play_x = left + (clip.time / duration).clamp(0.0, 1.0) * width;
        {
            let dl = &mut self.win_mut(window).draw_list;
            dl.add_line_with(Vec2::new(play_x, area.min.y + 2.0), Vec2::new(play_x, area.max.y - 2.0), c_sel, 1.5);
            dl.pop_clip_rect();
        }

        if self.button("Play/Pause##anim_editor") {
            clip.playing = !clip.playing;
            changed = true;
        }
        self.same_line();
        if self.button("Add Key##anim_editor") && edit.track >= 0 && (edit.track as usize) < clip.tracks.len() {
            let (name, value) = {
                let t = &clip.tracks[edit.track as usize];
                (t.name.clone(), t.value)
            };
            let time = clip.time;
            anim_clip_add_key(clip, &name, time, value, EaseType::OutCubic);
            changed = true;
        }
        self.same_line();
        if self.button("Delete Key##anim_editor") && edit.track >= 0 && (edit.track as usize) < clip.tracks.len() {
            let track = &mut clip.tracks[edit.track as usize];
            if edit.key >= 0 && (edit.key as usize) < track.keys.len() {
                track.keys.remove(edit.key as usize);
                edit.key = -1;
                changed = true;
            }
        }
        if let Some(e) = self.enh().key_editors.get_mut(&key) { *e = edit; }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_samples_and_loops() {
        let mut clip = AnimClip { duration: 2.0, playing: true, ..Default::default() };
        anim_clip_add_key(&mut clip, "x", 0.0, 0.0, EaseType::Linear);
        anim_clip_add_key(&mut clip, "x", 2.0, 10.0, EaseType::Linear);
        anim_clip_add_key(&mut clip, "x", 1.0, 5.0, EaseType::Linear);
        assert_eq!(clip.tracks[0].keys.len(), 3);
        anim_clip_update(&mut clip, 0.5);
        assert!((anim_clip_value(&clip, "x", -1.0) - 2.5).abs() < 1e-5);
        anim_clip_update(&mut clip, 2.0);
        assert!((clip.time - 0.5).abs() < 1e-5);
        clip.loop_ = false;
        anim_clip_update(&mut clip, 5.0);
        assert!(anim_clip_finished(&clip));
        assert_eq!(anim_clip_value(&clip, "missing", -1.0), -1.0);
    }
}
