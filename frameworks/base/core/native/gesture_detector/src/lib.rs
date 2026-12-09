// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/GestureDetector.java
// Copyright (C) 2008 The Android Open Source Project

//! Original GestureDetector state, listener callbacks and GestureHandler.
//! Each accepted message owns its actual detector/enclosing source until retirement.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod touch;
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_handler_runtime_owner::RustMessageDispatcher;
use crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier;
use crate::native_motion_event::MotionEvent;
use crate::native_view_configuration::{ConfigurationContext, ResourceIds, ViewConfiguration};
use std::sync::OnceLock;
use std::{any::Any, ffi::c_void, sync::{Arc, Mutex, Weak}};

#[allow(dead_code)]
struct Timeouts { long_press: i32, tap: i32, double_tap: i32, double_tap_min: i32 }
// Same original GestureDetector class-initializer order. Long-press reads the
// original AppGlobals core-setting once, not afresh on every detector instance.
static TIMEOUTS: OnceLock<Result<Timeouts, CallbackFailure>> = OnceLock::new();
fn timeouts() -> Result<&'static Timeouts, CallbackFailure> {
    TIMEOUTS.get_or_init(|| Ok(Timeouts {
        long_press: ViewConfiguration::long_press_timeout()?,
        tap: ViewConfiguration::tap_timeout(),
        double_tap: ViewConfiguration::double_tap_timeout(),
        double_tap_min: ViewConfiguration::double_tap_min_time(),
    })).as_ref().map_err(Clone::clone)
}

/// Actual native class-interface projections, not an alternate gesture engine.
pub trait OnGestureListener: Send + Sync {
    /// Same object's original instanceof projections; the selected Root
    /// anonymous listener implements neither of these additional interfaces.
    fn double_tap_listener(&self) -> Option<Arc<dyn OnDoubleTapListener>>;
    /// Same actual ContextClick facet, when implemented by that original class.
    fn context_click_listener(&self) -> Option<Arc<dyn OnContextClickListener>>;
    /// Original onDown callback.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_down(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure>;
    /// Original onShowPress callback, including its nullable internal message argument.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_show_press(&self, event: Option<&MotionEvent>) -> Result<(), CallbackFailure>;
    /// Original onSingleTapUp callback.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_single_tap_up(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure>;
    /// Original onScroll callback.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_scroll(&self, first: Option<&MotionEvent>, second: Option<&MotionEvent>,
        distance_x: f32, distance_y: f32) -> Result<bool, CallbackFailure>;
    /// Original onLongPress callback.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_long_press(&self, event: Option<&MotionEvent>) -> Result<(), CallbackFailure>;
    /// Original onFling callback.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_fling(&self, first: Option<&MotionEvent>, second: Option<&MotionEvent>,
        velocity_x: f32, velocity_y: f32) -> Result<bool, CallbackFailure>;
}
/// Original optional double-tap interface.
pub trait OnDoubleTapListener: Send + Sync {
    /// Original onSingleTapConfirmed call from GestureHandler.
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_single_tap_confirmed(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure>;
    /// Original double-tap callback (not invoked at construction).
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_double_tap(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure>;
    /// Original double-tap event callback (not invoked at construction).
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_double_tap_event(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure>;
}
/// Original context-click interface projection, not reached by this constructor.
pub trait OnContextClickListener: Send + Sync {
    /// Original context-click callback (not invoked at construction).
    /// # Safety
    /// Invoke on the original detector/input or GestureHandler owner, retaining the
    /// same concrete listener, enclosing component/code and borrowed events through
    /// callback return and failure release. Construction does not authorize dispatch.
    unsafe fn on_context_click(&self, event: Option<&MotionEvent>) -> Result<bool, CallbackFailure>;
}

#[allow(dead_code)]
#[derive(Default)]
struct Fields {
    touch_slop_square: i32, double_tap_touch_slop_square: i32, double_tap_slop_square: i32,
    ambiguous_gesture_multiplier: f32, minimum_fling_velocity: i32, maximum_fling_velocity: i32,
    still_down: bool, defer_confirm_single_tap: bool, in_long_press: bool, in_context_click: bool,
    always_in_tap_region: bool, always_in_bigger_tap_region: bool, ignore_next_up_event: bool,
    has_recorded_classification: bool, is_double_tapping: bool,
    current_down_event: Option<Arc<MotionEvent>>, current_motion_event: Option<Arc<MotionEvent>>,
    previous_up_event: Option<Arc<MotionEvent>>,
    last_focus_x: f32, last_focus_y: f32, down_focus_x: f32, down_focus_y: f32,
    is_longpress_enabled: bool,
    velocity_tracker: Option<Arc<crate::native_velocity_tracker::VelocityTracker>>,
    double_tap_listener: Option<Arc<dyn OnDoubleTapListener>>,
    context_click_listener: Option<Arc<dyn OnContextClickListener>>,
}

/// The actual original detector allocation, its one GestureHandler and listener.
pub struct GestureDetector {
    handler: OnceLock<Handler>,
    listener: OnceLock<Option<Arc<dyn OnGestureListener>>>,
    verifier: OnceLock<Option<InputEventConsistencyVerifier>>,
    fields: Mutex<Fields>,
}
struct GestureHandler { detector: Weak<GestureDetector> }
impl RustMessageDispatcher for GestureHandler {
    fn class_name(&self) -> &'static str { "android.view.GestureDetector$GestureHandler" }
    unsafe fn handle_message(&self, message: *const c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let detector = self.detector.upgrade().expect("outward GestureHandler retains its detector");
        detector.handle_message(message).map_err(|failure|
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()))
    }
}

impl GestureDetector {
    /// Original non-null Context/no supplied Handler constructor used by Root.
    /// # Safety
    /// Same Context/component remains retained on the original constructor owner.
    pub unsafe fn new<C: ConfigurationContext + ?Sized>(context: &C,
        ids: &ResourceIds, listener: Option<Arc<dyn OnGestureListener>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_with_handler(context, ids, listener, None)
    }

    /// Original GestureDetector(Context, listener, Handler) constructor. The
    /// supplied Handler selects its existing Looper, not its Handler identity.
    /// # Safety
    /// Retain the same Context and listener owners during their virtual getters.
    pub unsafe fn new_with_handler<C: ConfigurationContext + ?Sized>(context: &C,
        ids: &ResourceIds, listener: Option<Arc<dyn OnGestureListener>>,
        supplied: Option<&Handler>) -> Result<Arc<Self>, CallbackFailure> {
        timeouts()?;
        let detector = Arc::new(Self { handler: OnceLock::new(), listener: OnceLock::new(),
            verifier: OnceLock::new(), fields: Mutex::new(Fields::default()) });
        let verifier = if InputEventConsistencyVerifier::is_instrumentation_enabled()? {
            let caller: Arc<dyn Any + Send + Sync> = detector.clone();
            Some(InputEventConsistencyVerifier::new(Arc::downgrade(&caller), 0, None))
        } else { None };
        assert!(detector.verifier.set(verifier).is_ok());
        let binding: Arc<dyn RustMessageDispatcher> = Arc::new(GestureHandler {
            detector: Arc::downgrade(&detector) });
        let handler = match supplied {
            Some(handler) => Handler::from_owned_native_handle(
                crate::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                    handler.queue().into_owned_native_handle(), false, binding)),
            None => match crate::native_handler_runtime_owner::new_current_rust_message_handler(
                false, Some(binding)) {
                Ok(handler) => Handler::from_owned_native_handle(handler),
                Err(failure) => return Err(CallbackFailure::from_owned_handle(failure)),
            },
        };
        assert!(detector.handler.set(handler).is_ok());
        let null_listener = listener.is_none();
        assert!(detector.listener.set(listener).is_ok());
        if let Some(listener) = detector.listener.get().expect("original final listener assigned") {
            let double = listener.double_tap_listener();
            detector.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .double_tap_listener = double;
            let context_click = listener.context_click_listener();
            detector.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .context_click_listener = context_click;
        }
        if null_listener {
            return Err(native_throwable_sdk::null_pointer_message(Some(
                &"OnGestureListener must not be null".to_utf16_vec())));
        }
        detector.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_longpress_enabled = true;
        context.assert_configuration_context("GestureDetector#init")?;
        let configuration = ViewConfiguration::get(context, ids)?;
        let touch = configuration.scaled_touch_slop();
        let double_touch = configuration.scaled_double_tap_touch_slop();
        let double_tap = configuration.scaled_double_tap_slop();
        let mut fields = detector.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.minimum_fling_velocity = configuration.scaled_minimum_fling_velocity();
        fields.maximum_fling_velocity = configuration.scaled_maximum_fling_velocity();
        fields.ambiguous_gesture_multiplier = configuration.scaled_ambiguous_gesture_multiplier();
        fields.touch_slop_square = touch.wrapping_mul(touch);
        fields.double_tap_touch_slop_square = double_touch.wrapping_mul(double_touch);
        fields.double_tap_slop_square = double_tap.wrapping_mul(double_tap);
        drop(fields);
        Ok(detector)
    }

    unsafe fn handle_message(&self, raw: *const c_void) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::from_borrowed(raw);
        let scalars = message.scalars();
        let listener = self.listener.get().expect("original final listener assigned")
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match scalars.what {
            1 => {
                let event = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .current_down_event.clone();
                touch::callback((listener.clone(), event), |(listener, event)| listener.on_show_press(event.as_deref()))
            },
            2 => {
                self.record_gesture_classification(scalars.arg1)?;
                self.handler.get().expect("original GestureHandler assigned").remove_messages(3);
                let event = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.defer_confirm_single_tap = false;
                    fields.in_long_press = true;
                    fields.current_down_event.clone()
                };
                touch::callback((listener.clone(), event), |(listener, event)| listener.on_long_press(event.as_deref()))
            },
            3 => {
                let double = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .double_tap_listener.clone();
                if let Some(double) = double {
                    let still_down = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).still_down;
                    if !still_down {
                        self.record_gesture_classification(1)?;
                        let event = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .current_down_event.clone();
                        let _handled = touch::callback((double, event),
                            |(listener, event)| listener.on_single_tap_confirmed(event.as_deref()))?;
                    } else {
                        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .defer_confirm_single_tap = true;
                    }
                }
                Ok(())
            },
            _ => Err(unpaired("GestureHandler unknown-message Message.toString branch")),
        }
    }
    fn record_gesture_classification(&self, classification: i32) -> Result<(), CallbackFailure> {
        let pair = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.has_recorded_classification || classification == 0 { return Ok(()); }
            match (&fields.current_down_event, &fields.current_motion_event) {
                (Some(down), Some(motion)) => (down.clone(), motion.clone()),
                _ => { fields.has_recorded_classification = true; return Ok(()); },
            }
        };
        let elapsed = (native_handler_runtime::uptime_millis() as i64)
            .wrapping_sub(pair.1.down_time()) as i32;
        let motion = pair.1.point(0)?; let down = pair.0.point(0)?;
        let x = motion.raw_x - down.raw_x; let y = motion.raw_y - down.raw_y;
        let distance = f64::from(x).hypot(f64::from(y)) as f32;
        crate::native_framework_stats_log_gesture_client::touch_gesture_classified(
            "android.view.GestureDetector", classification, elapsed, distance);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_recorded_classification = true;
        Ok(())
    }
}
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
