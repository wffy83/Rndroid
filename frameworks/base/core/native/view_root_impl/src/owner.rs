// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process-shared ViewRootImpl class-initializer facts used by Framework clients.

#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use once_cell::sync::OnceCell;
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;
mod activity_config_callback;
pub use activity_config_callback::{ActivityConfigCallbackBinding, ActivityConfigCallbackRecord,
    ActivityConfigCallbackRecordLink, ActivityConfigCallbackReference};
mod configuration;
pub mod root_abi;
mod root_reference;
mod root_sdk;
pub use configuration::{ConfigurationRoot, ViewRootBinding, ViewRootReference, ViewRootPin, WindowResizeReport,
    SurfaceChangedCallback, dispatch_configuration_changed};
#[cfg(not(native_framework_libcore))]
pub use configuration::{ConfigChangedCallback, add_config_callback};
mod window;
pub use window::ViewRootWindow;
mod window_callbacks;
pub use window_callbacks::WindowCallbacks;

/// Original android.view.WindowLeaked(String), with shared core-oj Throwable
/// fields and the creating thread's actual Native capture. WMG and Root call
/// this same class constructor; no copied exception/readout owner is created.
pub fn window_leaked(message: Option<&[u16]>) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let description = native_throwable_text_abi::Description::utf16("android.view.WindowLeaked", message);
    // WMG's message contains the actual View's UTF-16 diagnostic/title. It is
    // not necessarily UTF-8-origin text (isolated surrogates remain legal).
    // The shared printer reads Description directly; do not register the
    // UTF-8-only native dump/describe capability for this constructor.
    let describe = None;
    let trace = unsafe { native_stack_trace_capture() };
    let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: root,
            destroy: Some(leaf::native_throwable_leaf_release), describe },
        thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
            get_cause: None, unknown_host: false, dead_system: false,
            thread_death: false, runtime_exception: true, java_error: false,
        } },
    }) }
}

static CLASS: OnceCell<Result<ClassState, CallbackFailure>> = OnceCell::new();

struct ClassState {
    caption_on_shell: bool,
    client_transient: bool,
    _local_layout: bool,
}

/// A static-field read initializes the *whole* Java class. Keep the three
/// nonconstant static property reads in declaration order, with one failure
/// result cached for all consumers in this process.
fn state() -> &'static Result<ClassState, CallbackFailure> {
    CLASS.get_or_init(|| {
        let caption_on_shell =
            native_system_properties::get_boolean("persist.wm.debug.caption_on_shell", true)
                .map_err(CallbackFailure::new)?;
        let client_transient =
            native_system_properties::get_boolean("persist.wm.debug.client_transient", false)
                .map_err(CallbackFailure::new)?;
        let local_layout =
            native_system_properties::get_boolean("persist.debug.local_layout", true)
                .map_err(CallbackFailure::new)?;
        Ok(ClassState {
            caption_on_shell,
            client_transient,
            _local_layout: local_layout,
        })
    })
}

/// Reads original CAPTION_ON_SHELL from the same one-time whole-class initialization.
pub fn caption_on_shell() -> Result<bool, CallbackFailure> {
    state().as_ref().map(|class| class.caption_on_shell).map_err(Clone::clone)
}

/// Class initialization at the actual same-owner constructor, retaining any
/// original failure object instead of its legacy C diagnostic string projection.
pub fn initialize_class() -> Result<(), CallbackFailure> {
    state().as_ref().map(|_| ()).map_err(Clone::clone)
}

/// Original LOCAL_LAYOUT, read from this same whole-class initialization.
pub fn local_layout() -> Result<bool, CallbackFailure> {
    state().as_ref().map(|class| class._local_layout).map_err(Clone::clone)
}

/// Synchronous narrow C ABI; error bytes are borrowed only during callback.
/// No second property cache or WMS-local copy of ViewRootImpl class state exists.
///
/// # Safety
/// `context` must remain writable for the duration of `complete`; the callback
/// must not retain the borrowed error bytes after returning.
#[no_mangle]
pub unsafe extern "C" fn native_view_root_impl_client_transient(
    context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize),
) {
    match state() {
        Ok(class) => complete(context, class.client_transient, std::ptr::null(), 0),
        Err(error) => {
            let diagnostic = error.to_string();
            complete(context, false, diagnostic.as_ptr(), diagnostic.len());
        },
    }
}
