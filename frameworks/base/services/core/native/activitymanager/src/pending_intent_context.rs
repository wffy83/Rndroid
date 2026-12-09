// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PendingIntent.getBroadcast's reached, locally constructed immutable action Intent.
//! Context operations borrow the original Context across its existing narrow ABI; the
//! PendingIntent and activity authority remain those of pending_intent_client.
#[cfg(native_framework_libcore)]
use crate::native_intent;

use super::{
    check_creation_request, NativePendingIntent, NativePendingIntentManager,
    PendingIntentClientError, PendingIntentCreateRequest, PendingIntentItem, PendingIntentKind,
    PendingIntentOptions, FLAG_IMMUTABLE, FLAG_NO_CREATE, FLAG_UPDATE_CURRENT,
};
use native_application_abi::{ContentResolver, Context};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

unsafe extern "C" fn text(output: *mut c_void, bytes: *const u8, length: usize) {
    let bytes = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(bytes, length)
    };
    *output.cast::<Option<String>>() = Some(std::str::from_utf8_unchecked(bytes).to_owned());
}
unsafe extern "C" fn nullable_text(
    output: *mut c_void,
    bytes: *const u8,
    length: usize,
    present: bool,
) {
    if present {
        text(output, bytes, length);
    }
}
struct ResolverLease(ContentResolver);
impl Drop for ResolverLease {
    fn drop(&mut self) {
        unsafe {
            (self.0.release)(self.0.data);
        }
    }
}
unsafe extern "C" fn resolver(output: *mut c_void, value: ContentResolver) {
    *output.cast::<Option<ResolverLease>>() = Some(ResolverLease(value));
}
fn content_resolver(context: &Context) -> Result<ResolverLease, CallbackFailure> {
    let (mut selected, mut original) = (None, std::ptr::null_mut());
    let code = unsafe { (context.content_resolver)(context.object.as_ptr(),
        (&mut selected as *mut Option<ResolverLease>).cast(), resolver, &mut original) };
    // Adopt the actual failure once. Any simultaneously returned resolver is independently
    // owned by this local and drops before return; neither lease is leaked or reclassified.
    if !original.is_null() {
        return Err(unsafe { CallbackFailure::from_owned_handle(original) });
    }
    if code != 0 { return Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other, "NativeBoundary: Context resolver failed without its owned failure"))); }
    selected.ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "NativeBoundary: Context resolver success omitted its original reference")))
}
fn package_name(context: &Context) -> String {
    let mut value: Option<String> = None;
    unsafe {
        (context.package_name)(
            context.object.as_ptr(),
            (&mut value as *mut Option<String>).cast(),
            text,
        );
    }
    value.expect("Context.getPackageName synchronous result")
}

pub(in crate::native_pending_intent_client) fn failure(error: PendingIntentClientError) -> CallbackFailure {
    match error {
        PendingIntentClientError::BinderFailure { cause, .. } => {
            // Preserve the original status/Throwable even if another diagnostic retains it.
            let status = Arc::try_unwrap(cause).unwrap_or_else(|cause| {
                let mut copy = binder::Status::from_ndk_fields(
                    cause.exception_code() as i32,
                    cause.raw_transaction_error(),
                    cause.service_specific_error(),
                    Some(&cause.exception_message()),
                    cause.transaction_request_size(),
                );
                if let Some(original) = cause.local_exception() {
                    copy = copy.with_local_exception(original.clone());
                }
                copy
            });
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else {
                status
            };
            native_binder_death::failure::status_to_callback_failure(status)
        }
        error => CallbackFailure::new(error),
    }
}

/// Original getBroadcast(context, requestCode, new Intent(action), FLAG_IMMUTABLE).
/// This intentionally does not admit URI, nested Intent, ClipData or FD-bearing inputs.
/// It is a creation overload, not an adapter that drops fields from an arbitrary Intent.
pub fn get_broadcast_immutable_action(
    context: &Context,
    request_code: i32,
    action: Option<&str>,
) -> Result<Option<NativePendingIntent>, CallbackFailure> {
    let intent = crate::native_intent::Intent {
        action: action.map(str::to_owned),
        ..Default::default()
    };
    get_broadcast_prepared(context, request_code, intent, FLAG_IMMUTABLE, None)
}

/// Original getBroadcastAsUser for a newly constructed action-only Intent. The caller's
/// complete flags and signed target user are preserved, independently of Context's user.
pub fn get_broadcast_as_user_action(context: &Context, request_code: i32,
    action: Option<&str>, flags: u32, user: i32)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    let intent = crate::native_intent::Intent { action: action.map(str::to_owned), ..Default::default() };
    get_broadcast_prepared(context, request_code, intent, flags, Some(user))
}

/// Built-in Countdown/Schedule/Snooze original getBroadcast with UPDATE_CURRENT|IMMUTABLE.
/// The caller passes the exact newly constructed Intent, including its package, optional
/// `repost:` data URI, foreground flag and typed Bundle extras. No custom PendingIntent record
/// or skipped `Context.getContentResolver`/ActivityManager lookup is introduced.
pub fn get_broadcast_notification_update_current(context: &Context, request_code: i32,
    intent: crate::native_intent::Intent) -> Result<Option<NativePendingIntent>, CallbackFailure> {
    if intent.mime_type.is_some() || intent.identifier.is_some() || intent.component.is_some()
        || intent.data_uri.as_deref().map_or(false, |uri| !uri.starts_with("repost:")) {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unsupported notification provider PendingIntent Intent field")));
    }
    get_broadcast_prepared(context, request_code, intent,
        FLAG_UPDATE_CURRENT | FLAG_IMMUTABLE, None)
}

/// Original NMS timeout cancellation getBroadcast with NO_CREATE|IMMUTABLE.
/// The caller constructs the original timeout URI and foreground Intent before this call;
/// the query neither adds scheduleTimeout's package/extra fields nor creates a new sender.
pub fn get_broadcast_notification_timeout_no_create(context: &Context, request_code: i32,
    intent: crate::native_intent::Intent) -> Result<Option<NativePendingIntent>, CallbackFailure> {
    if intent.mime_type.is_some() || intent.identifier.is_some() || intent.component.is_some()
        || intent.data_uri.as_deref().map_or(false, |uri| !uri.starts_with("timeout:")) {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unsupported notification timeout PendingIntent Intent field")));
    }
    get_broadcast_prepared(context, request_code, intent, FLAG_NO_CREATE | FLAG_IMMUTABLE, None)
}

fn get_broadcast_prepared(context: &Context, request_code: i32,
    intent: crate::native_intent::Intent, flags: u32, user: Option<i32>)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    get_broadcast(context, request_code, intent, flags, user, None)
}

/// Original prepared getBroadcast on the canonical packaged Intent. Keep its
/// Parcelable extras as well as the matcher view used by the PendingIntent owner.
///
/// # Safety
/// intent is a live constructor-issued Intent reference for this synchronous call.
pub unsafe fn get_broadcast_intent(context: &Context, request_code: i32,
    intent: &native_application_abi::Reference, flags: u32)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    let intent = prepare_broadcast_intent(intent)?;
    get_broadcast(context, request_code, intent.value.clone(), flags, None, Some(&intent))
}

fn intent_text(units: &[u16]) -> Result<String, CallbackFailure> {
    String::from_utf16(units).map_err(|error|
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error)))
}

fn project_component(value: &crate::native_intent_sdk_owner::ComponentReference)
    -> Result<crate::native_intent::ComponentName, CallbackFailure> {
    let package = intent_text(&value.package_utf16()?)?;
    let class = intent_text(&value.class_utf16()?)?;
    Ok(crate::native_intent::ComponentName::new(package, class))
}

unsafe fn prepare_broadcast_intent(reference: &native_application_abi::Reference)
    -> Result<crate::native_intent::ParcelledIntent, CallbackFailure> {
    let source = crate::native_intent_sdk_owner::original(reference)?;
    let (mut result, extras) = {
        let original = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if original.value.data_uri.is_some() || original.value.mime_type.is_some()
            || original.selector.is_some() || original.original_intent.is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "PendingIntent broadcast requires URI, MIME or selector preparation")));
        }
        let component = original.value.component.as_ref().map(project_component).transpose()?;
        let mut value = crate::native_intent_sdk_owner::canonical_match_value(&original, component)?;
        for category in original.value.categories.iter() {
            value.categories.insert(intent_text(category)?);
        }
        (crate::native_intent::ParcelledIntent {
            value,
            data_uri_type: original.data_uri_type,
            source_bounds: original.source_bounds,
            content_user_hint: original.content_user_hint,
            originated_from_parcel: original.originated_from_parcel,
            local_flags: original.local_flags,
            ..Default::default()
        }, original.extras.clone())
    };
    if let Some(extras) = extras {
        let mut parcel = binder::binder_impl::Parcel::new();
        extras.write_to_parcel(&mut parcel.borrowed(), 0)?;
        parcel.set_data_position(0).map_err(|status| {
            native_binder_death::failure::status_to_callback_failure(status.into())
        })?;
        result.extras = crate::native_bundle::Bundle::read_nullable_original(&parcel.borrowed())?;
    }
    Ok(result)
}

fn get_broadcast(context: &Context, request_code: i32, intent: crate::native_intent::Intent,
    flags: u32, user: Option<i32>, parcelled: Option<&crate::native_intent::ParcelledIntent>)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    let user_id = user.unwrap_or_else(|| unsafe { (context.user_id)(context.object.as_ptr()) });
    let package = package_name(context);
    // resolveTypeIfNeeded evaluates getContentResolver first. These constructor-created
    // Intents have no MIME type and only an optional non-content data URI, so
    // resolveType returns null without querying a ContentProvider.
    drop(content_resolver(context)?);
    let mut request = PendingIntentCreateRequest {
        kind: PendingIntentKind::Broadcast,
        package_name: package,
        feature_id: None,
        activity_token: None,
        result_who: None,
        request_code,
        intents: vec![PendingIntentItem {
            intent,
            owner_payload: Vec::new(),
            resolved_type: None,
        }],
        flags,
        options: PendingIntentOptions::default(),
        user_id,
    };
    check_creation_request(&request).map_err(failure)?;
    // prepareToLeaveProcess: only the constructor-created typed scalar/Uri extras represented
    // by NativeIntent are admitted; no FD, selector, ClipData or nested Intent exists here.
    // Java evaluates ActivityManager.getService() as the invocation target before its
    // context.getAttributionTag() argument. Preserve that lookup/failure ordering.
    let manager = NativePendingIntentManager::connect().map_err(failure)?;
    unsafe {
        (context.attribution_tag)(
            context.object.as_ptr(),
            (&mut request.feature_id as *mut Option<String>).cast(),
            nullable_text,
        );
    }
    if let Some(intent) = parcelled {
        use binder::Parcelable;
        let mut parcel = binder::binder_impl::Parcel::new();
        intent.write_to_parcel(&mut parcel.borrowed()).map_err(|status| {
            native_binder_death::failure::status_to_callback_failure(
                native_binder_death::proxy::parcel_write_failure(status as i32))
        })?;
        request.intents[0].owner_payload = parcel.marshal()
            .map_err(|status| native_binder_death::failure::status_to_callback_failure(status.into()))?;
    }
    manager.get_checked(request).map_err(failure)
}

/// Original IMMS getActivity(context,requestCode,new Intent(action),IMMUTABLE).
/// The same Context/user/resolver/compatibility and activity sender are consumed
/// at their original points; no UPDATE_CURRENT or alternate PI record is added.
pub fn get_activity_immutable_action(context: &Context, request_code: i32, action: Option<&str>)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    let user_id = unsafe { (context.user_id)(context.object.as_ptr()) };
    let package = package_name(context);
    let intent = crate::native_intent::Intent { action: action.map(str::to_owned), ..Default::default() };
    get_activity_prepared(context, user_id, package, request_code, intent, FLAG_IMMUTABLE)
}

/// Original PRE_BOOT `PendingIntent.getActivity(context, 0, explicit HelpTrampoline Intent,
/// FLAG_IMMUTABLE)` reached only after PackageManager.resolveActivity returned non-null.
/// This creates the actual ActivityManager PendingIntent; it does not substitute a launch URI.
pub fn get_activity_immutable_help(context: &Context)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    let user_id = unsafe { (context.user_id)(context.object.as_ptr()) };
    let package = package_name(context);
    let intent = crate::native_intent::Intent {
        component: Some(crate::native_intent::ComponentName::new(
            "com.android.settings", "com.android.settings.HelpTrampoline")),
        extra_text: Some("help_url_upgrading".to_owned()),
        ..Default::default()
    };
    get_activity_prepared(context, user_id, package, 0, intent, FLAG_IMMUTABLE)
}

/// Original Zen upgrade getActivity for its newly constructed onboarding action/flags.
/// Preserve the original Context, user, attribution and the same ActivityManager sender;
/// this finite overload does not discard a MIME/data URI from arbitrary external Intents.
pub fn get_activity_notification_update_current(context: &Context, request_code: i32,
    intent: crate::native_intent::Intent) -> Result<Option<NativePendingIntent>, CallbackFailure> {
    if intent.mime_type.is_some() || intent.data_uri.is_some() {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "notification activity PendingIntent MIME/data input is not paired")));
    }
    let user_id = unsafe { (context.user_id)(context.object.as_ptr()) };
    let package = package_name(context);
    get_activity_prepared(context, user_id, package, request_code, intent,
        FLAG_UPDATE_CURRENT | FLAG_IMMUTABLE)
}

fn get_activity_prepared(context: &Context, user_id: i32, package: String,
    request_code: i32, intent: crate::native_intent::Intent, flags: u32)
    -> Result<Option<NativePendingIntent>, CallbackFailure> {
    // resolveTypeIfNeeded evaluates this same Context's ContentResolver before the mutability
    // check.  No MIME/data URI is present, so the resolved type is null without provider I/O.
    drop(content_resolver(context)?);
    get_activity_prepared_after_resolver(context,user_id,package,request_code,intent,flags)
}

fn get_activity_prepared_after_resolver(context:&Context,user_id:i32,package:String,
    request_code:i32,intent:native_intent::Intent,flags:u32)
    ->Result<Option<NativePendingIntent>,CallbackFailure>{
    let mut request = PendingIntentCreateRequest {
        kind: PendingIntentKind::Activity,
        package_name: package.clone(),
        feature_id: None,
        activity_token: None,
        result_who: None,
        request_code,
        intents: vec![PendingIntentItem {
            intent,
            owner_payload: Vec::new(),
            resolved_type: None,
        }],
        flags,
        options: PendingIntentOptions::default(),
        user_id,
    };
    check_creation_request(&request).map_err(failure)?;
    // Help's EXTRA_TEXT is a plain String; the onboarding Intent has only its action/flags.
    // Neither constructor-created input has a stream, ClipData, URI, selector or FD.
    request.package_name = package;
    let manager = NativePendingIntentManager::connect().map_err(failure)?;
    unsafe {
        (context.attribution_tag)(context.object.as_ptr(),
            (&mut request.feature_id as *mut Option<String>).cast(), nullable_text);
    }
    manager.get_checked(request).map_err(failure)
}

/// The reached callers construct an otherwise empty Intent with an explicit
/// package or component. Read that canonical owner before the actual Binder copy.
pub(super) unsafe fn get_activity_explicit_target(context:&Context,request_code:i32,
    intent:Option<&native_application_abi::Reference>,flags:u32)
    ->Result<Option<NativePendingIntent>,CallbackFailure>{
    // getActivity first evaluates Context.getUser().getIdentifier on this
    // real ContextImpl; getActivityAsUser then reads package and resolver.
    let user=unsafe{(context.user_id)(context.object.as_ptr())};
    let package=package_name(context);
    let resolver=content_resolver(context)?;
    let original=crate::native_intent_sdk_owner::original(intent.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
    let selected={
        let original=original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Exhaustive patterns intentionally force actual Intent field/layout
        // evolution to update this selected preparation rather than silently
        // dropping a new field. No API/Throwable construction runs in this loan.
        let outer=original.data_uri_type==0 && original.source_bounds.is_none()
            && original.selector.is_none() && original.content_user_hint==-2
            && original.extras.is_none() && original.original_intent.is_none()
            && !original.originated_from_parcel && original.local_flags==0;
        match &original.value{
            crate::native_intent::Intent{
                action:None,data_uri:None,mime_type:None,identifier:None,package_name,
                component,categories,flags:0,data,
                client_label:None,client_intent:None,alarm_count:None,reboot_nowait:None,time_zone:None,
                extra_uid:None,extra_user_handle:None,extra_user:None,extra_replacing:None,
                extra_removed_for_all_users:None,extra_dock_state:None,extra_hdmi_plugged_state:None,
                extra_phone_state:None,extra_distraction_restrictions:None,extra_setting_name:None,
                extra_setting_new_value:None,extra_setting_restored_from_sdk_int:None,extra_resource_type:None,
                extra_subscription_index:None,extra_slot_index:None,extra_device_type:None,
                extra_is_active:None,extra_realtime_ns:None,extra_start_reason:None,
                extra_from_home_key:None,extra_text:None,
                extra_time:None,extra_condition_id:None,extra_condition_id_uri_type:0,extra_key:None,
                extra_user_id:None,extra_automatic_zen_rule_id:None,extra_automatic_zen_rule_status:None,
                extra_input_method_id:None,extra_account_name:None,extra_account_type:None,
                extra_packages:None,extra_changed_package_list:None,extra_changed_component_name_list:None,
                extra_changed_component_name:None,extra_dont_kill_app:None,extra_from_foreground_app:None,
                extra_reason:None,extra_changed_uid_list:None,extra_app_widget_ids:None,extra_app_widget_id:None,
            } if outer && !categories.is_present() && *data == crate::native_intent::IntentData::default() =>
                Some((package_name.clone(), component.clone())),
            _=>None,
        }
    };
    drop(resolver);
    let (units, component)=selected.ok_or_else(||CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,"PendingIntent.getActivity selected Intent preparation is not paired")))?;
    let package_name=units.as_deref().map(String::from_utf16).transpose().map_err(|_|CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Unsupported,
            "PendingIntent UTF16 package Binder projection is not paired")))?;
    let component = component.as_ref().map(project_component).transpose()?;
    // This is only the original Binder copy of the verified selected value;
    // the caller's mutable Intent allocation remains the canonical owner above.
    let value=crate::native_intent::Intent{package_name,component,..Default::default()};
    get_activity_prepared_after_resolver(context,user,package,request_code,value,flags)
}

/// Original getActivityAsUser for the reached newly constructed chooser and
/// nonnull creator options. Nested extras stay in the Intent owner's exact
/// Parcelable body, not in a replacement PendingIntent-local extras map.
pub fn get_activity_as_user(context:&Context,request_code:i32,
    intent:&crate::native_intent::ParcelledIntent,flags:u32,options:Option<&crate::native_bundle::Bundle>,user_id:i32)
    ->Result<Option<NativePendingIntent>,CallbackFailure> {
    if intent.value.mime_type.is_some() || intent.value.data_uri.is_some()
        || intent.selector.is_some() || intent.original_intent.is_some() {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "PendingIntent.getActivityAsUser MIME/URI/selector preparation is not paired")));
    }
    let package=package_name(context);
    drop(content_resolver(context)?);
    let mut request=PendingIntentCreateRequest {
        kind:PendingIntentKind::Activity,package_name:package,feature_id:None,activity_token:None,
        result_who:None,request_code,intents:vec![PendingIntentItem {
            intent:intent.value.clone(),owner_payload:Vec::new(),resolved_type:None }],
        flags,options:PendingIntentOptions::default(),user_id,
    };
    check_creation_request(&request).map_err(failure)?;
    // This actual createChooser target has no stream, URI, ClipData or selector;
    // migrateExtraStream/prepareToLeave have no URI actions. The same manager
    // lookup still precedes getAttributionTag and Binder argument serialization.
    let manager=NativePendingIntentManager::connect().map_err(failure)?;
    unsafe { (context.attribution_tag)(context.object.as_ptr(),
        (&mut request.feature_id as *mut Option<String>).cast(),nullable_text); }
    use binder::{binder_impl::Parcel,Parcelable};
    let write_failure=|error:binder::StatusCode|native_binder_death::failure::status_to_callback_failure(
        native_binder_death::proxy::parcel_write_failure(error as i32));
    let mut payload=Parcel::new();
    intent.write_to_parcel(&mut payload.borrowed()).map_err(write_failure)?;
    request.intents[0].owner_payload=payload.marshal().map_err(|error|
        native_binder_death::failure::status_to_callback_failure(error.into()))?;
    if let Some(options)=options {
        let mut parcel=Parcel::new();
        crate::native_bundle::Bundle::write_nullable(&mut parcel.borrowed(),Some(options)).map_err(write_failure)?;
        request.options.activity_options_bundle=Some(parcel.marshal().map_err(|error|
            native_binder_death::failure::status_to_callback_failure(error.into()))?);
    }
    manager.get_checked(request).map_err(failure)
}
