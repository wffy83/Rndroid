// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethodInfoUtils default/voice selection, under the caller's ImfLock.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::{locale_matching, MethodMap};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_handler_runtime, native_input_method_info,
    native_log_output};
use native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_input_method_info::InputMethodInfo;
use native_framework::native_input_method_info_context::InputMethodInfoContextMethods;
use native_locale_client::LocaleValue;
use std::sync::Arc;

const TAG: &str = "InputMethodInfoUtils";

fn info_array(infos: &[Arc<InputMethodInfo>]) -> String {
    format!("[{}]", infos.iter().map(|info| format!("InputMethodInfo{{{}, settings: {}}}",
        info.id(), info.values().settings_activity_name.unwrap_or("null")))
        .collect::<Vec<_>>().join(", "))
}

fn locale_string(locale: Option<&LocaleValue>) -> Result<String, CallbackFailure> {
    match locale {
        None => Ok("null".to_owned()),
        Some(locale) => locale.locale_string().map(|value| String::from_utf16_lossy(&value))
            .map_err(crate::input_method::boundary_string),
    }
}

fn suitable(info: &InputMethodInfo, context: &NativeApplicationContext, check_default: bool,
    locale: Option<&LocaleValue>, country: bool, mode: &str) -> Result<bool, CallbackFailure> {
    if !info.is_system() { return Ok(false); }
    if check_default && !info.is_default(context)? { return Ok(false); }
    locale_matching::contains_subtype(info, locale, country, Some(&mode.to_utf16_vec()))
}

fn insert(result: &mut Vec<Arc<InputMethodInfo>>, info: &Arc<InputMethodInfo>) {
    // LinkedHashSet uses InputMethodInfo's ID equality and first insertion order.
    if !result.iter().any(|entry| entry.id() == info.id()) { result.push(info.clone()); }
}

fn fill(result: &mut Vec<Arc<InputMethodInfo>>, infos: &[Arc<InputMethodInfo>],
    context: &NativeApplicationContext, check_default: bool, locale: Option<&LocaleValue>,
    country: bool, mode: &str) -> Result<(), CallbackFailure> {
    for info in infos {
        if suitable(info, context, check_default, locale, country, mode)? { insert(result, info); }
    }
    Ok(())
}

fn auxiliary(info: &InputMethodInfo, context: &NativeApplicationContext, check_default: bool)
    -> Result<bool, CallbackFailure> {
    if !info.is_system() { return Ok(false); }
    if check_default && !info.is_default(context)? { return Ok(false); }
    if !info.is_auxiliary() { return Ok(false); }
    for subtype in info.subtypes() {
        if subtype?.values().overrides_implicitly_enabled { return Ok(true); }
    }
    Ok(false)
}

fn fallback_locale(infos: &[Arc<InputMethodInfo>], context: &NativeApplicationContext)
    -> Result<Option<LocaleValue>, CallbackFailure> {
    // The class values are constructed without changing java.util.Locale's defaults.
    let candidates = [locale_matching::locale_parts("en", ""),
        locale_matching::locale_parts("en", "US"), locale_matching::locale_parts("en", "GB")];
    for check_default in [true, false] {
        for locale in &candidates {
            for info in infos {
                if suitable(info, context, check_default, Some(locale), true, "keyboard")? {
                    return Ok(Some(locale.clone()));
                }
            }
        }
    }
    native_log_output::warning_record(native_log_output::SYSTEM, TAG,
        &format!("Found no fallback locale. imis={}", info_array(infos)));
    Ok(None)
}

/// Original six minimum-keyboard passes, followed by the optional any-mode/auxiliary fill.
pub(super) fn default_enabled(context: &NativeApplicationContext,
    infos: &[Arc<InputMethodInfo>], only_minimum: bool)
    -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
    let fallback = fallback_locale(infos, context)?;
    let system = locale_matching::system_locale(context)?;
    let mut result = Vec::new();
    for (check_default, locale, country) in [
        (true, system.as_ref(), true), (true, system.as_ref(), false),
        (true, fallback.as_ref(), true), (true, fallback.as_ref(), false),
        (false, fallback.as_ref(), true), (false, fallback.as_ref(), false),
    ] {
        fill(&mut result, infos, context, check_default, locale, country, "keyboard")?;
        if !result.is_empty() { break; }
    }
    if result.is_empty() {
        native_log_output::warning_record(native_log_output::SYSTEM, TAG, &format!(
            "No software keyboard is found. imis={} systemLocale={} fallbackLocale={}",
            info_array(infos), locale_string(system.as_ref())?, locale_string(fallback.as_ref())?));
    }
    if !only_minimum {
        fill(&mut result, infos, context, true, system.as_ref(), true, "")?;
        if !result.iter().any(|info| info.is_auxiliary()) {
            let mut added = false;
            for info in infos {
                if auxiliary(info, context, true)? { insert(&mut result, info); added = true; }
            }
            if !added {
                for info in infos { if auxiliary(info, context, false)? { insert(&mut result, info); } }
            }
        }
    }
    Ok(result)
}

/// Original reverse enabled-list preference; the fallback is index zero even for aux-only input.
pub(super) fn most_applicable(enabled: &[Arc<InputMethodInfo>])
    -> Result<Option<Arc<InputMethodInfo>>, CallbackFailure> {
    if enabled.is_empty() { return Ok(None); }
    let english = locale_matching::locale_parts("en", "");
    let mut first_system = None;
    for (index, info) in enabled.iter().enumerate().rev() {
        if info.is_auxiliary() { continue; }
        if info.is_system() && locale_matching::contains_subtype(info, Some(&english), false,
            Some(&"keyboard".to_utf16_vec()))? { return Ok(Some(info.clone())); }
        if first_system.is_none() && info.is_system() { first_system = Some(index); }
    }
    Ok(Some(enabled[first_system.unwrap_or(0)].clone()))
}

/// Same ArrayMap order and nullable configured-package guard. Never prefer a non-system IME.
pub(super) fn system_voice(map: &MethodMap, package: Option<&str>, current: Option<&str>)
    -> Option<Arc<InputMethodInfo>> {
    let package = package.filter(|package| !package.is_empty())?;
    if let Some(info) = current.and_then(|id| map.get(id)) {
        if info.is_system() && info.package_name() == package { return Some(info.clone()); }
    }
    let mut first = None;
    for (_, info) in map.entries() {
        if !info.is_system() || info.package_name() != package { continue; }
        if first.is_some() {
            native_log_output::error_record(native_log_output::SYSTEM, TAG, &format!(
                "At most one InputMethodService can be published in systemSpeechRecognizer: {package}. Ignoring all of them."));
            return None;
        }
        first = Some(info.clone());
    }
    first
}
