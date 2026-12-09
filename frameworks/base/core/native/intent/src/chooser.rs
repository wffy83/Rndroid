// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! The original Chooser Intent retains its actual target and title.

use super::Utf16Intent;
use crate::native_bundle_object::BundleReference;
use crate::native_intent::clip_data::ClipData;
use crate::native_spannable::{sdk::resident_from_reference, TextRef};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, PoisonError}};

pub(super) const EXTRA_INTENT: &str = "android.intent.extra.INTENT";
pub(super) const EXTRA_INITIAL_INTENTS: &str = "android.intent.extra.INITIAL_INTENTS";
pub(crate) const EXTRA_INTENT_UNITS: &[u16] = crate::native_view::declaration_name!("android.intent.extra.INTENT");
const TITLE: &str = "android.intent.extra.TITLE";
const GRANT_FLAGS: u32 = 0xc3;

fn create(target: Arc<Mutex<Utf16Intent>>, title: Option<TextRef>) -> Result<Utf16Intent, CallbackFailure> {
    let extras = BundleReference::new();
    extras.put_intent(EXTRA_INTENT, target.clone())?;
    if let Some(title) = title { extras.put_char_sequence(TITLE, title)?; }
    let mut chooser = Utf16Intent { extras: Some(extras), ..Default::default() };
    chooser.value.action = Some(crate::native_view::declaration_name!("android.intent.action.CHOOSER").to_vec());
    let (flags, clip, data, mime_type) = {
        let target = target.lock().unwrap_or_else(PoisonError::into_inner);
        let flags = target.value.flags & GRANT_FLAGS;
        if flags == 0 { return Ok(chooser); }
        let clip = target.clip_data.clone();
        let data = target.value.data_uri.as_ref().filter(|_| clip.is_none()).cloned();
        let mime_type = data.as_ref().and(target.value.mime_type.as_ref()).cloned();
        (flags, clip, data, mime_type)
    };
    chooser.clip_data = match (clip, data) {
        (Some(clip), _) => Some(clip),
        (None, Some(data)) => Some(Arc::new(ClipData::for_chooser_uri(data, mime_type)?)),
        (None, None) => None,
    };
    if chooser.clip_data.is_some() { chooser.value.flags |= flags; }
    Ok(chooser)
}

/// # Safety
/// The target and optional title are live synchronous loans and `output` accepts an owned Intent.
// API: M:android.content.Intent#createChooser(android.content.Intent,CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_create_chooser(
    target: *const Reference,
    title: *const Reference,
    output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let target = unsafe { super::loan(target)? };
        let title = unsafe { title.as_ref() }.map(resident_from_reference).transpose()?;
        let chooser = create(target, title)?;
        unsafe { output.write(super::reference(chooser)); }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
