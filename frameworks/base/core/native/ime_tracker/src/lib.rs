// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/ImeTracker.java
// Copyright (C) 2022 The Android Open Source Project

//! Original ImeTracker.LOGGER, once in Framework. Token and the generated
//! IImeTracker interface are same-owner leaves, not alternate logger authorities.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub use crate::native_ime_tracker_token::Token;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

static LOGGER: OnceCell<Arc<Logger>> = OnceCell::new();
const PROPERTY: &str = "persist.debug.imetracker";

/// The original process-shared LOGGER, with its immutable visibility flag and
/// live progress flag updated by the same SystemProperties callback.
pub struct Logger { debug_ime_visibility: bool, log_progress: AtomicBool }
/// Class initialization precedes a method's nullable-token early return. The
/// permanent original LOGGER owns this original property callback; no new timer,
/// thread, private property cache, or callback auto-unregister is introduced.
pub fn for_logging() -> Result<&'static Logger, CallbackFailure> {
    LOGGER.get_or_try_init(|| {
        // First nonconstant interface field, before LOGGER's constructor and
        // change-callback registration. This flag is not the live progress flag.
        let debug_ime_visibility = native_system_properties::get_boolean("persist.debug.imf_event", false)
            .map_err(CallbackFailure::new)?;
        let log_progress = native_system_properties::get_boolean(PROPERTY, false)
            .map_err(CallbackFailure::new)?;
        let logger = Arc::new(Logger { debug_ime_visibility,
            log_progress: AtomicBool::new(log_progress) });
        crate::native_system_properties_callbacks::add_change_runnable(logger.clone())?;
        // Original JANK_TRACKER and LATENCY_TRACKER constructors have no Android
        // side effects or fields. Their unused metrics methods are not invoked.
        Ok(logger)
    }).map(Arc::as_ref)
}

/// Original forLogging().onProgress over the same allocating nullable Token.
/// # Safety
/// token is absent or a live same-version constructor-issued synchronous loan.
// API: M:android.view.inputmethod.ImeTracker#forLogging(), M:android.view.inputmethod.ImeTracker#onProgress(android.view.inputmethod.ImeTracker.Token,int)
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_on_progress(
    token: *const native_application_abi::Reference, phase: i32) -> *mut std::ffi::c_void {
    let result = (|| {
        // Original class initialization is reached even with a null token.
        let logger = for_logging()?;
        let token = token.as_ref().map(|value| Token::from_borrowed_reference(value)).transpose()?;
        logger.on_progress(token.as_deref(), phase)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original forLogging().onFailed over the same allocating nullable Token.
/// # Safety
/// token is absent or a live same-version constructor-issued synchronous loan.
// API: M:android.view.inputmethod.ImeTracker#forLogging(), M:android.view.inputmethod.ImeTracker#onFailed(android.view.inputmethod.ImeTracker.Token,int)
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_on_failed(
    token: *const native_application_abi::Reference, phase: i32) -> *mut std::ffi::c_void {
    let result = (|| {
        let logger = for_logging()?;
        let token = token.as_ref().map(|value| Token::from_borrowed_reference(value)).transpose()?;
        logger.on_failed(token.as_deref(), phase)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original DEBUG_IME_VISIBILITY field, sharing the whole ImeTracker
/// initialization with LOGGER rather than reading the property each animation.
pub fn debug_ime_visibility() -> Result<bool, CallbackFailure> {
    Ok(for_logging()?.debug_ime_visibility)
}
/// Same original class flag, never an APP-local property/flag copy.
/// # Safety
/// output is aligned writable bool storage for the synchronous result.
// API: F:android.view.inputmethod.ImeTracker#DEBUG_IME_VISIBILITY
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_debug_visibility(output: *mut bool) -> *mut std::ffi::c_void {
    debug_ime_visibility().map(|value| output.write(value)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original nullable-token cancelled phase over the same Framework LOGGER.
/// # Safety
/// A nonnull token is a live issuing Reference throughout this synchronous call.
// API: M:android.view.inputmethod.ImeTracker#forLogging(), M:android.view.inputmethod.ImeTracker#onCancelled(android.view.inputmethod.ImeTracker.Token,int)
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_on_cancelled(token: *const native_application_abi::Reference, phase: i32) -> *mut std::ffi::c_void {
    let result = (|| { let logger = for_logging()?;
        let token = token.as_ref().map(|value| Token::from_borrowed_reference(value)).transpose()?;
        logger.on_cancelled(token.as_deref(), phase) })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original shown completion over the same Framework LOGGER.
/// # Safety
/// A nonnull token is a live issuing Reference throughout this synchronous call.
// API: M:android.view.inputmethod.ImeTracker#forLogging(), M:android.view.inputmethod.ImeTracker#onShown(android.view.inputmethod.ImeTracker.Token)
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_on_shown(token: *const native_application_abi::Reference) -> *mut std::ffi::c_void {
    let result = (|| { let logger = for_logging()?;
        let token = token.as_ref().map(|value| Token::from_borrowed_reference(value)).transpose()?;
        logger.on_shown(token.as_deref()) })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original hidden completion over the same Framework LOGGER.
/// # Safety
/// A nonnull token is a live issuing Reference throughout this synchronous call.
// API: M:android.view.inputmethod.ImeTracker#forLogging(), M:android.view.inputmethod.ImeTracker#onHidden(android.view.inputmethod.ImeTracker.Token)
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_on_hidden(token: *const native_application_abi::Reference) -> *mut std::ffi::c_void {
    let result = (|| { let logger = for_logging()?;
        let token = token.as_ref().map(|value| Token::from_borrowed_reference(value)).transpose()?;
        logger.on_hidden(token.as_deref()) })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Exact original nullable Token tag; output borrows its UTF-16 units synchronously.
/// # Safety
/// token is live; receive is non-unwinding, loaded and reads the borrowed text only
/// before returning. output belongs to that receiver for this synchronous call.
// API: M:android.view.inputmethod.ImeTracker.Token#getTag()
#[no_mangle]
pub unsafe extern "C" fn native_ime_tracker_sdk_token_tag(token: *const native_application_abi::Reference,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize, bool), output: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    let result = (|| { let token = Token::from_borrowed_reference(token.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let tag = token.tag(); receive(output, tag.map_or(std::ptr::null(), |value| value.as_ptr()), tag.map_or(0, |value| value.len()), tag.is_some()); Ok(()) })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// The process-lifetime Framework LOGGER has only atomic progress state. The literal
// property getter has no failure path and this callback normally succeeds.
unsafe impl crate::native_system_properties_callbacks::ChangeRunnable for Logger {
    fn run(&self) -> Result<(), CallbackFailure> {
        // This existing owner implementation returns Ok for the fixed non-NUL key
        // (including absent/malformed values). It has no fallible property read here.
        let value = native_system_properties::get_boolean(PROPERTY, false)
            .expect("original literal property key getBoolean cannot fail");
        self.log_progress.store(value, Ordering::Relaxed);
        Ok(())
    }
}
impl Logger {
    /// Original onRequestShow over the shared system tracker.
    pub fn on_request_show(&self, component: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Arc<Token>, CallbackFailure> {
        self.on_request(true, component, uid, origin, reason)
    }
    /// Original onRequestHide: fresh same ThreadLocalRandom tag, actual shared
    /// tracker service request, then original log before returning that token.
    pub fn on_request_hide(&self, component: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Arc<Token>, CallbackFailure> {
        self.on_request(false, component, uid, origin, reason)
    }
    fn on_request(&self, show: bool, component: Option<&[u16]>, uid: i32, origin: i32, reason: i32)
        -> Result<Arc<Token>, CallbackFailure> {
        let component = component.map(<[u16]>::to_vec)
            .or_else(crate::native_activity_thread_current_abi::current_process_name);
        let mut tag = component.unwrap_or_else(|| "null".to_utf16_vec());
        let random = native_core_oj::native_thread_local_random::current().next_int();
        tag.extend(format!(":{:x}", random as u32).encode_utf16());
        let (request, operation) = if show {
            (crate::native_input_method_manager_global_invoker::on_request_show(&tag, uid, origin, reason), "Show")
        } else {
            (crate::native_input_method_manager_global_invoker::on_request_hide(&tag, uid, origin, reason), "Hide")
        };
        let token = request?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let origin = origin_to_string(origin);
        let reason = crate::native_input_method_debug::soft_input_display_reason_to_string(reason);
        write(&token, &format!(": onRequest{operation} at {origin} reason {reason}"));
        Ok(token)
    }
    /// Original nullable-token progress report, then optional live-flag logging.
    pub fn on_progress(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        crate::native_input_method_manager_global_invoker::on_progress(token.binder(), phase)?;
        if self.log_progress.load(Ordering::Relaxed) {
            write(token, &format!(": onProgress at {}", phase_to_string(phase)));
        }
        Ok(())
    }
    /// Original failed-phase tracker report before the same request-tag log.
    pub fn on_failed(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        crate::native_input_method_manager_global_invoker::on_failed(Some(token), phase)?;
        write(token, &format!(": onFailed at {}", phase_to_string(phase)));
        Ok(())
    }
    /// Original local todo log; a null Token has no log or service call.
    pub fn on_todo(&self, token: Option<&Token>, phase: i32) {
        if let Some(token) = token { write(token, &format!(": onTodo at {}", phase_to_string(phase))); }
    }
    /// Original cancelled-phase report followed by logging the same Token tag.
    pub fn on_cancelled(&self, token: Option<&Token>, phase: i32) -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        crate::native_input_method_manager_global_invoker::on_cancelled(Some(token), phase)?;
        write(token, &format!(": onCancelled at {}", phase_to_string(phase)));
        Ok(())
    }
    /// Original shown-completion tracker report, then the same request-tag log.
    pub fn on_shown(&self, token: Option<&Token>) -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        crate::native_input_method_manager_global_invoker::on_shown(Some(token))?;
        write(token, ": onShown");
        Ok(())
    }
    /// Original hidden-completion tracker report, then the same request-tag log.
    pub fn on_hidden(&self, token: Option<&Token>) -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        crate::native_input_method_manager_global_invoker::on_hidden(Some(token))?;
        write(token, ": onHidden");
        Ok(())
    }
}
fn origin_to_string(origin: i32) -> String {
    match origin {
        0 => "ORIGIN_NOT_SET", 1 => "ORIGIN_CLIENT_SHOW_SOFT_INPUT",
        2 => "ORIGIN_CLIENT_HIDE_SOFT_INPUT", 3 => "ORIGIN_SERVER_START_INPUT",
        4 => "ORIGIN_SERVER_HIDE_INPUT", _ => return format!("ORIGIN_{origin}"),
    }.to_owned()
}
fn write(token: &Token, suffix: &str) {
    let mut message = token.tag().map_or_else(|| "null".to_utf16_vec(),
        <[u16]>::to_vec);
    message.extend(suffix.encode_utf16());
    native_log_println::println(4, &"ImeTracker".to_utf16_vec(), &message);
}
/// Reflection of constant field names is only Java implementation machinery.
/// Values/names follow this tree's ImeTracker fields and ImeProtoEnums, including
/// the original unknown-value formatting; never infer a name from a failure code.
pub fn phase_to_string(phase: i32) -> String {
    const PHASES: &[&str] = &[
        "PHASE_NOT_SET", "PHASE_CLIENT_VIEW_SERVED", "PHASE_SERVER_CLIENT_KNOWN",
        "PHASE_SERVER_CLIENT_FOCUSED", "PHASE_SERVER_ACCESSIBILITY", "PHASE_SERVER_SYSTEM_READY",
        "PHASE_SERVER_HIDE_IMPLICIT", "PHASE_SERVER_HIDE_NOT_ALWAYS", "PHASE_SERVER_WAIT_IME",
        "PHASE_SERVER_HAS_IME", "PHASE_SERVER_SHOULD_HIDE", "PHASE_IME_WRAPPER",
        "PHASE_IME_WRAPPER_DISPATCH", "PHASE_IME_SHOW_SOFT_INPUT", "PHASE_IME_HIDE_SOFT_INPUT",
        "PHASE_IME_ON_SHOW_SOFT_INPUT_TRUE", "PHASE_IME_APPLY_VISIBILITY_INSETS_CONSUMER",
        "PHASE_SERVER_APPLY_IME_VISIBILITY", "PHASE_WM_SHOW_IME_RUNNER", "PHASE_WM_SHOW_IME_READY",
        "PHASE_WM_HAS_IME_INSETS_CONTROL_TARGET", "PHASE_WM_WINDOW_INSETS_CONTROL_TARGET_SHOW_INSETS",
        "PHASE_WM_WINDOW_INSETS_CONTROL_TARGET_HIDE_INSETS", "PHASE_WM_REMOTE_INSETS_CONTROL_TARGET_SHOW_INSETS",
        "PHASE_WM_REMOTE_INSETS_CONTROL_TARGET_HIDE_INSETS", "PHASE_WM_REMOTE_INSETS_CONTROLLER",
        "PHASE_WM_ANIMATION_CREATE", "PHASE_WM_ANIMATION_RUNNING", "PHASE_CLIENT_SHOW_INSETS",
        "PHASE_CLIENT_HIDE_INSETS", "PHASE_CLIENT_HANDLE_SHOW_INSETS", "PHASE_CLIENT_HANDLE_HIDE_INSETS",
        "PHASE_CLIENT_APPLY_ANIMATION", "PHASE_CLIENT_CONTROL_ANIMATION", "PHASE_CLIENT_DISABLED_USER_ANIMATION",
        "PHASE_CLIENT_COLLECT_SOURCE_CONTROLS", "PHASE_CLIENT_INSETS_CONSUMER_REQUEST_SHOW",
        "PHASE_CLIENT_REQUEST_IME_SHOW", "PHASE_CLIENT_INSETS_CONSUMER_NOTIFY_HIDDEN",
        "PHASE_CLIENT_ANIMATION_RUNNING", "PHASE_CLIENT_ANIMATION_CANCEL",
        "PHASE_CLIENT_ANIMATION_FINISHED_SHOW", "PHASE_CLIENT_ANIMATION_FINISHED_HIDE",
    ];
    usize::try_from(phase).ok().and_then(|index| PHASES.get(index))
        .map_or_else(|| format!("PHASE_{phase}"), |name| (*name).to_owned())
}
