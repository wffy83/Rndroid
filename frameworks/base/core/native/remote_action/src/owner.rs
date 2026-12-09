// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/RemoteAction.java
// Copyright (C) 2016 The Android Open Source Project

//! Original RemoteAction constructor and owned API fields; no action dispatch authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_remote_action_sdk::Text;
use std::{
    ffi::c_void,
    sync::{atomic::AtomicBool, Arc},
};
struct RemoteAction {
    _icon: Reference,
    _title: Arc<Vec<u16>>,
    _description: Arc<Vec<u16>>,
    _intent: Reference,
    _enabled: AtomicBool,
    _show_icon: AtomicBool,
}
// API: C:android.app.RemoteAction#<init>(android.graphics.drawable.Icon,CharSequence,CharSequence,android.app.PendingIntent)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RemoteAction>());
}
// API: C:android.app.RemoteAction#<init>(android.graphics.drawable.Icon,CharSequence,CharSequence,android.app.PendingIntent)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RemoteAction>()));
}
unsafe fn units<'a>(data: *const u16, len: usize, present: bool) -> Option<&'a [u16]> {
    present.then(|| {
        if len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(data, len)
        }
    })
}
/// Original constructor's one combined non-null check and same Icon/PendingIntent leases.
/// Selected plain String argument values retain title/description aliasing when the same view is supplied.
/// # Safety
/// Nullable original API objects and UTF-16 inputs are synchronously borrowed; output transfers one reference.
// API: C:android.app.RemoteAction#<init>(android.graphics.drawable.Icon,CharSequence,CharSequence,android.app.PendingIntent)
#[no_mangle]
pub unsafe extern "C" fn native_remote_action_sdk_new(
    icon: *const Reference,
    title: Text,
    description: Text,
    intent: *const Reference,
    output: *mut Reference,
) -> *mut c_void {
    let result: Result<Reference, CallbackFailure> = (|| {
        let invalid = || {
            native_throwable_sdk::illegal_argument_message(Some(
                &"Expected icon, title, content description and action callback"
                    .to_utf16_vec(),
            ))
        };
        if icon.is_null() || !title.present || !description.present || intent.is_null() {
            return Err(invalid());
        }
        let title_units = units(title.units, title.len, true).expect("checked original title");
        let description_units =
            units(description.units, description.len, true).expect("checked original description");
        let title_owner = Arc::new(title_units.to_vec());
        let description_owner =
            if std::ptr::eq(title.units, description.units) && title.len == description.len {
                title_owner.clone()
            } else {
                Arc::new(description_units.to_vec())
            };
        let owner = Arc::new(RemoteAction {
            _icon: (*icon).clone(),
            _title: title_owner,
            _description: description_owner,
            _intent: (*intent).clone(),
            _enabled: AtomicBool::new(true),
            _show_icon: AtomicBool::new(true),
        });
        Ok(unsafe { Reference::from_raw_parts(
            Arc::into_raw(owner).cast(),
            retain,
            release,
        ) })
    })();
    match result {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
