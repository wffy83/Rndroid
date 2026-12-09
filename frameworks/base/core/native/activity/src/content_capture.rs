// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity's original ContentCapture notification guard and trace boundary.
//! The application's UID and its SAME Context's optional manager are evaluated
//! at the original call; an absent Native manager is not itself a null result.
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::ActivityBaseReference;
use native_handler_runtime::CallbackFailure;

pub(super) const START: i32 = 1;
pub(super) const RESUME: i32 = 2;
pub(super) const PAUSE: i32 = 3;
pub(super) const STOP: i32 = 4;
const TRACE_TAG_ACTIVITY_MANAGER: u64 = 1 << 6;

impl ActivityBaseReference {
    /// Original private getContentCaptureManager, including the Activity's
    /// cached non-null field and its inherited Context service delegate.
    /// # Safety
    /// The same Activity/component is rooted on its original MAIN caller.
    unsafe fn content_capture_manager(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        let uid = native_process_uid::my_uid();
        // UserHandle.isApp, not manifest system-app flags or UserHandle.isCore.
        if uid < 0 || !(10_000..=19_999).contains(&(uid % 100_000)) { return Ok(None); }
        let cached = self.0.content_capture_manager.lock()
            .unwrap_or_else(|error| error.into_inner()).clone();
        if cached.is_some() { return Ok(cached.map(native_application_abi::SharedReference::into_reference)); }
        let callback = self.paired_callback()?;
        // Activity.getSystemService first checks its virtual getBaseContext;
        // ContextThemeWrapper then evaluates that getter again to delegate.
        if callback.get_base_context()?.is_none() {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "System services not available to Activities before onCreate()"
                    .to_utf16_vec())));
        }
        let base = callback.get_base_context()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = self.0.context.content_capture_manager_for_base(base.as_reference())?;
        let previous = std::mem::replace(&mut *self.0.content_capture_manager.lock()
            .unwrap_or_else(|error| error.into_inner()), manager.as_ref().map(|manager|
                native_application_abi::SharedReference::from_owned(manager.clone())));
        drop(previous);
        Ok(manager)
    }

    /// # Safety
    /// Original MAIN lifecycle caller retains this same Activity/component.
    pub(super) unsafe fn notify_content_capture(&self, event: i32) -> Result<(), CallbackFailure> {
        // Activity.java1256 evaluates mComponent.toShortString before the try/finally,
        // but only with the actual trace tag enabled. Trace end is unconditional finally.
        if native_trace_client::is_tag_enabled(TRACE_TAG_ACTIVITY_MANAGER) {
            let name = match event { START => "START".to_owned(), RESUME => "RESUME".to_owned(),
                PAUSE => "PAUSE".to_owned(), STOP => "STOP".to_owned(),
                _ => format!("UNKNOW-{event}") };
            let label = format!("notifyContentCapture({name}) for {}", self.component()?.to_short_string());
            native_trace_client::trace_begin(TRACE_TAG_ACTIVITY_MANAGER, Some(&label));
        }
        let result = (|| {
            let Some(_manager) = self.content_capture_manager()? else { return Ok(()); };
            // A real non-null manager must reach its original session owner.
            // The optional fetcher's null paths do not fabricate that receiver.
            Err(CallbackFailure::new(ManagerLifecycleUnpaired))
        })();
        native_trace_client::trace_end(TRACE_TAG_ACTIVITY_MANAGER);
        result
    }
}

#[derive(Debug)]
struct ManagerLifecycleUnpaired;
impl std::fmt::Display for ManagerLifecycleUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity's non-null ContentCaptureManager lifecycle receiver is not paired")
    }
}
impl std::error::Error for ManagerLifecycleUnpaired {}
