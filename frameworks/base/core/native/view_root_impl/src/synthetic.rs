// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyntheticInputStage's original member-construction prefix and the empty
//! Joystick state cancellation reached by Root detach/focus loss. Constructing
//! these classes does not authorize or fabricate future motion/key processing.
use super::*;
use crate::native_gesture_detector::{GestureDetector, OnGestureListener,
    OnDoubleTapListener, OnContextClickListener};
use crate::native_handler_runtime_owner::RustMessageDispatcher;
use crate::native_motion_event::MotionEvent;
use std::collections::BTreeMap;

#[allow(dead_code)]
struct TrackballAxis {
    position: f32, acceleration: f32, last_move_time: i64,
    step: i32, direction: i32, non_accel_movement: i32,
}
impl Default for TrackballAxis {
    fn default() -> Self { Self { position: 0.0, acceleration: 1.0, last_move_time: 0,
        step: 0, direction: 0, non_accel_movement: 0 } }
}
#[allow(dead_code)]
struct Trackball { x: TrackballAxis, y: TrackballAxis, last_time: i64 }
struct Keyboard;

pub(super) struct SyntheticMembers {
    #[allow(dead_code)] trackball: Trackball,
    joystick: Arc<Joystick>,
    #[allow(dead_code)] touch_navigation: Arc<TouchNavigation>,
    #[allow(dead_code)] keyboard: Keyboard,
}
impl SyntheticMembers {
    pub(super) unsafe fn new(root: &Arc<ViewRootImpl>) -> Result<Self, CallbackFailure> {
        // Original field-initializer order, including real Handler constructors.
        let trackball = Trackball { x: TrackballAxis::default(),
            y: TrackballAxis::default(), last_time: 0 };
        let joystick = Joystick::new(root)?;
        let touch_navigation = TouchNavigation::new(root)?;
        let keyboard = Keyboard;
        Ok(Self { trackball, joystick, touch_navigation, keyboard })
    }
    pub(super) unsafe fn on_window_focus_changed(&self, focus: bool) -> Result<(), CallbackFailure> {
        if !focus { self.joystick.cancel()?; }
        Ok(())
    }
    pub(super) unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        self.joystick.cancel()
    }
}

struct Joystick {
    #[allow(dead_code)] root: Weak<ViewRootImpl>,
    handler: OnceCell<Handler>,
    // These are the original JoystickAxesState arrays, not InputStage queues.
    axes: Mutex<([i32; 2], [i32; 2])>,
    device_key_events: Mutex<BTreeMap<i32, Option<Arc<crate::native_key_event::KeyEvent>>>>,
}
struct JoystickDispatcher { joystick: Weak<Joystick> }
impl RustMessageDispatcher for JoystickDispatcher {
    fn class_name(&self) -> &'static str { "android.view.ViewRootImpl$SyntheticJoystickHandler" }
    unsafe fn handle_message(&self, raw: *const c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let joystick = self.joystick.upgrade().expect("queued Handler retains its actual enclosing Root");
        joystick.handle_message(raw).map_err(|failure|
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()))
    }
}
impl Joystick {
    unsafe fn new(root: &Arc<ViewRootImpl>) -> Result<Arc<Self>, CallbackFailure> {
        let joystick = Arc::new(Self { root: Arc::downgrade(root), handler: OnceCell::new(),
            axes: Mutex::new(([0; 2], [0; 2])), device_key_events: Mutex::new(BTreeMap::new()) });
        let dispatcher: Arc<dyn RustMessageDispatcher> = Arc::new(JoystickDispatcher {
            joystick: Arc::downgrade(&joystick) });
        let handler = current_handler(true, Some(dispatcher))?;
        assert!(joystick.handler.set(handler).is_ok());
        Ok(joystick)
    }
    unsafe fn cancel(&self) -> Result<(), CallbackFailure> {
        let handler = self.handler.get().expect("original Joystick Handler assigned");
        handler.remove_messages(1);
        handler.remove_messages(2);
        let mut index = 0;
        loop {
            let event = {
                let events = self.device_key_events.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= events.len() { break; }
                events.values().nth(index).expect("same live SparseArray index").clone()
            };
            if event.is_some() {
                // No event producer is part of this constructor batch. A later
                // non-empty cancellation needs the original KeyEvent copy/enqueue,
                // not a successful drop of an active synthesized key.
                return Err(unpaired_synthetic("Joystick non-empty cancellation KeyEvent.changeTimeRepeat"));
            }
            index += 1;
        }
        let retired = std::mem::take(&mut *self.device_key_events.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
        *self.axes.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ([0; 2], [0; 2]);
        Ok(())
    }
    unsafe fn handle_message(&self, raw: *const c_void) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::from_borrowed(raw);
        match message.scalars().what {
            1 | 2 => {
                let root = self.root.upgrade().expect("queued repeat retains this actual Root");
                if root.attach_info.get().expect("original AttachInfo assigned")
                    .has_window_focus.load(Ordering::Relaxed) {
                    Err(unpaired_synthetic("Joystick focused key-repeat event body"))
                } else { Ok(()) }
            },
            _ => Ok(()), // Original switch has no default operation.
        }
    }
}

#[allow(dead_code)]
struct TouchFields { current_device_id: i32, current_source: i32, pending_key_meta_state: i32 }
struct TouchNavigation {
    #[allow(dead_code)] root: Weak<ViewRootImpl>,
    #[allow(dead_code)] handler: Handler,
    #[allow(dead_code)] fields: Mutex<TouchFields>,
    detector: OnceCell<Arc<GestureDetector>>,
}
struct TouchNavigationDispatcher;
impl RustMessageDispatcher for TouchNavigationDispatcher {
    fn class_name(&self) -> &'static str { "android.view.ViewRootImpl$SyntheticTouchNavigationHandler" }
    unsafe fn handle_message(&self, _: *const c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        // This class inherits the original empty Handler.handleMessage. Its
        // actual class identity is still required by Message/queue diagnostics.
        Ok(())
    }
}
impl TouchNavigation {
    unsafe fn new(root: &Arc<ViewRootImpl>) -> Result<Arc<Self>, CallbackFailure> {
        // Handler(true) super constructor precedes this class's field initializers.
        let handler = current_handler(true, Some(Arc::new(TouchNavigationDispatcher)))?;
        let navigation = Arc::new(Self { root: Arc::downgrade(root), handler,
            fields: Mutex::new(TouchFields { current_device_id: -1,
                current_source: 0, pending_key_meta_state: 0 }), detector: OnceCell::new() });
        let listener: Arc<dyn OnGestureListener> = Arc::new(TouchNavigationListener {
            navigation: Arc::downgrade(&navigation) });
        let resources = crate::native_view::ConstructorResources::framework();
        let detector = GestureDetector::new(root.context.as_ref(), &resources.configuration, Some(listener))?;
        assert!(navigation.detector.set(detector).is_ok());
        Ok(navigation)
    }
}
struct TouchNavigationListener {
    #[allow(dead_code)] navigation: Weak<TouchNavigation>,
}
impl OnGestureListener for TouchNavigationListener {
    fn double_tap_listener(&self) -> Option<Arc<dyn OnDoubleTapListener>> { None }
    fn context_click_listener(&self) -> Option<Arc<dyn OnContextClickListener>> { None }
    unsafe fn on_down(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> { Ok(true) }
    unsafe fn on_show_press(&self, _: Option<&MotionEvent>) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_single_tap_up(&self, _: Option<&MotionEvent>) -> Result<bool, CallbackFailure> {
        Err(unpaired_synthetic("TouchNavigation tap dispatchEvent"))
    }
    unsafe fn on_scroll(&self, _: Option<&MotionEvent>, _: Option<&MotionEvent>,
        _: f32, _: f32) -> Result<bool, CallbackFailure> { Ok(true) }
    unsafe fn on_long_press(&self, _: Option<&MotionEvent>) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_fling(&self, _: Option<&MotionEvent>, _: Option<&MotionEvent>,
        _: f32, _: f32) -> Result<bool, CallbackFailure> {
        Err(unpaired_synthetic("TouchNavigation fling dispatchEvent"))
    }
}
unsafe fn current_handler(asynchronous: bool, dispatcher: Option<Arc<dyn RustMessageDispatcher>>)
    -> Result<Handler, CallbackFailure> {
    match crate::native_handler_runtime_owner::new_current_rust_message_handler(asynchronous, dispatcher) {
        Ok(handler) => Ok(Handler::from_owned_native_handle(handler)),
        Err(failure) => Err(CallbackFailure::from_owned_handle(failure)),
    }
}
fn unpaired_synthetic(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
