// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless view of the process-shared LatencyTracker holder and first-access configuration.

#[cfg(native_framework_libcore)]
use crate::native_latency_tracker_owner::abi;
#[cfg(not(native_framework_libcore))]
mod abi;
use abi::{Property, View};
use crate::native_background_thread::BackgroundThread;
use crate::native_context_impl::NativeApplicationContext;
use native_device_config_read::{NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::{CallbackFailure, HandlerError};
use std::ffi::c_void;
use std::io;
use std::ptr::NonNull;
use std::sync::Arc;

use crate::native_latency_tracker_owner::native_latency_tracker_get;
use crate::native_latency_tracker_owner::native_latency_tracker_update;
struct InitContext {
    current_application: Option<NativeApplicationContext>,
    device_config: SystemServerDeviceConfig,
}

fn apply(tracker: usize, properties: &NativeDeviceConfigProperties) -> Result<(), CallbackFailure> {
    let entries = properties
        .properties
        .iter()
        .map(|(key, value)| Property {
            key: View::of(key),
            value: View::of(value.as_deref().unwrap_or("")),
            has_value: value.is_some(),
        })
        .collect::<Vec<_>>();
    let accepted = unsafe {
        native_latency_tracker_update(
            tracker as *const c_void,
            View::of(&properties.namespace),
            entries.as_ptr(),
            entries.len(),
        )
    };
    if accepted {
        Ok(())
    } else {
        Err(CallbackFailure::new(io::Error::new(
            io::ErrorKind::InvalidData,
            "DeviceConfig delivered a non-latency_tracker namespace to LatencyTracker",
        )))
    }
}

unsafe extern "C" fn initialize(context: *const c_void, owner: *const c_void) -> *mut c_void {
    let source = &*context.cast::<InitContext>();
    match initialize_inner(source, owner as usize) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}

fn initialize_inner(source: &InitContext, owner: usize) -> Result<(), CallbackFailure> {
    // `getInstance(context)` ignores its argument. Its static holder uses the process-current
    // Application; absence skips listening but retains the initialized singleton.
    let Some(application) = &source.current_application else { return Ok(()); };
    let granted = application
        .check_calling_or_self_permission("android.permission.READ_DEVICE_CONFIG")
        .map_err(CallbackFailure::new)?
        == 0;
    if !granted {
        return Ok(());
    }
    let config = source.device_config.with_context(application.for_application_attach());
    let background = BackgroundThread::process_shared().map_err(CallbackFailure::new)?;
    let executor = background.executor();
    let listener_executor = executor.clone();
    // Handler.post is asynchronous and its false result on a quitting queue is ignored by Java.
    match executor.execute_fallible(move || {
        let properties = match config.read_properties("latency_tracker", &[]) {
            Ok(properties) => properties,
            Err(error) if error.exception_code() == binder::ExceptionCode::SECURITY => {
                return Ok(())
            }
            Err(error) => return Err(CallbackFailure::new(error)),
        };
        apply(owner, &properties)?;
        let listener: Arc<
            dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync,
        > = Arc::new(move |properties| apply(owner, &properties));
        match config.register_handler_namespace_listener(
            "latency_tracker",
            listener_executor,
            listener,
        ) {
            Ok(_registration) => Ok(()),
            Err(error) if error.exception_code() == binder::ExceptionCode::SECURITY => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

/// One borrowed reference to the process-static LatencyTracker. Its original mLock and action
/// configuration remain in the shared DSO, not in each consumer or this stateless client.
#[derive(Clone, Copy)]
#[allow(dead_code)] // WMS constructor currently retains the handle; rotate actions follow later.
pub struct LatencyTracker(NonNull<c_void>);
// The DSO owns this allocation for process life and serializes mutations on its original mLock.
unsafe impl Send for LatencyTracker {}
unsafe impl Sync for LatencyTracker {}

impl LatencyTracker {
    /// First access constructs the shared holder, checks currentApplication's permission on the
    /// calling thread, then posts the original initial read/listener registration to android.bg.
    /// `context` in Java's getInstance signature is ignored; do not substitute WMS mContext.
    pub fn get_instance(
        current_application: Option<NativeApplicationContext>,
        device_config: SystemServerDeviceConfig,
    ) -> Result<Self, CallbackFailure> {
        let default_enabled = crate::native_runtime_abi::boot_runtime_abi_facts()
            .map_err(CallbackFailure::new)?
            .is_debuggable();
        let source = InitContext {
            current_application,
            device_config,
        };
        let mut status = -1;
        let mut failure = std::ptr::null_mut();
        let owner = unsafe {
            native_latency_tracker_get(
                default_enabled,
                initialize,
                (&source as *const InitContext).cast(),
                &mut status,
                &mut failure,
            )
        };
        match status {
            0 => Ok(Self(
                NonNull::new(owner.cast_mut()).expect("LatencyTracker owner"),
            )),
            1 => Err(unsafe { CallbackFailure::from_owned_handle(failure) }),
            2 => Err(CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "LatencyTracker static holder initialization previously failed",
            ))),
            _ => Err(CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "LatencyTracker shared owner returned an invalid initialization status",
            ))),
        }
    }
}
