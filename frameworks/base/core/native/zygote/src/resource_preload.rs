// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ZygoteInit.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_os_ZygoteInit.cpp
//   Copyright (C) 2017 The Android Open Source Project

//! ZygoteInit.preloadResources, using the original shared Resources and Drawable owners.
#![deny(warnings)]
#![deny(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(not(native_framework_libcore))]
use native_color_state_list_client::ColorStateList;
use native_framework_resources::SystemResourceAssets;
use crate::native_system_resources::{finish_preloading, start_preloading, system_source};
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, CString};

mod framework_preload;

mod ids {
    include!(concat!(env!("OUT_DIR"), "/resource_ids.rs"));
}

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, message: *const c_char) -> i32;
}

fn log(priority: i32, message: &str) {
    // Source errors cannot inject an embedded NUL into the log's C boundary.
    let message = CString::new(message.replace('\0', "\\0")).unwrap();
    // SAFETY: Original liblog consumes terminated strings synchronously.
    unsafe { __android_log_write(priority, b"Zygote\0".as_ptr().cast(), message.as_ptr()) };
}

fn uptime() -> Result<u64, CallbackFailure> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: SystemClock.uptimeMillis uses the same CLOCK_MONOTONIC owner, excluding suspend.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } != 0 {
        return Err(CallbackFailure::new(std::io::Error::last_os_error()));
    }
    Ok((time.tv_sec as u64)
        .wrapping_mul(1000)
        .wrapping_add((time.tv_nsec as u64) / 1_000_000))
}

fn preload_array(
    resources: &SystemResourceAssets,
    array: u32,
    colors: bool,
) -> Result<i32, CallbackFailure> {
    let (length, ids) = resources
        .resource_array_ids(array)
        .map_err(resource_failure)?;
    for entry in ids {
        let id=entry.resource_id();
        if id == 0 {
            continue;
        }
        // Original Zygote calls Resources.getDrawable/getColorStateList by ID after getResourceId.
        let value = resources
            .resolve_resource(id, 0, true)
            .map_err(resource_failure)?;
        if colors {
            #[cfg(native_framework_libcore)]
            drop(value.load_color().map_err(resource_failure)?);
            #[cfg(not(native_framework_libcore))]
            {
                // SAFETY: Standalone Resources transfers one retained ColorStateList.
                let color = unsafe { value.load_color_handle() }.map_err(resource_failure)?;
                drop(unsafe { ColorStateList::from_native_handle(color) });
            }
        } else {
            #[cfg(native_framework_libcore)]
            let drawable = value.load_drawable(0, uptime()?).map_err(resource_failure)?;
            #[cfg(not(native_framework_libcore))]
            // SAFETY: Standalone Resources transfers one unique Drawable.
            let drawable = unsafe { value.load_drawable_handle(0, uptime()?) }.map_err(resource_failure)?
                .map(|drawable| unsafe { native_drawable_factory_client::DrawableInstanceHandle::from_native_handle(drawable) });
            if let Some(drawable) = drawable {
                drop(drawable);
            } else {
                let text=entry.string().map_err(resource_failure)?;
                let message=format!("Unable to find preloaded drawable resource #0x{id:x} ({})",
                    text.as_deref().unwrap_or("null")).to_utf16_vec();
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        }
    }
    // TypedArray's pool/wrapper is a Java allocation mechanism. Ordered values are released now.
    Ok(length)
}

fn resource_failure(error: native_framework_resources::PackageResourcesError) -> CallbackFailure {
    crate::native_system_resources::preload_read_failure(error)
}

fn preload() -> Result<(), CallbackFailure> {
    let resources = system_source()?; // Resources.getSystem, before startPreloading.
    start_preloading()?;
    // AOSP PRELOAD_RESOURCES is true in this source tag.
    log(4, "Preloading resources...");
    let start = uptime()?;
    let count = preload_array(&resources, ids::PRELOADED_DRAWABLES, false)?;
    log(
        4,
        &format!(
            "...preloaded {count} resources in {}ms.",
            uptime()?.wrapping_sub(start)
        ),
    );
    let start = uptime()?;
    let count = preload_array(&resources, ids::PRELOADED_COLOR_STATE_LISTS, true)?;
    log(
        4,
        &format!(
            "...preloaded {count} resources in {}ms.",
            uptime()?.wrapping_sub(start)
        ),
    );
    let freeform = resources
        .resolve_resource(ids::CONFIG_FREEFORMWINDOWMANAGEMENT, 0, true)
        .map_err(resource_failure)?;
    // Resources.getBoolean accepts all integral types, not only TYPE_INT_BOOLEAN.
    if !(0x10..=0x1f).contains(&freeform.data_type()) {
        return Err(resource_failure(native_framework_resources::PackageResourcesError::NotFound(format!(
            "Resource ID #0x{:x} type #0x{:x} is not valid",
            ids::CONFIG_FREEFORMWINDOWMANAGEMENT,
            freeform.data_type()
        ))));
    }
    if freeform.data() != 0 {
        let start = uptime()?;
        let count = preload_array(
            &resources,
            ids::PRELOADED_FREEFORM_MULTI_WINDOW_DRAWABLES,
            false,
        )?;
        log(
            4,
            &format!(
                "...preloaded {count} resource in {}ms.",
                uptime()?.wrapping_sub(start)
            ),
        );
    }
    finish_preloading()
}

/// Runs the original prefork resource preload sequence. Only a concrete RuntimeException is
/// caught here. False leaves the same original failure pending for the outer Thread return.
#[no_mangle]
pub extern "C" fn native_zygote_preload_resources() -> bool {
    // Deliberately no finally/Drop finish: AOSP leaves mPreloading true after an array failure.
    let result = match preload() {
        Err(cause) if native_throwable_sdk::borrowed_readout(&cause)
            .map_or(false, |readout| readout.operations.runtime_exception
                && !readout.operations.java_error && !readout.operations.thread_death) => {
            // Retain the caught Throwable across its original Log.w callback; a logging
            // failure supersedes the catch body's original error, as ordinary Java does.
            let readout = native_throwable_sdk::borrowed_readout(&cause)
                .expect("matched original runtime exception");
            unsafe { crate::native_log_output::printlns(0, 5,
                Some(&"Zygote".to_utf16_vec()), Some(&"Failure preloading resources".to_utf16_vec()),
                (!readout.context.is_null()).then_some(readout)) }
                .map(|_| ())
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
        },
        result => result,
    };
    match result {
        Ok(()) => true,
        Err(mut failure) => {
            // ZygoteInit.main's catch(Throwable), before its finally closes the server socket.
            // Opaque Native boundary failures have no invented Java Throwable projection.
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) {
                if let Err(log_failure) = unsafe { crate::native_log_output::printlns(0, 6,
                    Some(&"Zygote".to_utf16_vec()),
                    Some(&"System zygote died with fatal exception".to_utf16_vec()),
                    (!readout.context.is_null()).then_some(readout)) } {
                    failure = crate::native_log_output::LogPrintFailure::into_callback_failure(log_failure);
                }
            }
            // This original Zygote main Thread was attached before preload. The C++ caller
            // closes its server socket and returns through the existing detach/uncaught path.
            unsafe { crate::native_handler_runtime_owner::pend_callback_failure(failure.into_owned_handle()); }
            false
        },
    }
}
