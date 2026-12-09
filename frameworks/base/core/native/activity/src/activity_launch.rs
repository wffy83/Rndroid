// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Shared IActivityTaskManager.startActivity client for Activity and ContextImpl.
use binder::{
    binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION},
    SpIBinder,
};
use native_binder_failure_sdk::{self as wire, status_to_callback_failure};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;

/// Original startActivity result classification used by MenuItem's declared exception catch.
pub enum StartActivityError {
    /// The system could not resolve the Intent or its explicit component.
    ActivityNotFound(CallbackFailure),
    /// A different original Activity launch failure.
    Failure(CallbackFailure),
}

impl From<CallbackFailure> for StartActivityError {
    fn from(failure: CallbackFailure) -> Self {
        Self::Failure(failure)
    }
}

impl StartActivityError {
    pub(super) fn into_failure(self) -> CallbackFailure {
        match self {
            StartActivityError::ActivityNotFound(failure)
            | StartActivityError::Failure(failure) => failure,
        }
    }
}

pub(crate) struct StartActivityRequest<'a> {
    pub(crate) thread: SpIBinder,
    pub(crate) calling_package: Option<&'a [u16]>,
    pub(crate) attribution: Option<&'a [u16]>,
    pub(crate) result_to: Option<SpIBinder>,
    pub(crate) result_who: Option<&'a [u16]>,
    pub(crate) resolved_type: Option<&'a [u16]>,
    pub(crate) description: &'a str,
    pub(crate) explicit_component: Option<&'a str>,
    pub(crate) options: Option<&'a crate::native_bundle_object::BundleReference>,
}

impl StartActivityRequest<'_> {
    pub(crate) fn start(
        self,
        write_intent: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>,
    ) -> Result<(), StartActivityError> {
        let service = crate::native_framework_service_manager::get_service("activity_task")
            .map_err(CallbackFailure::new)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let descriptor = crate::native_view::declaration_name!("android.app.IActivityTaskManager");
        let reply = wire::transact_with_descriptor(
            &service,
            descriptor,
            FIRST_CALL_TRANSACTION,
            0,
            true,
            |mut data| {
                data.write(&Some(self.thread))
                    .map_err(|error| status_to_callback_failure(error.into()))?;
                wire::write_string(&mut data, self.calling_package)?;
                wire::write_string(&mut data, self.attribution)?;
                wire::write_int(&mut data, 1)?;
                write_intent(&mut data)?;
                wire::write_string(&mut data, self.resolved_type)?;
                data.write(&self.result_to)
                    .map_err(|error| status_to_callback_failure(error.into()))?;
                wire::write_string(&mut data, self.result_who)?;
                wire::write_int(&mut data, -1)?; // requestCode
                wire::write_int(&mut data, 0)?; // startFlags
                wire::write_int(&mut data, 0)?; // ProfilerInfo
                wire::write_int(&mut data, i32::from(self.options.is_some()))?;
                if let Some(options) = self.options {
                    options.write_to_parcel(&mut data, 0)?;
                }
                Ok(())
            },
        )
        .map_err(|error| error.failure)?;
        let data = reply
            .parcel
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let data = data.borrowed_ref();
        wire::read_exception(data).map_err(|error| error.failure)?;
        let result = data
            .read::<i32>()
            .map_err(|error| status_to_callback_failure(error.into()))?;
        check_start_result(result, self.description, self.explicit_component)
    }
}

fn check_start_result(
    result: i32,
    description: &str,
    explicit_component: Option<&str>,
) -> Result<(), StartActivityError> {
    if !(-100..=-1).contains(&result) {
        return Ok(());
    }
    let android_runtime = |message: &str| {
        native_throwable_sdk::runtime_exception_declared_message(
            "android.util.AndroidRuntimeException",
            Some(&message.to_utf16_vec()),
        )
    };
    let failure = match result {
        -92 | -91 => {
            let message = match explicit_component {
                Some(component) => format!(
                    "Unable to find explicit activity class {component}; have you declared this activity in your AndroidManifest.xml, or does your intent not match its declared <intent-filter>?"
                ),
                None => format!("No Activity found to handle {description}"),
            };
            return Err(StartActivityError::ActivityNotFound(
                native_throwable_sdk::runtime_exception_declared_message(
                    "android.content.ActivityNotFoundException",
                    Some(&message.to_utf16_vec()),
                ),
            ));
        }
        -94 => native_throwable_sdk::security_message(Some(
            &format!("Not allowed to start activity {description}").to_utf16_vec(),
        )),
        -93 => android_runtime("FORWARD_RESULT_FLAG used while also requesting a result"),
        -95 => native_throwable_sdk::illegal_argument_message(Some(
            crate::native_view::declaration_name!("PendingIntent is not an activity"),
        )),
        -97 => native_throwable_sdk::security_message(Some(
            &format!("Starting under voice control not allowed for: {description}").to_utf16_vec(),
        )),
        -99 => native_throwable_sdk::illegal_state_message(Some(
            crate::native_view::declaration_name!(
                "Session calling startVoiceActivity does not match active session"
            ),
        )),
        -100 => native_throwable_sdk::illegal_state_message(Some(
            crate::native_view::declaration_name!(
                "Cannot start voice activity on a hidden session"
            ),
        )),
        -89 => native_throwable_sdk::illegal_state_message(Some(
            crate::native_view::declaration_name!(
                "Session calling startAssistantActivity does not match active session"
            ),
        )),
        -90 => native_throwable_sdk::illegal_state_message(Some(
            crate::native_view::declaration_name!(
                "Cannot start assistant activity on a hidden session"
            ),
        )),
        -96 => android_runtime(&format!("Activity could not be started for {description}")),
        _ => android_runtime(&format!(
            "Unknown error code {result} when starting {description}"
        )),
    };
    Err(StartActivityError::Failure(failure))
}

use crate::{
    native_activity_thread_runtime::NativeApplicationContext,
    native_context_theme_wrapper::BaseContext,
    native_intent_sdk_owner::{self, Utf16Intent},
    native_view::ViewContext,
};
use native_application_abi::Reference;

pub(crate) fn start_context_activity(
    context: &dyn ViewContext,
    base: &NativeApplicationContext,
    intent: &Reference,
) -> Result<(), StartActivityError> {
    let source = unsafe { native_intent_sdk_owner::original(intent)? };
    let mut intent = snapshot(&source);
    let target = context.application_target_sdk()?;
    if intent.value.flags & 0x1000_0000 == 0 && !(24..=27).contains(&target) {
        return Err(native_throwable_sdk::runtime_exception_declared_message(
            "android.util.AndroidRuntimeException",
            Some(crate::native_view::declaration_name!(
                "Calling startActivity() from outside of an Activity context requires the FLAG_ACTIVITY_NEW_TASK flag. Is this really what you want?"
            )),
        ).into());
    }
    let thread = BaseContext::application_thread(base)?;
    let attribution = base.attribution_tag().map(|tag| tag.to_utf16_vec());
    #[cfg(native_framework_libcore)]
    native_intent_sdk_owner::migrate_for_launch(&source, &mut intent)?;
    launch_original(context, &intent, thread, attribution.as_deref(), None, None, None)
}

pub(super) fn start_attached_activity(
    activity: &super::ActivityBaseReference,
    context: &dyn ViewContext,
    intent: &Reference,
    options: Option<&crate::native_bundle_object::BundleReference>,
) -> Result<(), StartActivityError> {
    let _callback = activity.paired_callback()?.as_reference();
    let source = unsafe { native_intent_sdk_owner::original(intent)? };
    let mut original = snapshot(&source);
    let thread = activity.0.context.application_thread()?;
    let attribution = activity
        .0
        .context
        .attribution_tag()?
        .map(|tag| tag.to_utf16_vec());
    let token = activity
        .activity_token()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let result_who = activity
        .0
        .attachment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .embedded_id
        .clone();
    #[cfg(native_framework_libcore)]
    native_intent_sdk_owner::migrate_for_launch(&source, &mut original)?;
    launch_original(
        context,
        &original,
        thread,
        attribution.as_deref(),
        Some(token),
        result_who.as_deref(),
        options,
    )
}

fn snapshot(intent: &std::sync::Mutex<Utf16Intent>) -> Utf16Intent {
    intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn launch_original(
    context: &dyn ViewContext,
    intent: &Utf16Intent,
    thread: SpIBinder,
    attribution: Option<&[u16]>,
    result_to: Option<SpIBinder>,
    result_who: Option<&[u16]>,
    options: Option<&crate::native_bundle_object::BundleReference>,
) -> Result<(), StartActivityError> {
    let value = &intent.value;
    let explicit = value
        .component
        .as_ref()
        .map(|value| value.as_utf16_component())
        .transpose()?;
    let package_name = context.package_name()?;
    let requested_package = explicit
        .as_ref()
        .map(|name| name.package_utf16())
        .or(value.package_name.as_deref());
    let leaving = requested_package.is_none() || requested_package != package_name.as_deref();
    prepare_to_leave(intent, leaving, 0)?;
    let resolved_type = resolve_type(context, intent, explicit.as_ref())?;
    let name = explicit.as_ref().map(|name| {
        format!(
            "{}/{}",
            String::from_utf16_lossy(name.package_utf16()),
            String::from_utf16_lossy(name.class_utf16())
        )
    });
    let description = describe(intent, name.as_deref());
    let package = context.op_package_name()?;
    StartActivityRequest {
        thread,
        calling_package: package.as_deref(),
        attribution,
        result_to,
        result_who,
        resolved_type: resolved_type.as_deref(),
        description: &description,
        explicit_component: name.as_deref(),
        options,
    }
    .start(|data| native_intent_sdk_owner::write_original_intent(intent, data))
}

fn resolve_type(
    context: &dyn ViewContext,
    intent: &Utf16Intent,
    component: Option<&crate::native_intent::Utf16ComponentName>,
) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let value = &intent.value;
    if let Some(mime) = &value.mime_type {
        return Ok(Some(mime.clone()));
    }
    if let Some(component) = component {
        let uid = unsafe { libc::getuid() };
        if matches!(uid, 0 | 1000)
            || crate::native_activity_thread_current_abi::current_package_name().as_deref()
                == Some(component.package_utf16())
        {
            return Ok(None);
        }
    }
    let Some(uri) = value
        .data_uri
        .as_ref()
        .filter(|uri| uri.scheme() == Some(crate::native_view::declaration_name!("content")))
    else {
        return Ok(None);
    };
    let resolver = unsafe {
        crate::native_content_runtime::ContentResolverClient::from_owned(
            context.content_resolver()?,
        )
    }
    .local_owner()
    .map_err(crate::native_content_runtime::ContentError::into_callback_failure)?;
    resolver.get_type_utf16(uri)
}

fn describe(intent: &Utf16Intent, component: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(action) = &intent.value.action {
        parts.push(format!("act={}", String::from_utf16_lossy(action)));
    }
    if let Some(component) = component {
        parts.push(format!("cmp={component}"));
    }
    format!("Intent {{ {} }}", parts.join(" "))
}

fn prepare_to_leave(intent: &Utf16Intent, leaving_package: bool, depth: usize) -> Result<(), CallbackFailure> {
    if depth >= crate::native_intent::PARCEL_NESTING_LIMIT {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Intent nesting exceeds the Parcel limit".encode_utf16().collect::<Vec<_>>())));
    }
    if let Some(extras) = &intent.extras {
        extras.set_allow_fds(false);
    }
    if let Some(nested) = &intent.selector {
        prepare_to_leave(nested, leaving_package, depth + 1)?;
    }
    #[cfg(native_framework_libcore)]
    if let Some(clip) = &intent.clip_data {
        for item in clip.items() {
            if let Some(nested) = item.intent() {
                let nested = nested.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                prepare_to_leave(&nested, leaving_package, depth + 1)?;
            }
            if let Some(uri) = item.uri().filter(|_| leaving_package) {
                check_uri_exposure(uri, intent.value.flags, "ClipData.Item.getUri()", None)?;
            }
        }
    }
    if let Some(nested) = &intent.original_intent {
        prepare_to_leave(nested, leaving_package, depth + 1)?;
    }
    #[cfg(native_framework_libcore)]
    if let Some(target) = intent.extras.as_ref().and_then(|extras|
        extras.resident_intent(native_intent_sdk_owner::EXTRA_INTENT_UNITS)) {
        prepare_to_leave(&snapshot(&target), leaving_package, depth + 1)?;
    }
    if leaving_package {
        if let (Some(action), Some(uri)) = (&intent.value.action, &intent.value.data_uri) {
            check_uri_exposure(uri, intent.value.flags, "Intent.getData()",
                Some(&String::from_utf16_lossy(action)))?;
        }
    }
    Ok(())
}

fn check_uri_exposure(uri: &crate::native_uri::Uri, flags: u32, location: &str,
    action: Option<&str>) -> Result<(), CallbackFailure> {
    use crate::native_strictmode_runtime::{
        NativeStrictMode, NativeStrictModeVmError, DETECT_VM_CONTENT_URI_WITHOUT_PERMISSION,
        DETECT_VM_FILE_URI_EXPOSURE,
    };
    match uri.scheme() {
        Some(scheme) if scheme == crate::native_view::declaration_name!("file") => {
            let ignored = matches!(
                action,
                Some("android.intent.action.MEDIA_REMOVED"
                    | "android.intent.action.MEDIA_UNMOUNTED"
                    | "android.intent.action.MEDIA_CHECKING"
                    | "android.intent.action.MEDIA_NOFS"
                    | "android.intent.action.MEDIA_MOUNTED"
                    | "android.intent.action.MEDIA_SHARED"
                    | "android.intent.action.MEDIA_UNSHARED"
                    | "android.intent.action.MEDIA_BAD_REMOVAL"
                    | "android.intent.action.MEDIA_UNMOUNTABLE"
                    | "android.intent.action.MEDIA_EJECT"
                    | "android.intent.action.MEDIA_SCANNER_STARTED"
                    | "android.intent.action.MEDIA_SCANNER_FINISHED"
                    | "android.intent.action.MEDIA_SCANNER_SCAN_FILE"
                    | "android.intent.action.PACKAGE_NEEDS_VERIFICATION"
                    | "android.intent.action.PACKAGE_NEEDS_INTEGRITY_VERIFICATION"
                    | "android.intent.action.PACKAGE_VERIFIED"
                    | "android.intent.action.PACKAGE_ENABLE_ROLLBACK")
            );
            if !ignored
                && NativeStrictMode::vm_detection_enabled(DETECT_VM_FILE_URI_EXPOSURE)
                    .map_err(CallbackFailure::new)?
            {
                let path = uri
                    .encoded_path()
                    .as_deref()
                    .map(crate::native_uri::decode_utf16)
                    .transpose()
                    .map_err(|error| {
                        CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            error,
                        ))
                    })?;
                if path.is_some_and(|path| {
                    !path.starts_with(crate::native_view::declaration_name!("/system/"))
                }) {
                    NativeStrictMode::note_file_uri_exposed(
                        String::from_utf16_lossy(&uri.spelling()),
                        location,
                    )
                    .map_err(|failure| match failure {
                        NativeStrictModeVmError::FileUriExposureDeath(_) => {
                            native_throwable_sdk::runtime_exception_declared_message(
                                "android.os.FileUriExposedException",
                                Some(&failure.to_string().to_utf16_vec()),
                            )
                        }
                        failure => CallbackFailure::new(failure),
                    })?;
                }
            }
        }
        Some(scheme) if scheme == crate::native_view::declaration_name!("content") => {
            if flags & 3 == 0
                && !matches!(
                    action,
                    Some("android.intent.action.PROVIDER_CHANGED"
                        | "com.android.contacts.action.QUICK_CONTACT")
                )
                && NativeStrictMode::vm_detection_enabled(DETECT_VM_CONTENT_URI_WITHOUT_PERMISSION)
                    .map_err(CallbackFailure::new)?
            {
                NativeStrictMode::note_content_uri_without_permission(
                    String::from_utf16_lossy(&uri.spelling()),
                    location,
                )
                .map_err(CallbackFailure::new)?;
            }
        }
        _ => {}
    }
    Ok(())
}
