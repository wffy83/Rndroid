// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CallLog startup shadow synchronization and the internal picture-list
//! call. Queries/Cursors, typed Bundle values and UnixDirectoryStream stay shared.
use super::call_log_provider::CallLogProvider;
use native_content_provider_image_abi as image;
use native_content_types::{ContentArguments, ContentValue};
use native_database_cursor_client::{dispatch_failure, CursorError, Failure};
use native_handler_runtime::CallbackFailure;
use native_nio_file_client::{DirectoryStream, Path};
use native_uri_client::Uri;
use std::{ffi::c_void, ptr, sync::Arc};

const GET_PICTURES: &str = "com.android.providers.contacts.GET_CALL_COMPOSER_IMAGE_URIS";
const SINCE: &str = "com.android.providers.contacts.extras.SINCE_DATE";
const SHADOW: &str = "com.android.providers.contacts.extras.IS_SHADOW";
const ALL_USERS: &str = "com.android.providers.contacts.extras.ALL_USERS_ONLY";
const RESULT_URIS: &str = "com.android.provider.contacts.extras.EXTRA_RESULT_URIS";
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn required<T>(value: Option<T>) -> Result<T, CallbackFailure> {
    value.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

pub(crate) fn sync_entries(provider: &Arc<CallLogProvider>) -> Result<(), CallbackFailure> {
    if provider.is_shadow() {
        return Ok(());
    }
    let manager = required(
        provider
            .context()?
            .user_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?,
    )?;
    let user = manager.process_user_id();
    if manager
        .has_user_restriction_for_user("no_outgoing_calls", user)
        .map_err(native_context_sdk::Error::into_callback_failure)?
    {
        return Ok(());
    }
    let info = manager
        .get_user_info(user)
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    if !info.map_or(false, |info| {
        !native_context_sdk::user_info_is_managed_profile(&info)
    }) {
        return Ok(());
    }
    if manager
        .is_system_user()
        .map_err(native_context_sdk::Error::into_callback_failure)?
    {
        sync_from(provider, 0, true, false)
    } else {
        sync_from(provider, 0, false, true)?;
        sync_from(provider, user, true, false)
    }
}
fn sync_from(
    provider: &Arc<CallLogProvider>,
    user: i32,
    shadow: bool,
    all_users: bool,
) -> Result<(), CallbackFailure> {
    let source = Uri::parse(Some(&units(if shadow {
        "content://call_log_shadow/calls"
    } else {
        "content://call_log/calls"
    })))?;
    let last = super::call_log_copy::last_sync_time(provider.helper()?.as_ref(), shadow)?;
    let source = required(native_content_provider_client::maybe_add_user_id(
        Some(&source),
        user,
    )?)?;
    let resolver = provider
        .context()?
        .content_resolver()
        .map_err(native_context_sdk::Error::into_callback_failure)?
        .resolver_client();
    let mut selection = units("((type != 4)) AND (date> ?)");
    if all_users {
        selection.extend(units(" AND (add_for_all_users=1)"));
    }
    let projection: Vec<_> = [
        "number",
        "presentation",
        "type",
        "features",
        "date",
        "duration",
        "data_usage",
        "subscription_component_name",
        "subscription_id",
        "priority",
        "subject",
        "composer_photo_uri",
        "add_for_all_users",
    ]
    .into_iter()
    .map(units)
    .collect();
    let borrowed: Vec<_> = projection
        .iter()
        .map(|value| Some(value.as_slice()))
        .collect();
    let cursor = resolver
        .query(
            &source,
            Some(&borrowed),
            Some(&selection),
            Some(&[Some(&units(&last.to_string()))]),
            Some(&units("date ASC")),
        )
        .map_err(CursorError::into_callback_failure)?;
    let Some(cursor) = cursor else { return Ok(()); };
    let result = super::call_log_copy::copy_entries_from_cursor(
        provider.helper()?.as_ref(),
        &cursor,
        last,
        shadow,
    );
    cursor.close().map_err(CursorError::into_callback_failure)?;
    let newest = result?;
    if shadow {
        resolver
            .delete(
                &source,
                Some(&units("date<= ?")),
                Some(&[Some(&units(&newest.to_string()))]),
            )
            .map_err(CursorError::into_callback_failure)?;
    }
    match sync_pictures(provider, user, shadow, all_users, last) {
        Err(original) if native_throwable_sdk::is_exception(&original) => {
            // Original intentionally concatenates pw.toString, NOT w.toString.
            // The shared SDK still performs the real printStackTrace first.
            let writer_text = native_print_writer_output_sdk::print_stack_and_to_string(&original)?;
            let mut message = units("Caught exception syncing call composer pics: ");
            message.extend(native_throwable_sdk::callback_failure_to_string(&original)?);
            message.push(10);
            message.extend(writer_text);
            native_log_output::error_nullable(
                native_log_output::MAIN,
                Some(&units("CallLogProvider")),
                Some(&message),
            )?;
            Ok(())
        }
        result => result,
    }
}
fn sync_pictures(
    provider: &CallLogProvider,
    user: i32,
    shadow: bool,
    all_users: bool,
    last: i64,
) -> Result<(), CallbackFailure> {
    provider.log(4, &format!("Syncing call composer pics -- source user={user}, isShadow={shadow}, forAllUser={all_users}"))?;
    let resolver = provider
        .context()?
        .content_resolver()
        .map_err(native_context_sdk::Error::into_callback_failure)?
        .resolver_client();
    let mut extras = ContentArguments::default();
    extras.0.insert(SINCE.into(), ContentValue::Integer(last));
    extras
        .0
        .insert(ALL_USERS.into(), ContentValue::Boolean(all_users));
    extras
        .0
        .insert(SHADOW.into(), ContentValue::Boolean(shadow));
    let uri = Uri::parse(Some(&units(if shadow {
        "content://call_log_shadow/call_composer"
    } else {
        "content://call_log/call_composer"
    })))?;
    let uri = required(native_content_provider_client::maybe_add_user_id(
        Some(&uri),
        user,
    )?)?;
    let result = resolver
        .call(&uri, GET_PICTURES, None, Some(&extras))
        .map_err(native_content_error::ContentError::into_callback_failure)?;
    let result = result.and_then(|result| result.values);
    let Some(result) = result.filter(|result| result.0.contains_key(RESULT_URIS)) else {
        provider.log(6, "Failed to sync call composer pics -- invalid return from call()")?;
        return Ok(());
    };
    let uris = native_content_resolver_sdk::bundle_parcelable_array_list(&result, RESULT_URIS)?;
    let uris = match uris {
        Some(uris) => uris,
        None => {
            provider.log(4, "Syncing call composer pics -- got null")?;
            return Err(native_throwable_sdk::null_pointer_failure());
        }
    };
    if !uris.is_empty() {
        return Err(boundary(
            "CallLog positive composer-picture copy/openFile is not paired",
        ));
    }
    provider.log(4, "Syncing call composer pics -- got []")?;
    Ok(())
}
fn picture_directory(
    provider: &CallLogProvider,
    shadow: bool,
    all_users: bool,
) -> Result<Path, CallbackFailure> {
    let mut context = provider.context()?;
    if shadow {
        context = context
            .create_device_protected_storage_context()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
    }
    let file = context
        .files_directory_path()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    let file = native_file_path_client::FilePath::new(Some(&file))
        .map_err(super::photo_store::path_failure)?;
    let path = Path::from_file(&file)?.resolve(Some(&units("call_composer_pics")))?;
    if !path.is_directory()? {
        path.create_directory()?;
    }
    if !all_users {
        return Ok(path);
    }
    let path = path.resolve(Some(&units("all_users")))?;
    if !path.is_directory()? {
        path.create_directory()?;
    }
    Ok(path)
}
fn call(
    provider: &CallLogProvider,
    method: &str,
    extras: Option<&ContentArguments>,
) -> Result<Option<ContentArguments>, CallbackFailure> {
    provider.log(4, "Fetching list of Uris to sync")?;
    extern "C" {
        fn native_binder_process_get_calling_uid() -> u32;
    }
    if native_process_uid::my_uid() % 100_000
        != unsafe { native_binder_process_get_calling_uid() } as i32 % 100_000
    {
        return Err(native_throwable_sdk::security_message(Some(&units(
            "call() functionality reserved for internal use by the call log.",
        ))));
    }
    if method != GET_PICTURES {
        return Err(native_throwable_sdk::unsupported_operation_message(Some(
            &units(&format!("Invalid method passed to call(): {method}")),
        )));
    }
    let extras = required(extras)?;
    for (key, error) in [
        (SINCE, "SINCE_DATE required"),
        (SHADOW, "IS_SHADOW required"),
        (ALL_USERS, "ALL_USERS_ONLY required"),
    ] {
        if !extras.0.contains_key(key) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &units(error),
            )));
        }
    }
    let shadow = native_content_resolver_sdk::bundle_boolean(extras, SHADOW, false)?;
    let all_users = native_content_resolver_sdk::bundle_boolean(extras, ALL_USERS, false)?;
    let _since = native_content_resolver_sdk::bundle_long(extras, SINCE, 0)?;
    let result = (|| {
        let path = picture_directory(provider, shadow, all_users)?;
        let mut paths = Vec::new();
        DirectoryStream::with_filtered_entries(
            &path,
            |entry| {
                if entry.is_directory()? {
                    return Ok(false);
                }
                Err(boundary(
                    "CallLog composer-file creationTime filter is not paired",
                ))
            },
            |entry| {
                paths.push(entry.clone());
                Ok(())
            },
        )?;
        if !paths.is_empty() {
            return Err(boundary(
                "CallLog positive composer-path URI mapping is not paired",
            ));
        }
        // Construct and consume the real shared Bundle/List even when iteration
        // yielded zero entries. A local result retains this same list object.
        let bundle = native_bundle_object_client::Bundle::new();
        bundle.put_parcelable_list(Some(RESULT_URIS), Some(&[]))?;
        let list = required(bundle.get_parcelable_array_list(Some(RESULT_URIS))?)?;
        provider.log(4, "Will sync following Uris:[]")?;
        let mut result = ContentArguments::default();
        result
            .0
            .insert(RESULT_URIS.into(), ContentValue::ParcelableList(list));
        Ok(Some(result))
    })();
    match result {
        Err(original)
            if native_throwable_sdk::has_catch_membership(
                &original,
                native_throwable_sdk::CatchMembership::IOException,
            ) =>
        {
            let mut message = units("IOException while trying to fetch URI list: ");
            message.extend(native_throwable_sdk::callback_failure_to_string(&original)?);
            native_log_output::error_nullable(
                native_log_output::MAIN,
                Some(&units("CallLogProvider")),
                Some(&message),
            )?;
            Ok(None)
        }
        other => other,
    }
}
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle)
pub(crate) unsafe fn dispatch_call(
    provider: &Arc<CallLogProvider>,
    _attribution: *const image::Attribution,
    input: *const image::Call,
    output: *mut c_void,
    receive: image::CallReceiver,
) -> Failure {
    let result = (|| {
        let input = input
            .as_ref()
            .ok_or_else(|| boundary("missing CallLog.call arguments"))?;
        let method = image::string(input.method).map_err(boundary)?;
        let extras =
            image::arguments(input.extras, input.extras_len, input.has_extras).map_err(boundary)?;
        let result = call(provider, &method, extras.as_ref())?;
        let view = image::BundleView::new(result.as_ref());
        let (values, values_len, present) = view.entries();
        let result = image::CallResult {
            values,
            values_len,
            has_values: present,
            generation: 0,
        };
        receive(output, if present { &result } else { ptr::null() });
        Ok(())
    })();
    result.map_or_else(dispatch_failure, |_| Failure::success())
}
