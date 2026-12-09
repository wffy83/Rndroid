// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/utils/ResourceUtils.java
// Copyright (C) 2012 The Android Open Source Project

//! ResourceUtils' original APP-local device override lookup and static caches.
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, ResourceReadError};
use std::{collections::HashMap, sync::{Arc, Mutex}};
use once_cell::sync::OnceCell;

const TAG: &str = "ResourceUtils";
struct BuildValues { values: HashMap<&'static str, String>, debug: String }
static BUILDS: OnceCell<Mutex<Option<Arc<BuildValues>>>> = OnceCell::new();
static OVERRIDES: OnceCell<Mutex<HashMap<String, Option<String>>>> = OnceCell::new();

fn build_values() -> Result<Arc<BuildValues>, CallbackFailure> {
    let mut slot = BUILDS.get_or_init(|| Mutex::new(None)).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(values) = slot.as_ref() { return Ok(values.clone()); }
    // Original BUILD_KEYS_AND_VALUES evaluation order; these read Framework's
    // one shared Build owner, not environment/device guesses in the APP.
    let entries = [
        ("HARDWARE", native_build_time::hardware().map_err(CallbackFailure::new)?),
        ("MODEL", native_build_time::model().map_err(CallbackFailure::new)?),
        ("BRAND", native_build_time::brand().map_err(CallbackFailure::new)?),
        ("MANUFACTURER", native_build_time::manufacturer().map_err(CallbackFailure::new)?),
    ];
    let debug = format!("[{}]", entries.iter().map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>().join(" "));
    let values = Arc::new(BuildValues { values: entries.into_iter().collect(), debug });
    *slot = Some(values.clone());
    Ok(values)
}

/// Same original static cache key (resource ID and current orientation), including
/// a cached nullable default. Resource and diagnostic work happen outside storage guards.
pub(crate) fn device_override_value(resources: &Resources, id: u32, default: Option<&str>) -> Result<Option<String>, CallbackFailure> {
    (|| {
        // ResourceUtils class static initialization precedes the original method body.
        let builds = build_values()?;
        let orientation = resources.configuration()?.orientation();
        let key = format!("{id}-{orientation}");
        let cache = OVERRIDES.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(value) = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key).cloned() { return Ok(value); }
        let rows = resources.string_array_classified(id)
            .map_err(ResourceReadError::into_callback_failure)?;
        let value = find_constant(&builds.values, &rows)?;
        if let Some(value) = value {
            // Entry-name lookup and the original INFO record precede cache publication.
            let name = resources.entry_name(id).map_err(ResourceReadError::into_callback_failure)?;
            let name = String::from_utf16(&name).map_err(CallbackFailure::new)?;
            native_log_output::info(native_log_output::MAIN, TAG, &format!(
                "Find override value: resource={name} build={} override={value}", builds.debug));
            cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key, Some(value.clone()));
            Ok(Some(value))
        } else {
            let value = default.map(str::to_owned);
            cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, value.clone());
            Ok(value)
        }
    })()
}

enum PatternError { Syntax(CallbackFailure), Other(CallbackFailure) }
fn syntax(message: &str, condition: &str, cause: Option<&CallbackFailure>)
    -> PatternError {
    use native_throwable_print_abi::{caused, BorrowedException, Cause, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    use native_throwable_text_abi::{CatchMembership, Description};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let cause = match cause {
        Some(error) => match native_throwable_sdk::retained_cause(error) {
            Some(cause) => cause,
            None => return PatternError::Other(error.clone()),
        },
        None => Cause { context: std::ptr::null_mut(), release: None, describe: None,
            print_stack: None, readout: BorrowedException::UNAVAILABLE },
    };
    // Original subclass evaluates message + ": " + expression before super(message,cause).
    let message: Vec<u16> = format!("{message}: {condition}").encode_utf16().collect();
    let trace = unsafe { native_stack_trace_capture() };
    let data = unsafe { caused::native_throwable_caused_create(Description::utf16(
        "com.android.inputmethod.latin.utils.ResourceUtils$DeviceOverridePatternSyntaxError",
        Some(&message)).with_catch_membership(CatchMembership::Other)
            .with_parcel_exception_code(0), trace, cause) };
    let readout = BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(caused::native_throwable_caused_print),
        leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
        get_cause: Some(caused::native_throwable_caused_get_cause),
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: false,
    } };
    let failure = unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data, retain: caused::native_throwable_caused_retain,
            release: caused::native_throwable_caused_release, readout },
        failure: std::ptr::null_mut(),
    }) };
    // The shared Throwable leaf holds this APP's literal class text; its resident
    // failure source retains the complete actual Service/image until external release.
    PatternError::Syntax(failure)
}
fn fulfills(values: &HashMap<&'static str, String>, condition: &str)
    -> Result<bool, PatternError> {
    // Java split(":") discards trailing empty fields but retains interior empties.
    let patterns: Vec<&str> = condition.split(':').collect();
    let end = patterns.iter().rposition(|value| !value.is_empty()).map_or(0, |index| index + 1);
    let mut matched_all = true;
    for pattern in &patterns[..end] {
        let Some(equal) = pattern.find('=') else {
            return Err(syntax("Pattern has no '='", condition, None));
        };
        let Some(value) = values.get(&pattern[..equal]) else {
            return Err(syntax("Unknown key", condition, None));
        };
        let expression: Vec<u16> = pattern[equal + 1..].encode_utf16().collect();
        let input: Vec<u16> = value.encode_utf16().collect();
        match native_regex_client::matches(Some(&expression), Some(&input)) {
            Ok(true) => {},
            Ok(false) => matched_all = false, // Do not short-circuit remaining patterns.
            Err(native_regex_client::MatchError::PatternSyntax(cause)) =>
                return Err(syntax("Syntax error", condition, Some(&cause))),
            Err(native_regex_client::MatchError::Other(error)) => return Err(PatternError::Other(error)),
        }
    }
    Ok(matched_all)
}
fn find_constant(values: &HashMap<&'static str, String>, rows: &[Option<String>])
    -> Result<Option<String>, CallbackFailure> {
    let mut found = None;
    for row in rows {
        // Original conditionConstant.indexOf is outside the syntax-only catch.
        let row = row.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(comma) = row.find(',') else {
            native_log_output::warning(native_log_output::MAIN, TAG,
                &format!("Array element has no comma: {row}"));
            continue;
        };
        let condition = &row[..comma];
        if condition.is_empty() {
            native_log_output::warning(native_log_output::MAIN, TAG,
                &format!("Array element has no condition: {row}"));
            continue;
        }
        match fulfills(values, condition) {
            Ok(true) if found.is_none() => found = Some(row[comma + 1..].to_owned()),
            Ok(_) => {},
            Err(PatternError::Syntax(error)) => {
                let readout = native_throwable_sdk::failure_throwable(&error)
                    .ok_or_else(|| error.clone())?;
                native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &TAG.encode_utf16().collect::<Vec<_>>(),
                    &"Syntax error, ignored".encode_utf16().collect::<Vec<_>>(), &readout)?;
            },
            Err(PatternError::Other(error)) => return Err(error),
        }
    }
    Ok(found) // First match retained, but every later row and pattern still evaluated.
}
