// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/DisplayPowerState.java
// Copyright (C) 2012 The Android Open Source Project

//! DisplayPowerState and its original plain PhotonicModulator Thread.
//! Animation prepare/draw is not admitted yet; no substitute frame scheduler is provided.
#![allow(dead_code)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{color_fade::ColorFade, display_blanker::DisplayBlanker,
    display_device_config::{Result, failure}};
use native_framework::native_choreographer_client::Choreographer;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, Looper,
    MessageOptions, TypedEventDispatcher};
use native_monitor_client::{Monitor, WaitError};
use native_thread_client::{Thread, Run, UncaughtFailure, Failure};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicI32, Ordering}}};

type CleanListener = Arc<dyn Fn() -> Result<()> + Send + Sync>;
struct Screen {
    state: i32, brightness: f32, sdr: f32, ready: bool, pending: bool,
    fade_level: f32, fade_ready: bool, clean: Option<CleanListener>, color: Option<ColorFade>,
}
struct Photonic {
    pending_state: i32, pending: f32, pending_sdr: f32,
    actual_state: i32, actual: f32, actual_sdr: f32,
    state_changing: bool, backlight_changing: bool,
}
pub(in crate::display_service) struct DisplayPowerState {
    handler: Handler, callback: CallbackToken, _choreographer: Choreographer,
    blanker: DisplayBlanker, display_id: AtomicI32, screen: Mutex<Screen>,
    stopped: AtomicBool, thread: OnceCell<Thread>,
    photonic_lock: Monitor, photonic: Mutex<Photonic>,
}
struct ScreenUpdate;
impl TypedEventDispatcher<Arc<DisplayPowerState>> for ScreenUpdate {
    fn dispatch(&self, owner: Arc<DisplayPowerState>) { self.try_dispatch(owner).expect("screen update"); }
    fn try_dispatch(&self, owner: Arc<DisplayPowerState>) -> std::result::Result<(), CallbackFailure> {
        owner.screen_update().map_err(CallbackFailure::from_boxed)
    }
}
impl DisplayPowerState {
    pub(in crate::display_service) fn new(blanker: DisplayBlanker, color: Option<ColorFade>, id: i32, state: i32) -> Result<Arc<Self>> {
        let queue = Looper::current_queue().ok_or_else(|| failure("RuntimeException",
            "Can't create handler inside thread that has not called Looper.prepare()"))?;
        let handler = queue.create_handler(true, false);
        let choreographer = Choreographer::get_instance()?;
        let owner = Arc::new(Self { handler, callback: CallbackToken::new(), _choreographer: choreographer,
            blanker, display_id: AtomicI32::new(0), stopped: AtomicBool::new(false), thread: OnceCell::new(),
            screen: Mutex::new(Screen { state: 0, brightness: 0.0, sdr: 0.0, ready: false, pending: false,
                fade_level: 0.0, fade_ready: false, clean: None, color }),
            photonic_lock: Monitor::new(), photonic: Mutex::new(Photonic { pending_state: 0,
                pending: f32::NAN, pending_sdr: f32::NAN, actual_state: 0, actual: f32::NAN,
                actual_sdr: f32::NAN, state_changing: false, backlight_changing: false }) });
        // Thread's original constructor inherits the parent's group/daemon/Java priority.
        // Do not use std::thread or ServiceThread (which would introduce a Looper).
        let body = Run { context: Box::into_raw(Box::new(Arc::downgrade(&owner))).cast(),
            invoke: run, release: release_run };
        let thread = match unsafe { Thread::create_named(&"PhotonicModulator".to_utf16_vec(), 0, Some(body)) } {
            Ok(thread) => thread,
            Err(error) => {
                unsafe { release_run(body.context); }
                return Err(Box::new(ThreadFailure(error.uncaught().expect("Thread constructor failure"))));
            }
        };
        let _ = owner.thread.set(thread);
        let started = unsafe { owner.thread.get().unwrap().start() };
        if started.code != 0 {
            return Err(Box::new(ThreadFailure(native_thread_client::start_failure_uncaught(&started)
                .expect("Thread.start failure"))));
        }
        owner.display_id.store(id, Ordering::SeqCst);
        {
            let mut screen = owner.screen.lock().unwrap();
            screen.state = state;
            screen.brightness = if state != 1 { 1.0 } else { -1.0 };
            screen.sdr = screen.brightness;
        }
        owner.schedule_screen_update()?;
        {
            let mut screen = owner.screen.lock().unwrap();
            screen.fade_level = 1.0;
            screen.fade_ready = true;
        }
        Ok(owner)
    }
    fn post_screen_update(self: &Arc<Self>) -> Result<()> {
        self.handler.remove_callbacks(self.callback, None);
        match self.handler.typed(Arc::new(ScreenUpdate)).send(self.clone(),
            MessageOptions { callback_token: Some(self.callback), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), Err(error) => Err(error.into()),
        }
    }
    fn schedule_screen_update(self: &Arc<Self>) -> Result<()> {
        let post = { let mut screen = self.screen.lock().unwrap();
            if screen.pending { false } else { screen.pending = true; true } };
        if post { self.post_screen_update()?; }
        Ok(())
    }
    fn screen_update(&self) -> Result<()> {
        let (state, brightness, sdr) = {
            let mut screen = self.screen.lock().unwrap(); screen.pending = false;
            let lit = screen.state != 1 && screen.fade_level > 0.0;
            (screen.state, if lit { screen.brightness } else { -1.0 }, if lit { screen.sdr } else { -1.0 })
        };
        if self.set_photonic_state(state, brightness, sdr) {
            let listener = {
                let mut screen = self.screen.lock().unwrap(); screen.ready = true;
                if screen.fade_ready { screen.clean.take() } else { None }
            };
            if let Some(listener) = listener { listener()?; }
        }
        Ok(())
    }
    fn set_photonic_state(&self, state: i32, brightness: f32, sdr: f32) -> bool {
        let guard = self.photonic_lock.enter();
        let mut p = self.photonic.lock().unwrap();
        let state_changed = state != p.pending_state;
        let backlight_changed = brightness != p.pending || sdr != p.pending_sdr;
        if state_changed || backlight_changed {
            p.pending_state = state; p.pending = brightness; p.pending_sdr = sdr;
            let in_progress = p.state_changing || p.backlight_changing;
            p.state_changing |= state_changed; p.backlight_changing |= backlight_changed;
            if !in_progress { guard.notify_all(); }
        }
        !p.state_changing
    }
    fn modulate(self: &Arc<Self>) -> Result<()> {
        loop {
            let guard = self.photonic_lock.enter();
            let (state, brightness, sdr, state_changed, backlight_changed) = {
                let p = self.photonic.lock().unwrap();
                (p.pending_state, p.pending, p.pending_sdr, p.pending_state != p.actual_state,
                    p.pending != p.actual || p.pending_sdr != p.actual_sdr)
            };
            if !state_changed {
                self.post_screen_update()?;
                self.photonic.lock().unwrap().state_changing = false;
            }
            if !backlight_changed { self.photonic.lock().unwrap().backlight_changing = false; }
            if state == 0 || brightness.is_nan() || !(state_changed || backlight_changed) {
                { let mut p = self.photonic.lock().unwrap(); p.state_changing = false; p.backlight_changing = false; }
                // No Rust storage mutex is held while the original Object.wait releases mLock.
                match guard.wait(0, 0) {
                    Err(WaitError::Interrupted) if self.stopped.load(Ordering::SeqCst) => return Ok(()),
                    Ok(()) | Err(WaitError::Interrupted) => {}, Err(error) => return Err(error.into()),
                }
                continue;
            }
            { let mut p = self.photonic.lock().unwrap(); p.actual_state = state; p.actual = brightness; p.actual_sdr = sdr; }
            drop(guard);
            self.blanker.request_display_state(self.display_id.load(Ordering::SeqCst), state, brightness, sdr)?;
        }
    }
    pub(in crate::display_service) fn state(&self) -> i32 { self.screen.lock().unwrap().state }
    pub(in crate::display_service) fn brightness(&self) -> f32 { self.screen.lock().unwrap().brightness }
    pub(in crate::display_service) fn sdr_brightness(&self) -> f32 { self.screen.lock().unwrap().sdr }
    pub(in crate::display_service) fn color_fade_level(&self) -> f32 { self.screen.lock().unwrap().fade_level }
    pub(in crate::display_service) fn set_color_fade_level(self: &Arc<Self>, level: f32) -> Result<()> {
        let post = { let mut s = self.screen.lock().unwrap();
            if s.fade_level == level { return Ok(()); } s.fade_level = level;
            if s.state != 1 { s.ready = false; true } else { false } };
        if post { self.schedule_screen_update()?; }
        // prepareColorFade/draw is not admitted, so original mColorFadePrepared remains false.
        Ok(())
    }
    pub(in crate::display_service) fn color_fade_animator(self: &Arc<Self>, values: &[f32])
        -> std::result::Result<native_framework::native_value_animator_client::ObjectAnimator, CallbackFailure> {
        use native_framework::native_value_animator_client::{FloatProperty, ObjectAnimator};
        let property = color_fade_level_property()?;
        let name = property.as_property().get_name()?;
        let name = name.as_deref().map_or(&[][..], Vec::as_slice);
        let weak = Arc::downgrade(self);
        let descriptor = FloatProperty::from_arc_target(Some(name), Arc::as_ptr(self) as usize,
            move || Ok(weak.upgrade()),
            |target| {
                color_fade_level_property()?.get(Some(target))?
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
            },
            |target, value| color_fade_level_property()?.set_value(Some(target), value));
        ObjectAnimator::of_float(descriptor, values)
    }
    pub(in crate::display_service) fn set_state(self: &Arc<Self>, state: i32) -> Result<()> {
        { let mut s = self.screen.lock().unwrap(); if s.state == state { return Ok(()); }
            s.state = state; s.ready = false; }
        self.schedule_screen_update()
    }
    pub(in crate::display_service) fn set_brightness(self: &Arc<Self>, value: f32, sdr: bool) -> Result<()> {
        let post = { let mut s = self.screen.lock().unwrap();
            let old = if sdr { &mut s.sdr } else { &mut s.brightness };
            if *old == value { return Ok(()); } *old = value;
            if s.state != 1 { s.ready = false; true } else { false } };
        if post { self.schedule_screen_update()?; } Ok(())
    }
    pub(in crate::display_service) fn wait_until_clean(&self, listener: CleanListener) -> bool {
        let mut screen = self.screen.lock().unwrap();
        if !screen.ready || !screen.fade_ready { screen.clean = Some(listener); false }
        else { screen.clean = None; true }
    }
    pub(in crate::display_service) fn stop(&self) -> Result<()> {
        self.stopped.store(true, Ordering::SeqCst);
        let interrupted = self.thread.get().expect("PhotonicModulator").interrupt();
        if !interrupted.payload.is_null() { return Err(Box::new(ThreadFailure(UncaughtFailure {
            error: interrupted, thread_death: false, print_stack: Some(unavailable_print),
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE }))); }
        crate::display_service::power_trace::counter("ColorFadeLevel", 100);
        { let mut s = self.screen.lock().unwrap(); if let Some(color) = &mut s.color { color.dismiss(); }
            s.fade_ready = true; s.clean = None; }
        self.handler.remove_callbacks_and_messages(None)?;
        Ok(()) // Original stop interrupts, but does not join.
    }
}
unsafe extern "C" fn release_run(context: *mut c_void) { drop(Box::from_raw(context.cast::<Weak<DisplayPowerState>>())); }
unsafe extern "C" fn run(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let owner = (*context.cast::<Weak<DisplayPowerState>>()).upgrade().expect("published power state");
    match owner.modulate() {
        Ok(()) => UncaughtFailure::success(),
        Err(cause) => UncaughtFailure { error: Failure { payload: Box::into_raw(Box::new(cause)).cast(),
            destroy: Some(release_error), describe: Some(describe_error) }, thread_death: false,
            print_stack: Some(unavailable_print),
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE },
    }
}
type Error = Box<dyn std::error::Error + Send + Sync>;
unsafe extern "C" fn release_error(context: *mut c_void) { drop(Box::from_raw(context.cast::<Error>())); }
unsafe extern "C" fn describe_error(context: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let text = (*context.cast::<Error>()).to_string(); emit(output, text.as_ptr(), text.len());
}
// The existing DisplayBlanker Result retains its actual owner cause, but does not yet carry
// Throwable stack readout. Report this diagnostic gap, never manufacture a dispatch-site stack.
unsafe extern "C" fn unavailable_print(_: *const c_void, _: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
}
struct ThreadFailure(UncaughtFailure);
unsafe impl Send for ThreadFailure {}
unsafe impl Sync for ThreadFailure {}
impl std::fmt::Display for ThreadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn copy(context: *mut c_void, bytes: *const u8, len: usize) {
            (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len));
        }
        let mut text = Vec::<u8>::new();
        if let Some(describe) = self.0.error.describe { unsafe {
            describe(self.0.error.payload, (&mut text as *mut Vec<u8>).cast(), copy); } }
        f.write_str(&String::from_utf8_lossy(&text))
    }
}
impl std::fmt::Debug for ThreadFailure { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, f) } }
impl std::error::Error for ThreadFailure {}
impl Drop for ThreadFailure { fn drop(&mut self) { if let Some(release) = self.0.error.destroy { unsafe { release(self.0.error.payload); } } } }

/// Original COLOR_FADE_LEVEL declaration. It owns no target or animation state.
struct ColorFadeLevelAccess;
impl native_framework::native_util_primitives::float_property::FloatPropertyAccess<Arc<DisplayPowerState>> for ColorFadeLevelAccess {
    fn get(&self, object: Option<&Arc<DisplayPowerState>>) -> std::result::Result<Option<f32>, CallbackFailure> {
        Ok(Some(object.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.color_fade_level()))
    }
    fn set_value(&self, object: Option<&Arc<DisplayPowerState>>, value: f32) -> std::result::Result<(), CallbackFailure> {
        object.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .set_color_fade_level(value).map_err(CallbackFailure::from_boxed)
    }
}
type ColorFadeLevelProperty = native_framework::native_util_primitives::float_property::FloatProperty<Arc<DisplayPowerState>, ColorFadeLevelAccess>;
fn color_fade_level_property() -> std::result::Result<&'static ColorFadeLevelProperty, CallbackFailure> {
    // Same services.jar static Property; name/type/override are shared independently
    // of ObjectAnimator's weak target. Failed metadata construction is not cached.
    static COLOR_FADE_LEVEL: OnceCell<ColorFadeLevelProperty> = OnceCell::new();
    COLOR_FADE_LEVEL.get_or_try_init(|| ColorFadeLevelProperty::new(
        Some(&[101,108,101,99,116,114,111,110,66,101,97,109,76,101,118,101,108]), Arc::new(ColorFadeLevelAccess)))
}
