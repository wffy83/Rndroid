// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WallpaperInputEventReceiver and Engine's original pending-MOVE field.
//! Native acquire and accepted H messages retain the same Service/Wrapper;
//! the resident receiver callback contains only the original weak inward edge.
use crate::native_wallpaper_service::engine_object::Engine;
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, Looper};
use crate::native_input_event::{InputEvent, InputEventReference};
use crate::native_input_event_receiver::{InputEventReceiver, InputEventReceiverCallbacks};
use crate::native_motion_event::MotionEvent;
use std::sync::{Arc, Weak};

pub(crate) struct WallpaperInputCallbacks { engine: Weak<Engine> }
impl WallpaperInputCallbacks {
    pub(crate) fn new(engine: Weak<Engine>) -> Self { Self { engine } }
    fn engine(&self) -> Result<Arc<Engine>, CallbackFailure> {
        self.engine.upgrade().ok_or_else(|| super::engine_object::boundary(
            "Wallpaper input callback lost its original Engine"))
    }
}
impl InputEventReceiverCallbacks for WallpaperInputCallbacks {
    fn callback_source(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        // This is Native weak-source promotion, not an Android query. No
        // callback is accepted after its actual component/code is retired.
        let Some(engine) = self.engine.upgrade() else { return Ok(None); };
        engine.retained_service_source().map(Some)
    }
    unsafe fn on_input_event(&self, receiver: &Arc<InputEventReceiver>, event: InputEventReference)
        -> Result<(), CallbackFailure> {
        let mut handled = false;
        let result = (|| {
            if let Some(motion) = event.event().as_any().downcast_ref::<MotionEvent>() {
                if event.source() & 2 != 0 {
                    let duplicate = motion.obtain_no_history();
                    self.engine()?.dispatch_pointer(duplicate)?;
                    handled = true;
                }
            }
            Ok(())
        })();
        // Original finally applies to every Throwable, not only Exceptions.
        // A finish failure replaces the dispatch failure, with the same event.
        receiver.finish_input_event(Some(&event), handled)?;
        result
    }
    unsafe fn on_focus_event(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_pointer_capture_event(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_drag_event(&self, _: bool, _: f32, _: f32) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_touch_mode_changed(&self, _: bool) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_batched_input_event_pending(&self, receiver: &Arc<InputEventReceiver>, _: i32)
        -> Result<(), CallbackFailure> {
        // Wallpaper inherits the actual InputEventReceiver implementation.
        receiver.consume_batched_input_events(-1)?;
        Ok(())
    }
}
impl Engine {
    pub(crate) fn install_input_receiver(&self, channel: Arc<crate::native_framework_input_channel::InputChannel>)
        -> Result<(), CallbackFailure> {
        let callback: Arc<dyn InputEventReceiverCallbacks> = self.input_callbacks.clone();
        let receiver = unsafe { InputEventReceiver::new(Some(channel), Looper::current_queue(), &callback) }?;
        let retired = self.input_receiver.lock().unwrap().replace(receiver);
        drop(retired);
        Ok(())
    }
    pub(crate) fn dispatch_pointer(&self, event: Arc<MotionEvent>) -> Result<(), CallbackFailure> {
        if event.is_touch_event() {
            let retired = {
                let monitor = self.offsets.lock();
                let mut fields = monitor.borrow_mut();
                std::mem::replace(&mut fields.pending_move,
                    if event.action() == 2 { Some(event.clone()) } else { None })
            };
            drop(retired);
            self.original_wrapper()?.send_touch(event)
        } else { event.recycle() }
    }
    pub(crate) fn dispatch_touch(&self, event: &Arc<MotionEvent>) -> Result<(), CallbackFailure> {
        let mut skip = false;
        let mut retired = None;
        if event.action() == 2 {
            let monitor = self.offsets.lock();
            let mut fields = monitor.borrow_mut();
            if fields.pending_move.as_ref().map_or(false, |pending| Arc::ptr_eq(pending, event)) {
                retired = fields.pending_move.take();
            } else { skip = true; }
        }
        drop(retired);
        if !skip {
            // CanvasEngine inherits Engine.onTouchEvent's empty method body.
            // The original callback is not a finally: a future override's
            // failure must bypass this explicit recycle, not be swallowed.
            self.on_touch_event(event)?;
        }
        event.clone().recycle()
    }
    fn on_touch_event(&self, _: &Arc<MotionEvent>) -> Result<(), CallbackFailure> {
        // Selected ImageWallpaper has no override of this original method.
        Ok(())
    }
}
