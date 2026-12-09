// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! `WindowInfosListener` superclass nativeCreate/finalizer identity over the original libgui.

use native_handler_runtime::CallbackFailure;
use binder::{unstable_api::new_spibinder, SpIBinder};
use std::ffi::c_void;
use std::io;
use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

/// A borrowed libgui callback snapshot valid while the listener invocation runs.
pub struct WindowInfosUpdateRef<'a> {
    raw: NonNull<c_void>,
    lifetime: PhantomData<&'a c_void>,
}

impl WindowInfosUpdateRef<'_> {
    /// Number of InputWindowHandles in SurfaceFlinger's original callback payload.
    pub fn window_count(&self) -> usize {
        unsafe { native_window_infos_update_window_count(self.raw.as_ptr()) }
    }

    /// Number of DisplayInfos in SurfaceFlinger's original callback payload.
    pub fn display_count(&self) -> usize {
        unsafe { native_window_infos_update_display_count(self.raw.as_ptr()) }
    }

    /// Owns the fields used by WMS before returning to the original SurfaceFlinger caller.
    pub fn snapshot(&self) -> WindowInfosSnapshot {
        let windows = (0..self.window_count()).map(|index| {
            let mut output = MaybeUninit::<WindowFields>::uninit();
            assert!(unsafe { native_window_infos_update_read_window(self.raw.as_ptr(), index, output.as_mut_ptr()) });
            let fields = unsafe { output.assume_init() };
            let token = unsafe { new_spibinder(fields.window_token.cast()) };
            let touchable_rects = if fields.rect_count == 0 { Vec::new() } else {
                // The bridge verifies Rect's four contiguous i32s and lends them
                // only until the borrowed snapshot's libgui invocation returns.
                unsafe { std::slice::from_raw_parts(fields.touchable_rects, fields.rect_count) }.to_vec()
            };
            InputWindowSnapshot { token, display_id: fields.display_id, window_type: fields.window_type,
                frame: fields.frame, transform: fields.transform, visible: fields.visible, cloned: fields.cloned,
                touchable: fields.touchable, trusted_overlay: fields.trusted_overlay,
                watch_outside_touch: fields.watch_outside_touch, touchable_rects }
        }).collect();
        let displays = (0..self.display_count()).map(|index| {
            let mut output = MaybeUninit::<DisplaySnapshot>::uninit();
            assert!(unsafe { native_window_infos_update_read_display(self.raw.as_ptr(), index, output.as_mut_ptr()) });
            unsafe { output.assume_init() }
        }).collect();
        WindowInfosSnapshot { windows, displays }
    }
}

/// Original window and display facts in a snapshot that can be transferred to WMS's Handler.
pub struct WindowInfosSnapshot {
    /// In original decreasing Z order, including windows without a client token.
    pub windows: Vec<InputWindowSnapshot>,
    /// Logical displays reported in the same callback or registration result.
    pub displays: Vec<DisplaySnapshot>,
}

/// A window's original client Binder and geometry as reported by SurfaceFlinger.
pub struct InputWindowSnapshot {
    /// The IWindow token, distinct from its input-channel token.
    pub token: Option<SpIBinder>,
    /// Original logical display ID.
    pub display_id: i32,
    /// Original WindowManager.LayoutParams type.
    pub window_type: i32,
    /// Input frame in SurfaceFlinger coordinates, in left/top/right/bottom order.
    pub frame: [i32; 4],
    /// Window transform in Android Matrix order.
    pub transform: [f32; 9],
    /// SurfaceFlinger considers this input window visible.
    pub visible: bool,
    /// SurfaceFlinger cloned this input window.
    pub cloned: bool,
    /// Input configuration permits touches on this window.
    pub touchable: bool,
    /// Input configuration assigns the trusted overlay flag.
    pub trusted_overlay: bool,
    /// WindowManager requests outside touch delivery to this window.
    pub watch_outside_touch: bool,
    /// Exact disjoint touchable-region rectangles in SurfaceFlinger coordinates.
    pub touchable_rects: Vec<[i32; 4]>,
}

/// Original WindowInfosListener.DisplayInfo values for one logical display.
#[repr(C)]
pub struct DisplaySnapshot {
    /// Logical display ID.
    pub id: i32,
    /// Logical display width and height in pixels.
    pub size: [i32; 2],
    /// Display-to-logical transform in Android Matrix order.
    pub transform: [f32; 9],
}

#[repr(C)]
struct WindowFields {
    window_token: *mut c_void,
    touchable_rects: *const [i32; 4],
    rect_count: usize,
    display_id: i32,
    window_type: i32,
    frame: [i32; 4],
    transform: [f32; 9],
    visible: bool,
    cloned: bool,
    touchable: bool,
    trusted_overlay: bool,
    watch_outside_touch: bool,
}

/// Synchronous callback at the original libgui WindowInfosListener Binder dispatch point.
pub type WindowInfosChangedCallback =
    dyn for<'a> Fn(WindowInfosUpdateRef<'a>) -> Result<(), CallbackFailure> + Send + Sync;

struct State {
    callback: Arc<WindowInfosChangedCallback>,
}

extern "C" {
    fn native_window_infos_listener_create(
        context: *mut c_void,
        dispatch: extern "C" fn(*mut c_void, *const c_void) -> bool,
        release: extern "C" fn(*mut c_void),
    ) -> *mut c_void;
    fn native_window_infos_listener_destroy(handle: *mut c_void);
    fn native_window_infos_listener_register(handle: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const c_void)) -> i32;
    fn native_window_infos_listener_unregister(handle: *const c_void) -> i32;
    fn native_window_infos_update_window_count(update: *const c_void) -> usize;
    fn native_window_infos_update_display_count(update: *const c_void) -> usize;
    fn native_window_infos_update_read_window(update: *const c_void, index: usize, output: *mut WindowFields) -> bool;
    fn native_window_infos_update_read_display(update: *const c_void, index: usize, output: *mut DisplaySnapshot) -> bool;
}

extern "C" fn dispatch(context: *mut c_void, raw: *const c_void) -> bool {
    let Some(raw) = NonNull::new(raw.cast_mut()) else { return false; };
    let update = WindowInfosUpdateRef {
        raw,
        lifetime: PhantomData,
    };
    let state = unsafe { &*context.cast::<State>() };
    (state.callback)(update).is_ok()
}

extern "C" fn release(context: *mut c_void) {
    drop(unsafe { Arc::from_raw(context.cast::<State>()) });
}

/// One native listener identity allocated by the original superclass constructor.
pub struct WindowInfosListener {
    handle: Mutex<Option<usize>>,
}

impl WindowInfosListener {
    /// Performs the original `nativeCreate(this)` and retains the native finalizer handle.
    pub fn new(callback: Arc<WindowInfosChangedCallback>) -> Result<Self, io::Error> {
        let context = Arc::into_raw(Arc::new(State { callback })) as *mut c_void;
        let raw = unsafe { native_window_infos_listener_create(context, dispatch, release) };
        if raw.is_null() {
            release(context);
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "WindowInfosListener nativeCreate failed",
            ));
        }
        Ok(Self {
            handle: Mutex::new(Some(raw as usize)),
        })
    }

    /// Registers this exact listener in libgui and owns its synchronous initial snapshot.
    pub fn register(&self) -> Result<WindowInfosSnapshot, CallbackFailure> {
        unsafe extern "C" fn receive(context: *mut c_void, raw: *const c_void) {
            let update = WindowInfosUpdateRef { raw: unsafe { NonNull::new_unchecked(raw.cast_mut()) },
                lifetime: PhantomData };
            unsafe { context.cast::<MaybeUninit<WindowInfosSnapshot>>().write(MaybeUninit::new(update.snapshot())); }
        }

        let mut initial = MaybeUninit::uninit();
        let handle = self.handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let raw = handle.expect("live WindowInfosListener") as *const c_void;
        let status = unsafe { native_window_infos_listener_register(raw, (&raw mut initial).cast(), receive) };
        listener_status(status)?;
        // The bridge invokes receive exactly once on success, before returning.
        Ok(unsafe { initial.assume_init() })
    }

    /// Removes this same listener from libgui without disposing the underlying identity.
    pub fn unregister(&self) -> Result<(), CallbackFailure> {
        let handle = self.handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let raw = handle.expect("live WindowInfosListener") as *const c_void;
        listener_status(unsafe { native_window_infos_listener_unregister(raw) })
    }
}

fn listener_status(status: i32) -> Result<(), CallbackFailure> {
    if status == 0 { return Ok(()); }
    Err(CallbackFailure::new(io::Error::from_raw_os_error(status.saturating_neg())))
}

impl Drop for WindowInfosListener {
    fn drop(&mut self) {
        let handle = self
            .handle
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            unsafe { native_window_infos_listener_destroy(handle as *mut c_void) };
        }
    }
}
