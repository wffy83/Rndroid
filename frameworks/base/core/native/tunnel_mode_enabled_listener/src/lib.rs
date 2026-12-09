// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.view.TunnelModeEnabledListener's one native Binder identity and direct executor.

use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex};

/// Direct executor callback invoked on the original incoming SurfaceFlinger Binder thread.
pub type TunnelModeChangedCallback = dyn Fn(bool) -> Result<(), CallbackFailure> + Send + Sync;

struct State {
    callback: Arc<TunnelModeChangedCallback>,
}

extern "C" {
    fn native_tunnel_mode_listener_create(
        context: *mut c_void,
        dispatch: extern "C" fn(*mut c_void, bool) -> bool,
        release: extern "C" fn(*mut c_void),
    ) -> *mut c_void;
    fn native_tunnel_mode_listener_register(handle: *mut c_void) -> i32;
    fn native_tunnel_mode_listener_unregister(handle: *mut c_void) -> i32;
    fn native_tunnel_mode_listener_destroy(handle: *mut c_void);
    fn native_tunnel_mode_listener_finalize(handle: *mut c_void);
}

extern "C" fn dispatch(context: *mut c_void, enabled: bool) -> bool {
    let state = unsafe { &*context.cast::<State>() };
    (state.callback)(enabled).is_ok()
}

extern "C" fn release(context: *mut c_void) {
    drop(unsafe { Arc::from_raw(context.cast::<State>()) });
}

/// One original Listener object; its C++ Binder endpoint preserves the identity passed to
/// SurfaceFlinger for registration and removal. Direct callbacks run on the incoming Binder
/// thread, including the initial callback that registration can deliver before returning.
pub struct TunnelModeEnabledListener {
    // `usize` is only an opaque address. The mutex serializes register/unregister/destruction;
    // C++ retains its own sp during Binder callbacks, so a callback can outlive this handle.
    handle: Mutex<Option<usize>>,
}

impl TunnelModeEnabledListener {
    /// Creates the native listener before the BlurController constructor body, as its field
    /// initializer does. The C++ endpoint owns one strong reference to the callback state.
    pub fn new(callback: Arc<TunnelModeChangedCallback>) -> Result<Self, io::Error> {
        let context = Arc::into_raw(Arc::new(State { callback })) as *mut c_void;
        let raw = unsafe { native_tunnel_mode_listener_create(context, dispatch, release) };
        if raw.is_null() {
            release(context);
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "TunnelModeEnabledListener nativeCreate failed",
            ));
        }
        Ok(Self {
            handle: Mutex::new(Some(raw as usize)),
        })
    }

    /// Invokes the original SurfaceComposerClient add transaction. The callback is already
    /// constructed and can be invoked synchronously before this method returns.
    pub fn register(&self) -> Result<(), io::Error> {
        let guard = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(handle) = *guard else { return Ok(()); };
        let status = unsafe { native_tunnel_mode_listener_register(handle as *mut c_void) };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Other,
                format!("Couldn't addTunnelModeEnabledListener: status {status}"),
            ))
        }
    }

    /// The explicit Java unregister operation leaves the native identity intact on failure.
    pub fn unregister(&self) -> Result<(), io::Error> {
        let guard = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(handle) = *guard else { return Ok(()); };
        let status = unsafe { native_tunnel_mode_listener_unregister(handle as *mut c_void) };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Other,
                format!("Couldn't removeTunnelModeEnabledListener: status {status}"),
            ))
        }
    }

    /// `destroy` unregisters before releasing the native strong reference. A failed removal
    /// leaves the handle valid, matching Java's thrown nativeUnregister before nativeDestroy.
    pub fn destroy(&self) -> Result<(), io::Error> {
        self.unregister()?;
        let mut guard = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(handle) = guard.take() {
            unsafe { native_tunnel_mode_listener_destroy(handle as *mut c_void) };
        }
        Ok(())
    }
}

impl Drop for TunnelModeEnabledListener {
    fn drop(&mut self) {
        let handle = self
            .handle
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            unsafe { native_tunnel_mode_listener_finalize(handle as *mut c_void) };
        }
    }
}
