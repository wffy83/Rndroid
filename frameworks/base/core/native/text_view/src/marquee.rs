// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! TextView's scrolling layout and its original animation callbacks.

use super::{resource_failure, TextView};
use native_application_abi::SourceLease;
use crate::native_choreographer::{Choreographer, FrameCallback};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use crate::native_spannable::TruncateAt;
use crate::native_text_layout::LayoutRead;
use crate::native_view::{ConstructorResources, QueuedActionRoot, QueuedViewAction};
use crate::native_view_configuration::ViewConfiguration;
use std::sync::{Arc, Mutex, Weak};

const MARQUEE: i32 = 4;
const DELAY_MILLIS: i64 = 1200;
const PIXELS_PER_MILLISECOND_PER_DENSITY: f32 = 0.03;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FadeMode {
    Normal,
    ShowEllipsis,
    ShowFade,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Stopped,
    Starting,
    Running,
}

struct Motion {
    status: Status,
    repeats: i32,
    last_animation_millis: i64,
    scroll: f32,
    max_scroll: f32,
    max_fade_scroll: f32,
    ghost_start: f32,
    ghost_offset: f32,
    fade_stop: f32,
}

pub(super) struct Marquee {
    view: Weak<TextView>,
    choreographer: Arc<Choreographer>,
    start_frame: FrameCallback,
    tick_frame: FrameCallback,
    restart_frame: FrameCallback,
    pixels_per_millis: f32,
    motion: Mutex<Motion>,
}

impl Marquee {
    unsafe fn new(view: &TextView) -> Result<Arc<Self>, CallbackFailure> {
        let context = view.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = resources.density().map_err(resource_failure)?;
        let choreographer = Choreographer::get_instance()?;
        Ok(Arc::new_cyclic(|same: &Weak<Self>| {
            let start = same.clone();
            let tick = same.clone();
            let restart = same.clone();
            Self {
                view: view.self_reference.clone(),
                choreographer,
                start_frame: FrameCallback::new(move |frame| {
                    if let Some(marquee) = start.upgrade() {
                        marquee.on_start_frame(frame)?;
                    }
                    Ok(())
                }),
                tick_frame: FrameCallback::new(move |frame| {
                    if let Some(marquee) = tick.upgrade() {
                        marquee.tick(frame)?;
                    }
                    Ok(())
                }),
                restart_frame: FrameCallback::new(move |_| {
                    if let Some(marquee) = restart.upgrade() {
                        marquee.restart()?;
                    }
                    Ok(())
                }),
                pixels_per_millis: PIXELS_PER_MILLISECOND_PER_DENSITY * density,
                motion: Mutex::new(Motion {
                    status: Status::Stopped, repeats: 0, last_animation_millis: 0,
                    scroll: 0.0, max_scroll: 0.0, max_fade_scroll: 0.0,
                    ghost_start: 0.0, ghost_offset: 0.0, fade_stop: 0.0,
                }),
            }
        }))
    }

    fn post(&self, view: &TextView, callback: &FrameCallback, delay: i64) -> Result<(), CallbackFailure> {
        // Queued frames root the actual widget and app code. The three callback
        // closures are inward and hold only a weak link to this Marquee.
        let source = SourceLease::Rust(Arc::new(view.view.reference()?));
        self.choreographer.post_delayed_frame_callback_with_source(callback, delay, &source)
    }

    unsafe fn start(&self, view: &TextView, repeats: i32) -> Result<(), CallbackFailure> {
        if repeats == 0 {
            return self.stop(view);
        }
        let Some(layout) = view.read_fields(|fields| fields.layout.clone()) else { return Ok(()); };
        let width = view.marquee_width()? as f32;
        let line = LayoutRead::new(&layout).with(|layout| layout.line_width(0))?;
        let gap = width / 3.0;
        {
            let mut motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            motion.repeats = repeats;
            motion.status = Status::Starting;
            motion.scroll = 0.0;
            motion.ghost_start = line - width + gap;
            motion.max_scroll = motion.ghost_start + width;
            motion.ghost_offset = line + gap;
            motion.fade_stop = line + width / 6.0;
            motion.max_fade_scroll = motion.ghost_start + line + line;
        }
        view.view.invalidate()?;
        self.post(view, &self.start_frame, 0)
    }

    fn on_start_frame(&self, frame_nanos: i64) -> Result<(), CallbackFailure> {
        {
            let mut motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if motion.status != Status::Starting {
                return Ok(());
            }
            motion.status = Status::Running;
            motion.last_animation_millis = frame_nanos / 1_000_000;
        }
        self.tick(frame_nanos)
    }

    fn tick(&self, frame_nanos: i64) -> Result<(), CallbackFailure> {
        if self.status() != Status::Running {
            return Ok(());
        }
        self.choreographer.remove_frame_callback(&self.tick_frame)?;
        let Some(view) = self.view.upgrade() else { return Ok(()); };
        if !view.marquee_visible_and_selected() {
            return Ok(());
        }
        let at_end = {
            let mut motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = frame_nanos / 1_000_000;
            let elapsed = now.wrapping_sub(motion.last_animation_millis);
            motion.last_animation_millis = now;
            motion.scroll += elapsed as f32 * self.pixels_per_millis;
            if motion.scroll > motion.max_scroll {
                motion.scroll = motion.max_scroll;
                true
            } else {
                false
            }
        };
        if at_end {
            self.post(&view, &self.restart_frame, DELAY_MILLIS)?;
        } else {
            self.post(&view, &self.tick_frame, 0)?;
        }
        view.view.invalidate()
    }

    fn restart(&self) -> Result<(), CallbackFailure> {
        let repeats = {
            let motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if motion.status != Status::Running {
                return Ok(());
            }
            if motion.repeats < 0 { motion.repeats } else { motion.repeats - 1 }
        };
        let Some(view) = self.view.upgrade() else { return Ok(()); };
        // This callback is admitted on the same TextView Choreographer.
        unsafe { self.start(&view, repeats) }
    }

    fn stop(&self, view: &TextView) -> Result<(), CallbackFailure> {
        {
            let mut motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            motion.status = Status::Stopped;
            motion.scroll = 0.0;
        }
        let start = self.choreographer.remove_frame_callback(&self.start_frame);
        let restart = self.choreographer.remove_frame_callback(&self.restart_frame);
        let tick = self.choreographer.remove_frame_callback(&self.tick_frame);
        start.and(restart).and(tick).and(view.view.invalidate())
    }

    fn status(&self) -> Status {
        self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status
    }

    pub(super) fn drawing_offsets(&self) -> (f32, Option<f32>) {
        let motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if motion.status != Status::Running {
            return (0.0, None);
        }
        let ghost = (motion.scroll > motion.ghost_start).then_some(motion.ghost_offset);
        (motion.scroll, ghost)
    }

    fn fade_distances(&self) -> Option<[f32; 2]> {
        let motion = self.motion.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (motion.status != Status::Stopped).then(|| [
            if motion.scroll <= motion.fade_stop { motion.scroll } else { 0.0 },
            (motion.max_fade_scroll - motion.scroll).abs(),
        ])
    }
}

struct RequestLayout {
    token: CallbackToken,
    view: Weak<TextView>,
}

impl QueuedViewAction for RequestLayout {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure> {
        self.view.upgrade().map(|view| {
            let source = view.view.reference()?.callback_source();
            Ok(QueuedActionRoot::with_callback_source(view, source))
        }).transpose()
    }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        self.view.upgrade().map_or(Ok(()), |view| view.view.request_layout())
    }
}

impl TextView {
    pub(super) unsafe fn configure_marquee(&self) -> Result<(), CallbackFailure> {
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ids = ConstructorResources::framework();
        let configuration = ViewConfiguration::get(context.as_ref(), &ids.configuration)?;
        let fade = configuration.is_fading_marquee_enabled();
        self.view.set_horizontal_fading_edge_enabled(fade)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).marquee_fade_mode =
            if fade { FadeMode::Normal } else { FadeMode::ShowEllipsis };
        self.set_ellipsize(Some(TruncateAt::Marquee))
    }

    pub(super) fn marquee_width(&self) -> Result<i32, CallbackFailure> {
        let [left, _, right, _] = self.compound_padding()?;
        Ok(self.view.width().wrapping_sub(left).wrapping_sub(right))
    }

    fn marquee_visible_and_selected(&self) -> bool {
        self.view.is_aggregated_visible() && (self.view.is_focused() || self.view.is_selected())
    }

    pub(super) unsafe fn compress_marquee_text(&self, width: i32) -> Result<bool, CallbackFailure> {
        if width <= 0 || self.view.is_hardware_accelerated() {
            return Ok(false);
        }
        let (layout, user_scale) = self.read_fields(|fields| (fields.layout.clone(), fields.user_text_scale_x));
        let Some(layout) = layout.filter(|_| !user_scale) else { return Ok(false); };
        if layout.line_count()? != 1 {
            return Ok(false);
        }
        let paint = self.text_paint();
        let scale = {
            let paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            crate::native_graphics_paint::text_scale_x(paint.paint.as_borrowed_native_handle())
        };
        if scale != 1.0 {
            return Ok(false);
        }
        let line = LayoutRead::new(&layout).with(|layout| layout.line_width(0))?;
        let overflow = (line + 1.0 - width as f32) / width as f32;
        if !(overflow > 0.0 && overflow <= 0.07) {
            return Ok(false);
        }
        paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .paint.set_text_scale_x(1.0 - overflow - 0.005);
        let action = Arc::new(RequestLayout { token: CallbackToken::new(), view: self.self_reference.clone() });
        self.view.reference()?.post_queued_action(action, 0)?;
        Ok(true)
    }

    pub(super) unsafe fn restart_marquee_if_needed(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.restart_marquee || fields.ellipsize != Some(MARQUEE) {
                return Ok(());
            }
            fields.restart_marquee = false;
        }
        self.start_stop_marquee(true)
    }

    pub(super) unsafe fn start_stop_marquee(&self, start: bool) -> Result<(), CallbackFailure> {
        if self.read_fields(|fields| fields.ellipsize) != Some(MARQUEE) {
            return Ok(());
        }
        if !start {
            return self.stop_marquee();
        }
        if self.key_listener().is_some() || self.compress_marquee_text(self.marquee_width()?)? {
            return Ok(());
        }
        let (marquee, layout, repeats) = self.read_fields(|fields| {
            (fields.marquee.clone(), fields.layout.clone(), fields.marquee_repeat_limit)
        });
        if !self.marquee_visible_and_selected()
            || marquee.as_ref().is_some_and(|marquee| marquee.status() != Status::Stopped) {
            return Ok(());
        }
        let Some(layout) = layout else { return Ok(()); };
        if layout.line_count()? != 1 || !self.can_marquee()? {
            return Ok(());
        }
        if self.read_fields(|fields| fields.marquee_fade_mode) == FadeMode::ShowEllipsis {
            self.swap_marquee_layout(FadeMode::ShowFade)?;
        }
        let marquee = match marquee {
            Some(marquee) => marquee,
            None => {
                let marquee = Marquee::new(self)?;
                self.replace_field(|fields| fields.marquee.replace(marquee.clone()));
                marquee
            },
        };
        if let Err(failure) = marquee.start(self, repeats) {
            let _ = self.stop_marquee();
            return Err(failure);
        }
        Ok(())
    }

    pub(super) unsafe fn can_marquee(&self) -> Result<bool, CallbackFailure> {
        let width = self.marquee_width()?;
        if width <= 0 {
            return Ok(false);
        }
        let (layout, saved) = self.read_fields(|fields| {
            (fields.layout.clone(), fields.saved_marquee_mode_layout.clone())
        });
        for layout in [layout, saved].into_iter().flatten() {
            if LayoutRead::new(&layout).with(|layout| layout.line_width(0))? > width as f32 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) unsafe fn stop_marquee(&self) -> Result<(), CallbackFailure> {
        let (marquee, mode) = self.read_fields(|fields| (fields.marquee.clone(), fields.marquee_fade_mode));
        if let Some(marquee) = marquee.filter(|marquee| marquee.status() != Status::Stopped) {
            marquee.stop(self)?;
        }
        if mode == FadeMode::ShowFade {
            self.swap_marquee_layout(FadeMode::ShowEllipsis)?;
        }
        Ok(())
    }

    unsafe fn swap_marquee_layout(&self, mode: FadeMode) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = &mut *fields;
            std::mem::swap(&mut fields.layout, &mut fields.saved_marquee_mode_layout);
            fields.marquee_fade_mode = mode;
        }
        self.view.set_horizontal_fading_edge_enabled(mode == FadeMode::ShowFade)?;
        self.view.request_layout()?;
        self.view.invalidate()
    }

    pub(super) fn marquee_fade_enabled(&self) -> bool {
        self.read_fields(|fields| {
            fields.ellipsize == Some(MARQUEE) && fields.marquee_fade_mode != FadeMode::ShowEllipsis
        })
    }

    pub(super) unsafe fn marquee_fade_distances(&self) -> Result<Option<[f32; 2]>, CallbackFailure> {
        let (layout, marquee) = self.read_fields(|fields| (fields.layout.clone(), fields.marquee.clone()));
        if self.marquee_fade_enabled() {
            if let Some(distances) = marquee.and_then(|marquee| marquee.fade_distances()) {
                return Ok(Some(distances));
            }
        }
        let Some(layout) = layout else { return Ok(None); };
        if layout.line_count()? != 1 {
            return Ok(None);
        }
        let scroll_left = self.view.scroll()[0] as f32;
        let scroll_right = scroll_left + self.marquee_width()? as f32;
        LayoutRead::new(&layout).with(|layout| {
            let left = layout.line_left(0)?;
            let right = layout.line_right(0)?;
            Ok(Some([(scroll_left - left).max(0.0), (right - scroll_right).max(0.0)]))
        })
    }
}
