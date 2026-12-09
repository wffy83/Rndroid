// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! The original ShortcutInfo.Builder value operations used by SettingsInitialize.
//! No ShortcutService state, publisher query, label requirement or default Intent is added.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

use binder::binder_impl::BorrowedParcel;
use native_application_abi::Context;
use native_handler_runtime::CallbackFailure;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    NativeIntent::NativeIntent, NativeShortcutInfo::NativeShortcutInfo,
};
use std::ffi::c_void;

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

#[derive(Debug)]
enum ValueBoundary {
    UnpairedIdSurrogate,
    PersistableExtrasKind(i32),
}
impl std::fmt::Display for ValueBoundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnpairedIdSurrogate => out.write_str(
                "NativeBoundary: ShortcutInfo ID transport cannot preserve an unpaired UTF-16 surrogate"),
            Self::PersistableExtrasKind(kind) => write!(out,
                "NativeBoundary: original PersistableBundle conversion/toString is unavailable for Intent extra kind {kind}"),
        }
    }
}
impl std::error::Error for ValueBoundary {}

// These are the actual fixed-message throws in Preconditions/Objects.requireNonNull. No
// arbitrary value is rendered here, and no producer exception is converted to a String.
fn exception(class: &'static str, message: &'static str) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    let readout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, java_error: false, thread_death: false,
        runtime_exception: true,
    };
    unsafe {
        let payload = leaf::native_throwable_leaf_create(
            native_throwable_text_abi::Description::utf8(class, Some(message)),
            native_stack_trace_capture());
        CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload,
                destroy: Some(leaf::native_throwable_leaf_release), describe: readout.describe },
            thread_death: false, print_stack: readout.print_stack,
            readout: BorrowedException { context: payload, operations: readout },
        })
    }
}
fn transport(error: binder::StatusCode) -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(error.into())
}
fn returned(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn id_units<'a>(data: *const u16, len: usize, present: bool,
    message: &'static str) -> Result<&'a [u16], CallbackFailure> {
    if !present || len == 0 {
        return Err(exception("java.lang.IllegalArgumentException", message));
    }
    Ok(std::slice::from_raw_parts(data, len))
}

/// Original constructor's mContext capture occurs in the stateless SDK client first. This
/// operation then performs precisely checkStringNotEmpty(id, "id cannot be empty").
/// # Safety
/// A present nonempty ID borrows `len` initialized UTF-16 units for this call only.
// API: C:android.content.pm.ShortcutInfo.Builder#<init>(android.content.Context,String)
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_builder_new(
    id: *const u16, len: usize, present: bool,
) -> *mut c_void {
    returned(id_units(id, len, present, "id cannot be empty").map(|_| ()))
}

/// Original setIntent's single-element setIntents validation and independent clone.
/// # Safety
/// `input` is a scratch AParcel containing Option<NativeIntent>; `output` is empty/writable.
/// No parcel, Intent or caller-owned value reference is retained by this owner operation.
// API: M:android.content.pm.ShortcutInfo.Builder#setIntent(android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_builder_set_intent(
    input: *mut c_void, output: *mut c_void,
) -> *mut c_void {
    returned((|| {
        let source = BorrowedParcel::from_raw(input.cast())
            .ok_or_else(|| transport(binder::StatusCode::UNEXPECTED_NULL))?;
        let intent: Option<NativeIntent> = source.read().map_err(transport)?;
        let intent = intent.ok_or_else(|| exception("java.lang.NullPointerException",
            "intents cannot contain null"))?;
        if intent.r#action.is_none() {
            return Err(exception("java.lang.NullPointerException", "intent's action must be set"));
        }
        let mut target = BorrowedParcel::from_raw(output.cast())
            .ok_or_else(|| transport(binder::StatusCode::UNEXPECTED_NULL))?;
        target.write(&intent).map_err(transport)
    })())
}

/// Original partial ShortcutInfo construction: user, checked/safe ID, package, cloned
/// Intent/persistable extras, unset rank, and finally updateTimestamp. Inline Intent extras
/// are the existing wire owner's lossless representation of the original parallel bundles.
/// # Safety
/// `context` borrows the selected original Context SDK view; ID follows the constructor
/// contract. `input` contains Vec<NativeIntent>; `output` is an empty scratch AParcel.
// API: M:android.content.pm.ShortcutInfo.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_builder_build(
    context: *const Context, id: *const u16, len: usize, present: bool,
    input: *mut c_void, output: *mut c_void,
) -> *mut c_void {
    returned((|| {
        let context = &*context;
        let user = (context.user_id)(context.object.as_ptr());
        let units = id_units(id, len, present, "Shortcut ID must be provided")?;
        let safe = &units[..units.len().min(1000)];
        let id = String::from_utf16(safe)
            .map_err(|_| CallbackFailure::new(ValueBoundary::UnpairedIdSurrogate))?;
        let package = context.package_name();
        let source = BorrowedParcel::from_raw(input.cast())
            .ok_or_else(|| transport(binder::StatusCode::UNEXPECTED_NULL))?;
        let intents: Vec<NativeIntent> = source.read().map_err(transport)?;
        for intent in &intents {
            for value in &intent.r#extras {
                // Existing wire primitive forms accepted by PersistableBundle. Bytes are
                // not silently dropped/coerced: its original value.toString throw producer
                // is a separate conditional boundary, not an invented IllegalArgument text.
                if !matches!(value.r#kind, 0 | 1 | 2 | 3 | 5) {
                    return Err(CallbackFailure::new(ValueBoundary::PersistableExtrasKind(value.r#kind)));
                }
            }
        }
        let defaults = NativeShortcutInfo::default();
        let info = NativeShortcutInfo {
            r#userId: user,
            r#id,
            r#packageName: package,
            r#intents,
            r#rank: i32::MAX, // RANK_NOT_SET; updateShortcuts accepts partial information.
            r#lastChangedTimestamp: native_system_time::current_time_millis(),
            ..defaults
        };
        let mut target = BorrowedParcel::from_raw(output.cast())
            .ok_or_else(|| transport(binder::StatusCode::UNEXPECTED_NULL))?;
        target.write(&info).map_err(transport)
    })())
}
