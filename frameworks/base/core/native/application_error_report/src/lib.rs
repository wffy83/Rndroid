/* Copyright (C) 2008 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations.
 */
//! Original android/app/ApplicationErrorReport.java parent report and receiver selection.
//! Its static nested CrashInfo is re-exported from the same original owner's pure module.
#![allow(missing_docs)]
/// The original static nested class has one implementation in its own compilation unit.
/// This re-export keeps existing parent paths and the exact same report/error types.
pub use crate::native_application_error_report_crash_info::{BorrowedException, CallResult, CrashInfo};
#[cfg(target_os = "android")]
use std::ffi::c_void;

/// Original selected ApplicationErrorReport fields. The report is one allocation
/// retained by Intent's original Bundle; its ANR body is not serialized on put.
#[cfg(target_os = "android")]
#[derive(Default)]
pub struct ApplicationErrorReport {
    pub r#type: i32,
    pub package_name: Option<Vec<u16>>,
    pub installer_package_name: Option<Vec<u16>>,
    pub process_name: Option<Vec<u16>>,
    pub time: i64,
    pub system_app: bool,
    pub crash_info: Option<std::sync::Arc<CrashInfo>>,
    pub anr_info: Option<AnrInfo>,
}

/// Original ApplicationErrorReport.AnrInfo; null Strings remain distinct from empty.
#[cfg(target_os = "android")]
#[derive(Default)]
pub struct AnrInfo {
    pub activity: Option<Vec<u16>>,
    pub cause: Option<Vec<u16>>,
    pub info: Option<Vec<u16>>,
}

#[cfg(target_os = "android")]
impl AnrInfo {
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy::read_string16_original;
        Ok(Self { activity: read_string16_original(parcel)?,
            cause: read_string16_original(parcel)?, info: read_string16_original(parcel)? })
    }
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::{proxy::write_string16, failure::status_to_callback_failure};
        write_string16(parcel, self.activity.as_deref()).map_err(status_to_callback_failure)?;
        write_string16(parcel, self.cause.as_deref()).map_err(status_to_callback_failure)?;
        write_string16(parcel, self.info.as_deref()).map_err(status_to_callback_failure)
    }
}

#[cfg(target_os = "android")]
fn unpaired_report() -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, "ApplicationErrorReport non-ANR report body is not paired"))
}

#[cfg(target_os = "android")]
impl ApplicationErrorReport {
    /// Original stateless receiver selection, evaluated on AMS's same Context
    /// and Settings owner. A missing installer is distinct from a failed query.
    pub fn get_error_report_receiver(context: &crate::native_context_impl::NativeApplicationContext,
        settings: &crate::native_content_settings_client::NativeSettingsIntClient,
        package: &str, app_flags: i32)
        -> Result<Option<crate::native_intent::component_reference::ComponentReference>,
            native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        use crate::native_intent::{ComponentName, component_reference::ComponentReference};
        if settings.global("send_action_app_error", 0)? == 0 { return Ok(None); }
        let manager = context.package_manager()
            .map_err(native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let candidate = match manager.installer_package_name(package) {
            Ok(candidate) => candidate,
            Err(error) if native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::IllegalArgument) => None,
            Err(error) => return Err(error),
        };
        let resolve = |candidate: Option<&str>| -> Result<Option<ComponentReference>,CallbackFailure> {
            let Some(candidate) = candidate else { return Ok(None); };
            if candidate.is_empty() || candidate == package { return Ok(None); }
            let intent = crate::native_intent::Intent { action: Some("android.intent.action.APP_ERROR".into()),
                package_name: Some(candidate.to_owned()), ..crate::native_intent::Intent::default() };
            Ok(manager.resolve_activity_info(&intent, 0)?.map(|activity| {
                // Original uses candidate as ComponentName's package, not the
                // resolved activityInfo.packageName, and the true returned name.
                ComponentReference::from_component_name(&ComponentName::new(candidate, activity.name))
            }))
        };
        if candidate.is_some() {
            if let Some(receiver) = resolve(candidate.as_deref())? { return Ok(Some(receiver)); }
        }
        if app_flags & 1 != 0 {
            let candidate = crate::native_system_properties_read_sdk::get("ro.error.receiver.system.apps")?;
            if let Some(receiver) = resolve(Some(&candidate))? { return Ok(Some(receiver)); }
        }
        let candidate = crate::native_system_properties_read_sdk::get("ro.error.receiver.default")?;
        resolve(Some(&candidate))
    }

    /// Original readFromParcel order. The present ANR consumer does not acquire
    /// Crash/Battery/RunningService owners by reading a different report type.
    pub fn read_from_parcel(&mut self, parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy;
        self.r#type = proxy::read_int(parcel);
        self.package_name = proxy::read_string16_original(parcel)?;
        self.installer_package_name = proxy::read_string16_original(parcel)?;
        self.process_name = proxy::read_string16_original(parcel)?;
        self.time = proxy::read_long(parcel);
        self.system_app = proxy::read_int(parcel) == 1;
        let has_crash_info = proxy::read_int(parcel) == 1;
        match self.r#type {
            2 => {
                self.anr_info = Some(AnrInfo::read_from_parcel(parcel)?);
                self.crash_info = None;
            }
            1 if !has_crash_info => { self.crash_info = None; self.anr_info = None; },
            1 | 3 | 5 => return Err(unpaired_report()),
            _ => {},
        }
        Ok(())
    }

    /// Original Parcelable field order, including the independent hasCrashInfo
    /// word before the selected type body. A null ANR body throws at its dereference.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_binder_death::{proxy, failure::status_to_callback_failure};
        proxy::write_int(parcel, self.r#type).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel, self.package_name.as_deref()).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel, self.installer_package_name.as_deref()).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel, self.process_name.as_deref()).map_err(status_to_callback_failure)?;
        proxy::write_long(parcel, self.time).map_err(status_to_callback_failure)?;
        proxy::write_int(parcel, i32::from(self.system_app)).map_err(status_to_callback_failure)?;
        proxy::write_int(parcel, i32::from(self.crash_info.is_some())).map_err(status_to_callback_failure)?;
        match self.r#type {
            2 => self.anr_info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .write_to_parcel(parcel),
            1 if self.crash_info.is_none() => Ok(()),
            1 | 3 | 5 => Err(unpaired_report()),
            _ => Ok(()),
        }
    }

    /// Same original object, retained by the original Bundle Parcelable slot.
    pub fn parcelable(self: &std::sync::Arc<Self>) -> native_bundle_object_client::Parcelable {
        use native_bundle_object_client::{Parcelable, ParcelableReference, ParcelableOps, ParcelResult, Text};
        use std::sync::Arc;
        // API: M:android.app.ApplicationErrorReport#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn retain(value: *const c_void) -> *const c_void {
            Arc::increment_strong_count(value.cast::<ApplicationErrorReport>()); value
        }
        // API: M:android.app.ApplicationErrorReport#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn release(value: *const c_void) {
            drop(Arc::from_raw(value.cast::<ApplicationErrorReport>()));
        }
        // API: M:android.app.ApplicationErrorReport#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn class_name(_: *const c_void) -> Text {
            let name = "android.app.ApplicationErrorReport";
            Text { data: name.as_ptr(), length: name.len() }
        }
        // API: M:android.app.ApplicationErrorReport#writeToParcel(android.os.Parcel,int)
        unsafe extern "C" fn write(value: *const c_void, raw: *mut c_void, _: i32) -> ParcelResult {
            let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(raw.cast())
                .expect("original Parcelable borrowed Parcel");
            ParcelResult { status: 0, failure: (*value.cast::<ApplicationErrorReport>())
                .write_to_parcel(&mut parcel).err().map_or(std::ptr::null_mut(),
                    native_handler_runtime::CallbackFailure::into_owned_handle) }
        }
        // API: M:android.app.ApplicationErrorReport#describeContents()
        unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }
        static OPS: ParcelableOps = ParcelableOps { clone_reference: retain, release, class_name,
            write, describe_contents };
        unsafe { Parcelable::from_owned(ParcelableReference { object: Arc::into_raw(self.clone()).cast(),
            operations: &OPS }) }
    }
}
