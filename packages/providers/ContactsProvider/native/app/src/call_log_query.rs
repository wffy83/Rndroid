// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Real CallLog query/delete overrides used by its startup shadow synchronization.
//! Projection/grammar, Cursor and SQL execution remain in shared Framework owners.
use super::call_log_provider::CallLogProvider;
use super::selection_builder::SelectionBuilder;
use native_content_provider_image_abi as image;
use native_database_cursor_client::{dispatch_failure, Cursor, CursorError, Failure};
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{DatabaseError, QueryBuilder};
use native_uri_client::{Uri, UriMatcher};
use once_cell::sync::OnceCell;
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn boundary(value: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, value))
}
struct Globals {
    matcher: UriMatcher,
    projection: Vec<Vec<u16>>,
}
static GLOBALS: OnceCell<Result<Globals, CallbackFailure>> = OnceCell::new();
static TEST_TIME: Mutex<Option<i64>> = Mutex::new(None);
fn globals() -> Result<&'static Globals, CallbackFailure> {
    GLOBALS
        .get_or_init(|| {
            let mut matcher = UriMatcher::new(-1);
            for (authority, paths) in [
                (
                    "call_log",
                    vec![
                        ("calls", 1),
                        ("calls/#", 2),
                        ("calls/filter/*", 3),
                        ("call_composer", 4),
                        ("call_composer/*", 5),
                    ],
                ),
                (
                    "call_log_shadow",
                    vec![("calls", 1), ("call_composer", 4), ("call_composer/*", 5)],
                ),
            ] {
                for (path, code) in paths {
                    matcher.add_uri(Some(&units(authority)), Some(&units(path)), code)?;
                }
            }
            let mut projection: Vec<_> = [
                "_id",
                "number",
                "post_dial_digits",
                "via_number",
                "presentation",
                "date",
                "duration",
                "data_usage",
                "type",
                "features",
                "subscription_component_name",
                "subscription_id",
                "phone_account_hidden",
                "phone_account_address",
                "new",
                "voicemail_uri",
                "transcription",
                "transcription_state",
                "is_read",
                "name",
                "numbertype",
                "numberlabel",
                "countryiso",
                "geocoded_location",
                "lookup_uri",
                "matched_number",
                "normalized_number",
                "photo_id",
                "photo_uri",
                "formatted_number",
                "add_for_all_users",
                "last_modified",
                "call_screening_component_name",
                "call_screening_app_name",
                "block_reason",
                "missed_reason",
                "priority",
                "composer_photo_uri",
                "subject",
                "location",
                "is_call_log_phone_account_migration_pending",
            ]
            .into_iter()
            .map(units)
            .collect();
            projection.sort_by_key(|value| {
                value.iter().fold(0_i32, |hash, unit| {
                    hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
                })
            });
            Ok(Globals {
                matcher,
                projection,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn initialize_globals() -> Result<(), CallbackFailure> {
    globals().map(|_| ())
}
fn number_format(original: &CallbackFailure) -> bool {
    native_throwable_sdk::has_catch_membership(
        original,
        native_throwable_sdk::CatchMembership::NumberFormat,
    )
}
fn wrap_number(message: &[u16], original: CallbackFailure) -> CallbackFailure {
    let cause =
        native_throwable_sdk::retained_cause(&original).expect("same NumberFormatException cause");
    native_throwable_sdk::illegal_argument_message_cause(Some(message), cause)
}
fn integer_parameter(uri: &Uri, name: &str) -> Result<i32, CallbackFailure> {
    let Some(value) = uri.query_parameter(Some(&units(name)))? else { return Ok(0); };
    match native_integer_client::parse_int(Some(&value)) {
        Err(original) if number_format(&original) => {
            let mut message = units(&format!(
                "Integer required for {name} parameter but value '"
            ));
            message.extend(value);
            message.extend(units("' was found instead."));
            Err(wrap_number(&message, original))
        }
        other => other,
    }
}
fn restriction(
    provider: &CallLogProvider,
    uri: &Uri,
    selection: &mut SelectionBuilder,
    query: bool,
) -> Result<(), CallbackFailure> {
    if uri.boolean_query_parameter(Some(&units("allow_voicemails")), false)? {
        let package = provider.calling_package()?;
        if query {
            provider
                .permissions()?
                .check_read_access(package.as_deref())?;
        } else {
            provider
                .permissions()?
                .check_write_access(package.as_deref())?;
        }
    } else {
        selection.add(Some(&super::selection_builder::inequality_long("type", 4)));
    }
    Ok(())
}
fn query_for_testing(provider: &CallLogProvider, uri: &Uri) -> Result<(), CallbackFailure> {
    if !uri.boolean_query_parameter(Some(&units("query_for_testing")), false)? {
        return Ok(());
    }
    let package = provider
        .calling_package()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if package != units("com.android.providers.contacts") {
        let mut message = units("query_for_testing set from foreign package ");
        message.extend(provider.calling_package()?.unwrap_or_else(|| units("null")));
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &message,
        )));
    }
    if let Some(value) = uri.query_parameter(Some(&units("set_time_for_testing")))? {
        let time = if value == units("null") {
            None
        } else {
            Some(native_long_sdk::parse_long(Some(&value))?)
        };
        *super::contacts_provider::lock(&TEST_TIME) = time;
    }
    Ok(())
}
fn builder() -> Result<QueryBuilder, CallbackFailure> {
    let mut builder = QueryBuilder::new().map_err(CursorError::into_callback_failure)?;
    builder.set_tables(Some(&units("calls")));
    let map: Vec<_> = globals()?
        .projection
        .iter()
        .map(|value| (Some(value.as_slice()), Some(value.as_slice())))
        .collect();
    builder.set_projection_map(Some(&map));
    builder.set_strict(true);
    Ok(builder)
}
fn array_string(values: Option<&[Option<Vec<u16>>]>) -> Vec<u16> {
    let Some(values) = values else { return units("null"); };
    let mut result = units("[");
    for (index, value) in values.iter().enumerate() {
        if index != 0 {
            result.extend(units(", "));
        }
        result.extend_from_slice(value.as_deref().unwrap_or(&[110, 117, 108, 108]));
    }
    result.push(93);
    result
}
fn verbose(
    provider: &CallLogProvider,
    query: bool,
    uri: &Uri,
    projection: Option<&[Option<Vec<u16>>]>,
    selection: Option<&[u16]>,
    arguments: Option<&[Option<Vec<u16>>]>,
    order: Option<&[u16]>,
) -> Result<(), CallbackFailure> {
    if !super::call_log_provider::verbose() {
        return Ok(());
    }
    let mut message = units(if query { "query: uri=" } else { "delete: uri=" });
    message.extend(uri.spelling()?);
    if query {
        message.extend(units("  projection="));
        message.extend(array_string(projection));
    }
    message.extend(units("  selection=["));
    message.extend_from_slice(selection.unwrap_or(&[110, 117, 108, 108]));
    message.extend(units("]  args="));
    message.extend(array_string(arguments));
    if query {
        message.extend(units("  order=["));
        message.extend_from_slice(order.unwrap_or(&[110, 117, 108, 108]));
        message.push(93);
    }
    extern "C" {
        fn native_binder_process_get_calling_pid() -> i32;
        fn native_binder_process_get_calling_uid() -> u32;
    }
    message.extend(units(&format!(
        " CPID={} CUID={} User=",
        unsafe { native_binder_process_get_calling_pid() },
        unsafe { native_binder_process_get_calling_uid() } as i32
    )));
    let user = provider
        .context()?
        .user_manager()
        .map_err(native_context_sdk::Error::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .process_user_id();
    message.extend(units(&user.to_string()));
    native_log_output::verbose_nullable(
        native_log_output::MAIN,
        Some(&units("CallLogProvider")),
        Some(&message),
    )?;
    Ok(())
}
fn query(
    provider: &Arc<CallLogProvider>,
    uri: &Uri,
    projection: Option<&[Option<Vec<u16>>]>,
    selection: Option<&[u16]>,
    arguments: Option<&[Option<Vec<u16>>]>,
    order: Option<&[u16]>,
) -> Result<Option<Cursor>, CallbackFailure> {
    verbose(provider, true, uri, projection, selection, arguments, order)?;
    query_for_testing(provider, uri)?;
    provider.wait_for_access()?;
    let mut builder = builder()?;
    if !provider
        .permissions()?
        .caller_has_read_access(provider.calling_package()?.as_deref())?
    {
        builder.set_strict_grammar(true);
    }
    let mut selection = SelectionBuilder::new(selection);
    restriction(provider, uri, &mut selection, true)?;
    selection.add(Some(&super::selection_builder::equality_long(
        "phone_account_hidden",
        0,
    )));
    match globals()?.matcher.matches(uri)? {
        1 => {}
        2 => {
            let segments = uri.path_segments()?;
            let segment = segments
                .get(1)
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let id = match native_long_sdk::parse_long(Some(segment)) {
                Err(original) if number_format(&original) => {
                    let mut message = units("Invalid call id in uri: ");
                    message.extend(uri.spelling()?);
                    return Err(wrap_number(&message, original));
                }
                result => result?,
            };
            selection.add(Some(&super::selection_builder::equality_long("_id", id)));
        }
        3 => return Err(boundary("CallLog filtered-phone query is not paired")),
        _ => {
            let mut message = units("Unknown URL ");
            message.extend(uri.spelling()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &message,
            )));
        }
    }
    let limit = integer_parameter(uri, "limit")?;
    let _offset = integer_parameter(uri, "offset")?;
    if limit > 0 {
        return Err(boundary("CallLog nonzero query limit is not paired"));
    }
    let database = provider
        .helper()?
        .readable()
        .map_err(DatabaseError::into_callback_failure)?;
    let projection = projection.map(|values| {
        values
            .iter()
            .map(|value| value.as_deref())
            .collect::<Vec<_>>()
    });
    let arguments = arguments.map(|values| {
        values
            .iter()
            .map(|value| value.as_deref())
            .collect::<Vec<_>>()
    });
    let cursor = builder
        .query(
            Some(&database),
            projection.as_deref(),
            selection.build().as_deref(),
            arguments.as_deref(),
            order,
        )
        .map_err(CursorError::into_callback_failure)?;
    if let Some(cursor) = &cursor {
        provider
            .context()?
            .content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .set_cursor_notification_uri(cursor, &Uri::parse(Some(&units("content://call_log")))?)
            .map_err(CursorError::into_callback_failure)?;
    }
    Ok(cursor)
}

unsafe fn text<'a>(value: &native_content_resolver_abi::Utf16String) -> Option<&'a [u16]> {
    if value.is_null {
        None
    } else if value.len == 0 {
        Some(&[])
    } else {
        Some(std::slice::from_raw_parts(value.data, value.len))
    }
}
unsafe fn strings(
    data: *const native_content_resolver_abi::Utf16String,
    length: usize,
    present: bool,
) -> Option<Vec<Option<Vec<u16>>>> {
    if !present {
        return None;
    }
    let values = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, length)
    };
    Some(
        values
            .iter()
            .map(|value| text(value).map(<[u16]>::to_vec))
            .collect(),
    )
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
pub(crate) unsafe fn dispatch(
    provider: &Arc<CallLogProvider>,
    _attribution: *const image::Attribution,
    input: *const image::CursorQuery,
    output: *mut c_void,
    receive: image::CursorReceiver,
) -> Failure {
    let result = (|| {
        let input = input
            .as_ref()
            .ok_or_else(|| boundary("missing CallLog query"))?;
        let uri = input
            .uri
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        extern "C" {
            fn native_binder_process_get_calling_uid() -> u32;
        }
        let uid = native_binder_process_get_calling_uid() as i32;
        provider.stats.increment_query(uid)?;
        let result = query(
            provider,
            &Uri::from_reference(uri),
            strings(input.projection, input.projection_len, input.has_projection).as_deref(),
            text(&input.selection),
            strings(
                input.selection_args,
                input.selection_args_len,
                input.has_selection_args,
            )
            .as_deref(),
            text(&input.sort_order),
        );
        provider.stats.finish(uid)?;
        let cursor = result?;
        let reference = cursor.as_ref().map(Cursor::as_c_reference);
        receive(
            output,
            reference.as_ref().map_or(ptr::null(), |value| value),
            ptr::null(),
        );
        Ok(())
    })();
    result.map_or_else(dispatch_failure, |_| Failure::success())
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
pub(crate) unsafe fn dispatch_delete(
    provider: &Arc<CallLogProvider>,
    _attribution: *const image::Attribution,
    input: *const image::Delete,
    output: *mut i32,
) -> Failure {
    let result = (|| {
        let input = input
            .as_ref()
            .ok_or_else(|| boundary("missing CallLog delete"))?;
        let uri = Uri::from_reference(
            input
                .uri
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        );
        let uid = provider.mutation_uid()?;
        provider
            .stats
            .increment_insert(uid, provider.applying_batch()?)?;
        let result = delete(
            provider,
            &uri,
            text(&input.selection),
            strings(
                input.selection_args,
                input.selection_args_len,
                input.has_selection_args,
            )
            .as_deref(),
        );
        provider.stats.finish(uid)?;
        output
            .as_mut()
            .ok_or_else(|| boundary("missing CallLog delete result"))?
            .clone_from(&result?);
        Ok(())
    })();
    result.map_or_else(dispatch_failure, |_| Failure::success())
}
fn delete(
    provider: &Arc<CallLogProvider>,
    uri: &Uri,
    selection: Option<&[u16]>,
    args: Option<&[Option<Vec<u16>>]>,
) -> Result<i32, CallbackFailure> {
    verbose(provider, false, uri, None, selection, args, None)?;
    provider.wait_for_access()?;
    let mut selection = SelectionBuilder::new(selection);
    restriction(provider, uri, &mut selection, false)?;
    let read = provider
        .permissions()?
        .caller_has_read_access(provider.calling_package()?.as_deref())?;
    let database = provider
        .helper()?
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    let matched = globals()?.matcher.matches(uri)?;
    if matched == 5 {
        return Err(boundary(
            "CallLog positive composer-picture deletion is not paired",
        ));
    }
    if matched != 1 {
        let mut message = units("Cannot delete that URL: ");
        message.extend(uri.spelling()?);
        return Err(native_throwable_sdk::unsupported_operation_message(Some(
            &message,
        )));
    }
    let selection = selection.build();
    let args = args.map(|values| {
        values
            .iter()
            .map(|value| value.as_deref())
            .collect::<Vec<_>>()
    });
    // Original DbModifierWithNotification first queries affected source packages.
    let mut affected = SelectionBuilder::new(Some(&units("source_package IS NOT NULL")));
    affected.add(selection.as_deref());
    let cursor = database
        .query_cursor(
            &units("calls"),
            &[Some(&units("source_package"))],
            affected.build().as_deref(),
            args.as_deref().unwrap_or_default(),
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let mut packages = Vec::new();
    // This particular original loop is NOT in finally; read failure precedes
    // closeQuietly just as in DbModifierWithNotification.getModifiedPackages.
    while cursor
        .move_to_next()
        .map_err(CursorError::into_callback_failure)?
    {
        let package = cursor
            .string(0)
            .map_err(CursorError::into_callback_failure)?;
        if !packages.contains(&package) {
            packages.push(package);
        }
    }
    cursor.close().map_err(CursorError::into_callback_failure)?;
    let mut builder = builder()?;
    if !read {
        builder.set_strict_grammar(true);
    }
    if !packages.is_empty() {
        return Err(boundary(
            "CallLog voicemail-source mutation/notification is not paired",
        ));
    }
    let count = builder
        .delete(&database, selection.as_deref(), args.as_deref())
        .map_err(CursorError::into_callback_failure)?;
    if count > 0 {
        return Err(boundary(
            "CallLog positive-row backup broadcast notification is not paired",
        ));
    }
    Ok(count)
}
