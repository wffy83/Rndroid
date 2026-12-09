// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/Letterbox.java
// Copyright (C) 2018 The Android Open Source Project

//! Letterbox's color surfaces and their original UiThread input receivers.

use super::{ActivityRecord, CallbackFailure, LetterboxUiController, Rect};
use crate::window_manager::wms_instance::WindowManagerService;
use binder::SpIBinder;
use native_framework::native_application_abi::SourceLease;
use native_framework::native_framework_input_channel::InputChannel;
use native_framework::native_gesture_detector::{GestureDetector, OnContextClickListener,
    OnDoubleTapListener, OnGestureListener};
use native_framework::native_input_event::InputEventReference;
use native_framework::native_input_event_receiver::{InputEventReceiver, InputEventReceiverCallbacks};
use native_framework::native_input_window_handle::InputWindowHandle;
use native_framework::native_motion_event::MotionEvent;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::sync::{Arc, Mutex, PoisonError, Weak};

const SIDES: [&str; 5] = ["left", "top", "right", "bottom", "fullWindow"];
const BACKGROUND_LAYER: i32 = -20_000;
const INPUT_CONSUMER_TYPE: i32 = 2022;
const INPUT_CONFIG_NOT_FOCUSABLE: i32 = 1 << 2;
const INPUT_CONFIG_SLIPPERY: i32 = 1 << 10;

/// Parameters obtained by the same ActivityRecord's LetterboxUiController during layout.
#[derive(Clone)]
pub(super) struct SurfaceStyle {
    pub color: u32,
    pub wallpaper: bool,
    pub dark_scrim_alpha: f32,
    pub blur_radius: i32,
    pub full_window: bool,
    pub display_id: i32,
    pub parent: Arc<SurfaceControl>,
}

impl SurfaceStyle {
    fn same_surface_properties(&self, other: &Self) -> bool {
        self.color == other.color && self.wallpaper == other.wallpaper
            && self.dark_scrim_alpha == other.dark_scrim_alpha && self.blur_radius == other.blur_radius
            && self.display_id == other.display_id && Arc::ptr_eq(&self.parent, &other.parent)
    }

    fn alpha_and_blur(&self) -> (f32, i32) {
        if self.wallpaper { (self.dark_scrim_alpha, self.blur_radius) } else { (1.0, 0) }
    }
}

#[derive(Default)]
struct LetterboxSide {
    screen_frame: Rect,
    relative_frame: Rect,
    applied_frame: Rect,
    applied_style: Option<SurfaceStyle>,
    surface: Option<Arc<SurfaceControl>>,
    input: Option<InputInterceptor>,
}

impl LetterboxSide {
    fn needs_apply(&self, style: &SurfaceStyle) -> bool {
        self.applied_frame != self.relative_frame || !self.relative_frame.is_empty()
            && !self.applied_style.as_ref().is_some_and(|old| style.same_surface_properties(old))
    }

    fn apply(&mut self, activity: &ActivityRecord, side: usize, style: &SurfaceStyle, tx: &mut Transaction)
        -> Result<(), CallbackFailure> {
        if !self.needs_apply(style) { return Ok(()); }
        let frame = self.relative_frame;
        if frame.is_empty() {
            if let Some(surface) = self.surface.as_ref() { tx.hide(surface)?; }
        } else {
            if self.surface.is_none() {
                let surface = activity.create_letterbox_background_surface(&format!("Letterbox - {}", SIDES[side]))?;
                tx.set_layer(&surface, BACKGROUND_LAYER)?.set_color_space_agnostic(&surface, true)?;
                self.surface = Some(surface);
            }
            let surface = self.surface.as_ref().expect("Letterbox created the background surface");
            let [_, red, green, blue] = style.color.to_be_bytes();
            let rgb = [red, green, blue].map(|channel| f32::from(channel) / 255.0);
            let (alpha, blur) = style.alpha_and_blur();
            tx.set_color(surface, rgb)?.set_position(surface, frame.left as f32, frame.top as f32)?
                .set_window_crop(surface, frame.width(), frame.height())?
                .reparent_nullable(surface, Some(style.parent.as_ref()))?
                .set_alpha(surface, alpha)?.set_background_blur_radius(surface, blur)?.show(surface)?;
        }
        if let (Some(surface), Some(input)) = (self.surface.as_ref(), self.input.as_mut()) {
            input.update_touchable_region(frame, style.display_id);
            tx.set_input_window_info(surface, &input.handle)?;
        }
        self.applied_frame = frame;
        self.applied_style = (!frame.is_empty()).then(|| style.clone());
        Ok(())
    }

    fn remove(&mut self) -> Result<(), CallbackFailure> {
        if let Some(surface) = self.surface.as_ref() {
            let mut transaction = Transaction::new();
            transaction.remove(surface)?;
            transaction.apply();
            self.surface = None;
        }
        if let Some(input) = &mut self.input { input.dispose()?; }
        self.input = None;
        self.applied_frame = Rect::default();
        self.applied_style = None;
        Ok(())
    }
}

struct LetterboxState {
    outer: Rect,
    inner: Rect,
    sides: [LetterboxSide; 5],
    style: SurfaceStyle,
}

pub(in crate::window_manager) struct Letterbox {
    activity: Weak<ActivityRecord>,
    state: Mutex<LetterboxState>,
}

impl Letterbox {
    pub(super) fn new(activity: &Arc<ActivityRecord>, style: SurfaceStyle) -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new(Self { activity: Arc::downgrade(activity), state: Mutex::new(LetterboxState {
            outer: Rect::default(), inner: Rect::default(),
            sides: std::array::from_fn(|_| LetterboxSide::default()),
            style: style.clone(),
        }) });
        for side in if style.full_window { 4..5 } else { 0..4 } {
            let input = InputInterceptor::new(activity, &value, side, style.display_id)?;
            value.state.lock().unwrap_or_else(PoisonError::into_inner).sides[side].input = Some(input);
        }
        Ok(value)
    }

    pub(super) fn layout(&self, outer: Rect, inner: Rect, origin: (i32, i32), style: SurfaceStyle) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.outer = outer;
        state.inner = inner;
        state.style = style;
        let frames = [Rect { right: inner.left, ..outer }, Rect { bottom: inner.top, ..outer },
            Rect { left: inner.right, ..outer }, Rect { top: inner.bottom, ..outer }, outer];
        for (side, frame) in state.sides.iter_mut().zip(frames) {
            side.screen_frame = frame;
            side.relative_frame = frame;
            side.relative_frame.offset(origin.0.wrapping_neg(), origin.1.wrapping_neg());
        }
    }

    pub(super) fn hide(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.outer = Rect::default();
        state.inner = Rect::default();
        for side in &mut state.sides {
            side.screen_frame = Rect::default();
            side.relative_frame = Rect::default();
        }
    }

    pub(super) fn destroy(&self) -> Result<(), CallbackFailure> {
        self.hide();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for side in &mut state.sides { side.remove()?; }
        Ok(())
    }

    pub(super) fn inner_bounds(&self) -> Rect {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).inner
    }

    pub(super) fn bounds(&self) -> (Rect, Rect) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (state.inner, state.outer)
    }

    pub(super) fn insets(&self) -> Rect {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        Rect { left: state.sides[0].screen_frame.width().max(0), top: state.sides[1].screen_frame.height().max(0),
            right: state.sides[2].screen_frame.width().max(0), bottom: state.sides[3].screen_frame.height().max(0) }
    }

    pub(in crate::window_manager) fn not_intersects_or_fully_contains(&self, rect: Rect) -> Result<bool, CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut overlap = false;
        for side in &state.sides[..4] {
            let candidate = side.screen_frame;
            if candidate.is_empty() || !Rect::intersects(candidate, rect) { continue; }
            if candidate.contains(rect) { return Ok(true); }
            overlap = true;
        }
        Ok(!overlap)
    }

    pub(super) fn needs_apply_surface_changes(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let sides = if state.style.full_window { &state.sides[4..] } else { &state.sides[..4] };
        sides.iter().any(|side| side.needs_apply(&state.style))
    }

    pub(super) fn apply_surface_changes(&self, tx: &mut Transaction) -> Result<(), CallbackFailure> {
        let activity = self.activity.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let style = state.style.clone();
        let (borders, full) = state.sides.split_at_mut(4);
        if style.full_window {
            full[0].apply(&activity, 4, &style, tx)?;
            for border in borders { border.remove()?; }
        } else {
            for (index, border) in borders.iter_mut().enumerate() { border.apply(&activity, index, &style, tx)?; }
            full[0].remove()?;
        }
        Ok(())
    }
}

struct InputInterceptor {
    service: Weak<WindowManagerService>,
    token: Option<SpIBinder>,
    channel: Arc<InputChannel>,
    receiver: Arc<InputEventReceiver>,
    _callbacks: Arc<TapEventReceiver>,
    handle: InputWindowHandle,
}

impl InputInterceptor {
    fn new(activity: &Arc<ActivityRecord>, letterbox: &Arc<Letterbox>, side: usize, display: i32)
        -> Result<Self, CallbackFailure> {
        let service = activity.service_for_window_layout()?;
        let input = service.input_manager_for_display_content().map_err(CallbackFailure::new)?;
        let name = format!("Letterbox_{}_{}", SIDES[side], activity.activity_component_for_input_sink()?.flatten_to_short_string());
        let name: Vec<u16> = name.encode_utf16().collect();
        let channel = Arc::new(input.create_input_channel(&name)?);
        let token = channel.token().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result = (|| {
            let ui = crate::native_ui_thread::UiThread::process_shared()
                .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?
                .handler();
            let context = Arc::new(service.context_for_display_content().map_err(CallbackFailure::new)?);
            let projection = context.clone().inflation_context();
            let binding = Arc::new_cyclic(|same| DoubleTapListener { same: same.clone(),
                letterbox: Arc::downgrade(letterbox) });
            let ids = native_framework::native_view::ConstructorResources::framework();
            let detector = unsafe { GestureDetector::new_with_handler(projection.as_ref(),
                &ids.configuration, Some(binding), Some(&ui))? };
            let callbacks = Arc::new_cyclic(|same| TapEventReceiver { same: same.clone(), detector });
            let interface: Arc<dyn InputEventReceiverCallbacks> = callbacks.clone();
            let receiver = unsafe { InputEventReceiver::new(Some(channel.clone()), Some(ui.queue()), &interface)? };
            let mut handle = InputWindowHandle::new_without_application(display);
            handle.name = Some(name);
            handle.token = Some(token.clone());
            handle.layout_params_type = INPUT_CONSUMER_TYPE;
            handle.dispatching_timeout_millis = 5000;
            extern "C" { fn getpid() -> i32; fn getuid() -> u32; }
            handle.owner_pid = unsafe { getpid() };
            handle.owner_uid = unsafe { getuid() as i32 };
            handle.scale_factor = 1.0;
            handle.input_config = INPUT_CONFIG_NOT_FOCUSABLE | INPUT_CONFIG_SLIPPERY;
            Ok(Self { service: Arc::downgrade(&service), token: Some(token.clone()), channel: channel.clone(),
                receiver, _callbacks: callbacks, handle })
        })();
        if result.is_err() {
            let _ = input.remove_input_channel(Some(&token));
            channel.dispose();
        }
        result
    }

    fn update_touchable_region(&mut self, frame: Rect, display_id: i32) {
        self.handle.display_id = display_id;
        if frame.is_empty() { self.handle.token = None; }
        else {
            self.handle.token = self.token.clone();
            self.handle.touchable_region.set_rect(0, 0, frame.width(), frame.height());
        }
    }

    fn dispose(&mut self) -> Result<(), CallbackFailure> {
        if let Some(token) = self.token.as_ref() {
            if let Some(service) = self.service.upgrade() {
                service.input_manager_for_display_content().map_err(CallbackFailure::new)?
                    .remove_input_channel(Some(token))?;
            }
            self.token = None;
            self.receiver.dispose();
            self.channel.dispose();
        }
        Ok(())
    }
}

impl Drop for InputInterceptor {
    fn drop(&mut self) { let _ = self.dispose(); }
}

struct TapEventReceiver {
    same: Weak<Self>,
    detector: Arc<GestureDetector>,
}

impl InputEventReceiverCallbacks for TapEventReceiver {
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        Ok(self.same.upgrade().map(|same| SourceLease::Rust(same)))
    }

    unsafe fn on_input_event(&self, receiver: &Arc<InputEventReceiver>, event: InputEventReference)
        -> Result<(), CallbackFailure> {
        let motion = event.downcast::<MotionEvent>().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let source = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handled = self.detector.on_touch_event(Some(motion), SourceLease::Rust(source))?;
        receiver.finish_input_event(Some(&event), handled)
    }

    unsafe fn on_focus_event(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_pointer_capture_event(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_drag_event(&self, _: bool, _: f32, _: f32) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_touch_mode_changed(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }

    unsafe fn on_batched_input_event_pending(&self, receiver: &Arc<InputEventReceiver>, _: i32)
        -> Result<(), CallbackFailure> {
        receiver.consume_batched_input_events(-1).map(|_| ())
    }
}

struct DoubleTapListener {
    same: Weak<Self>,
    letterbox: Weak<Letterbox>,
}

impl OnGestureListener for DoubleTapListener {
    fn double_tap_listener(&self) -> Option<Arc<dyn OnDoubleTapListener>> {
        self.same.upgrade().map(|listener| listener as Arc<dyn OnDoubleTapListener>)
    }
    fn context_click_listener(&self) -> Option<Arc<dyn OnContextClickListener>> { None }
    unsafe fn on_down(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_show_press(&self, _: Option<&MotionEvent>) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_single_tap_up(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_scroll(&self, _: Option<&MotionEvent>, _: Option<&MotionEvent>, _: f32, _: f32)
        -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_long_press(&self, _: Option<&MotionEvent>) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_fling(&self, _: Option<&MotionEvent>, _: Option<&MotionEvent>, _: f32, _: f32)
        -> Result<bool, CallbackFailure> { Ok(false) }
}

impl OnDoubleTapListener for DoubleTapListener {
    unsafe fn on_single_tap_confirmed(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }
    unsafe fn on_double_tap(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(false) }

    unsafe fn on_double_tap_event(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure> {
        let event = event.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if event.action_masked() != 1 { return Ok(false); }
        let Some(letterbox) = self.letterbox.upgrade() else { return Ok(false); };
        let Some(activity) = letterbox.activity.upgrade() else { return Ok(false); };
        let service = activity.service_for_window_layout()?;
        let lock = service.global_lock_for_animator()?;
        let point = event.point(0)?;
        lock.with_lock(|| {
            let inner = letterbox.inner_bounds();
            LetterboxUiController::handle_horizontal_double_tap(&activity, inner, point.raw_x as i32)?;
            LetterboxUiController::handle_vertical_double_tap(&activity, inner, point.raw_y as i32)
        })?;
        Ok(true)
    }
}
