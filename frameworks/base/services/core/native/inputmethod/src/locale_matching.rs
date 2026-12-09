// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LocaleUtils/SubtypeUtils matching. ICU inference stays in the one I18n owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::boundary;
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_configuration, native_handler_runtime, native_input_method_info, native_input_method_subtype,
    native_locale_list, native_locale_list_client, native_system_resources, native_system_resources_client};
use native_handler_runtime::CallbackFailure;
use native_input_method_info::InputMethodInfo;
use native_input_method_subtype::InputMethodSubtype;
use native_locale_client::LocaleValue;
use native_locale_list_client::LocaleList;
use native_system_resources_client::Resources;
use std::{ffi::c_void, mem::MaybeUninit, ptr::NonNull, sync::{Arc, Mutex}};

fn unknown(error: impl std::error::Error + Send + Sync + 'static) -> CallbackFailure {
    CallbackFailure::new(error)
}

/// Same Resources wrapper and current Impl configuration, not a locale-tag projection.
pub fn configuration(resources: &Resources) -> Result<native_configuration::Configuration, CallbackFailure> {
    // SAFETY: the SDK owns this same Resources; NULL is the original System sentinel.
    unsafe { native_system_resources::reference_configuration(resources.borrowed_handle()) }
        .map_err(crate::input_method::resource_failure)
}

/// Original context.getResources().getConfiguration().locale; NotFound alone becomes null.
pub fn system_locale(context: &native_context_impl::NativeApplicationContext)
    -> Result<Option<LocaleValue>, CallbackFailure> {
    let resources = context.context_resources().map_err(crate::input_method::resource_failure)?;
    let resources = resources.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    let result = unsafe { native_system_resources::reference_configuration(resources.borrowed_handle()) };
    match result {
        Ok(configuration) => Ok(configuration.locales.first_locale()),
        Err(error) if error.not_found => Ok(None),
        Err(error) => Err(crate::input_method::resource_failure(error)),
    }
}

fn parts(language: &[u16], country: &[u16], variant: &[u16]) -> LocaleValue {
    native_framework::locale_value_from_parts(language, country, variant)
}

/// Original new Locale(language) path, distinct from forLanguageTag and subtype's tl alias.
pub fn language_locale(language: &[u16]) -> LocaleValue { parts(language, &[], &[]) }

/// Original constant Locale tuples used by default-IME selection, without process-default mutation.
pub(super) fn locale_parts(language: &str, country: &str) -> LocaleValue {
    parts(&language.to_utf16_vec(), &country.to_utf16_vec(), &[])
}

fn language_from_string(value: &[u16]) -> &[u16] {
    &value[..value.iter().position(|unit| *unit == u16::from(b'_')).unwrap_or(value.len())]
}

// The actual IME modes are ASCII. Do not silently approximate Java's Unicode case folding.
fn mode_matches(left: &[u16], right: &[u16]) -> Result<bool, CallbackFailure> {
    if left.len() != right.len() { return Ok(false); }
    if left == right { return Ok(true); }
    if left.iter().chain(right).any(|unit| *unit > 127) {
        return Err(boundary("InputMethod subtype mode Unicode equalsIgnoreCase is not yet native"));
    }
    Ok(left.iter().zip(right).all(|(left, right)| (*left as u8).eq_ignore_ascii_case(&(*right as u8))))
}

/// containsSubtypeOf's original country/legacy-language paths and mode evaluation order.
pub fn contains_subtype(info: &InputMethodInfo, required: Option<&LocaleValue>, check_country: bool,
    mode: Option<&[u16]>) -> Result<bool, CallbackFailure> {
    let Some(required) = required else { return Ok(false); };
    let required = required.fields().map_err(unknown)?;
    for subtype in info.subtypes() {
        let subtype = subtype?;
        if check_country {
            let Some(locale) = subtype.locale_object() else { continue; };
            let locale = locale.fields().map_err(unknown)?;
            if locale.language != required.language || locale.country != required.country { continue; }
        } else {
            let locale = language_locale(language_from_string(subtype.locale()));
            if locale.fields().map_err(unknown)?.language != required.language { continue; }
        }
        match mode {
            None | Some([]) => return Ok(true),
            Some(mode) if mode_matches(mode, subtype.mode())? => return Ok(true),
            _ => {},
        }
    }
    Ok(false)
}

struct IcuLocale(NonNull<c_void>);
// The outcome only owns immutable ULocale/name data; no mutations occur before final release.
unsafe impl Send for IcuLocale {}
unsafe impl Sync for IcuLocale {}
impl IcuLocale {
    fn view(&self) -> native_icu_ulocale_abi::View {
        let mut view = MaybeUninit::uninit();
        unsafe { native_icu_ulocale_abi::native_icu_ulocale_view(self.0.as_ptr(), view.as_mut_ptr()); view.assume_init() }
    }
    fn acquire(raw: *mut c_void) -> Result<Self, CallbackFailure> {
        let result = Self(NonNull::new(raw).expect("shared ULocale constructor outcome"));
        if result.view().code == 0 { Ok(result) } else { Err(result.into_failure()) }
    }
    fn maximize(locale: &LocaleValue) -> Result<Self, CallbackFailure> {
        let original = Self::acquire(unsafe {
            native_icu_ulocale_abi::native_icu_ulocale_for_locale(locale.as_raw()) })?;
        let object = unsafe { native_icu_ulocale_abi::native_icu_ulocale_result_object(original.0.as_ptr()) };
        // Original forLocale was successful and necessarily carries the actual ULocale object.
        let raw = unsafe { native_icu_ulocale_abi::native_icu_ulocale_add_likely_subtags(object) };
        unsafe { native_icu_ulocale_abi::native_icu_ulocale_object_release(object) };
        Self::acquire(raw)
    }
    fn into_failure(self) -> CallbackFailure {
        let view = self.view();
        if view.code == 100 && !view.source.is_null() {
            let original = unsafe { &*view.source.cast::<native_block_guard_abi::Failure>() };
            if let Some(readout) = unsafe { original.readout
                .cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied() } {
                let payload = Box::into_raw(Box::new(self)).cast();
                // The original Outcome owns the Throwable/readout until the resident SS
                // release callback returns. Neither the readout nor its cause is recopied.
                return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure { payload, destroy: Some(release_icu_error),
                        describe: Some(describe_icu_error) }, thread_death: readout.operations.thread_death,
                    print_stack: Some(print_icu_error), readout }) };
            }
        }
        CallbackFailure::new(self)
    }
}
// API: M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
unsafe extern "C" fn release_icu_error(payload: *mut c_void) { drop(Box::from_raw(payload.cast::<IcuLocale>())); }
// API: M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
unsafe extern "C" fn print_icu_error(payload: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    let view = (*payload.cast::<IcuLocale>()).view();
    let readout = if view.code == 100 && !view.source.is_null() {
        let original = &*view.source.cast::<native_block_guard_abi::Failure>();
        original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE)
    } else { native_throwable_print_abi::BorrowedException::UNAVAILABLE };
    match readout.operations.print_stack {
        Some(print) if !readout.context.is_null() => print(readout.context, target),
        _ => native_thread_abi::OutputResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout),
    }
}
// API: M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
unsafe extern "C" fn describe_icu_error(payload: *const c_void, context: *mut c_void,
    receive: native_thread_abi::Text) {
    let result = &*payload.cast::<IcuLocale>();
    let view = result.view();
    if view.code == 100 && !view.source.is_null() {
        let original = &*view.source.cast::<native_block_guard_abi::Failure>();
        if let Some(describe) = original.describe { describe(original.payload, context, receive); return; }
    }
    let message = result.to_string();
    receive(context, message.as_ptr(), message.len());
}
impl std::fmt::Debug for IcuLocale {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::fmt::Display for IcuLocale {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let view = self.view();
        write!(output, "ULocale matching failure {}/{}", view.code, view.detail)
    }
}
impl std::error::Error for IcuLocale {}
impl Drop for IcuLocale {
    fn drop(&mut self) {
        // Native ULocale.forLocale/likely inference only uses shared ICU4C, not the old
        // ICU4J ByteBuffer/Cleaner resource chain. This is the producer's true invariant.
        let released = unsafe { native_icu_ulocale_abi::native_icu_ulocale_result_release(self.0.as_ptr()) };
        assert!(released, "ULocale Native matching unexpectedly acquired a legacy cleanup chain");
    }
}

fn span(value: native_icu_ulocale_abi::Span) -> Vec<u16> {
    if value.length == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(value.data, value.length).to_vec() } }
}

/// Original filterByLanguage: cache preferred maximizations locally; re-evaluate source
/// maximization at every matching preferred locale; stable descending lexicographic scores.
pub fn filter_by_language(source: &[Arc<InputMethodSubtype>], locales: &LocaleList,
    target: &mut Vec<Arc<InputMethodSubtype>>) -> Result<(), CallbackFailure> {
    if locales.is_empty() { return Ok(()); }
    let preferred = unsafe { native_locale_list::retained_locales(locales.borrow_owner()) };
    let mut expanded: Vec<Option<IcuLocale>> = (0..preferred.len()).map(|_| None).collect();
    let mut score = vec![0u8; preferred.len()];
    let mut scoreboard: Vec<(Vec<u16>, Vec<u8>, usize)> = Vec::new();
    for (index, subtype) in source.iter().enumerate() {
        let Some(locale) = subtype.locale_object() else { continue; };
        let fields = locale.fields().map_err(unknown)?;
        let mut can_skip = true;
        for (at, preferred) in preferred.iter().enumerate() {
            if fields.language != preferred.fields().map_err(unknown)?.language { score[at] = 0; continue; }
            if expanded[at].is_none() { expanded[at] = Some(IcuLocale::maximize(preferred)?); }
            let supported = expanded[at].as_ref().expect("assigned preferred ULocale").view();
            let desired_owner = IcuLocale::maximize(&locale)?;
            let desired = desired_owner.view();
            score[at] = if span(supported.name) == span(desired.name) { 3 }
                else if supported.script.length == 0 || span(supported.script) != span(desired.script) { 1 }
                else if supported.region.length == 0 || span(supported.region) != span(desired.region) { 2 }
                else { 3 };
            if can_skip && score[at] != 0 { can_skip = false; }
        }
        if can_skip { continue; }
        if let Some((_, existing, old_index)) = scoreboard.iter_mut().find(|(language, _, _)| *language == fields.language) {
            if *existing < score { existing.clone_from(&score); *old_index = index; }
        } else {
            let hash = |value: &[u16]| value.iter().fold(0i32, |hash, unit|
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit)));
            let at = scoreboard.iter().position(|(language, _, _)| hash(language) > hash(&fields.language))
                .unwrap_or(scoreboard.len());
            scoreboard.insert(at, (fields.language, score.clone(), index));
        }
    }
    scoreboard.sort_by(|left, right| right.1.cmp(&left.1));
    for (_, _, index) in scoreboard { target.push(source[index].clone()); }
    Ok(())
}

struct Cache { locales: LocaleList, info: Arc<InputMethodInfo>, result: Vec<Arc<InputMethodSubtype>> }
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// Original one-entry process cache, keyed by LocaleList.equals and actual Info identity.
pub fn implicitly_applicable(resources: &Resources, info: &Arc<InputMethodInfo>)
    -> Result<Vec<Arc<InputMethodSubtype>>, CallbackFailure> {
    let locales = configuration(resources)?.locales;
    {
        let cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(cache) = cache.as_ref() {
            if cache.locales == locales && Arc::ptr_eq(&cache.info, info) { return Ok(cache.result.clone()); }
        }
    }
    let result = implicitly_applicable_impl(resources, info)?;
    let previous = CACHE.lock().unwrap_or_else(|error| error.into_inner()).replace(Cache {
        locales, info: info.clone(), result: result.clone() });
    drop(previous);
    Ok(result)
}

fn array_map_put<T>(map: &mut Vec<(Vec<u16>, T)>, key: &[u16], value: T) {
    let hash = |value: &[u16]| value.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)));
    let at = map.iter().position(|(existing, _)| hash(existing) > hash(key)).unwrap_or(map.len());
    map.insert(at, (key.to_vec(), value));
}

fn implicitly_applicable_impl(resources: &Resources, info: &InputMethodInfo)
    -> Result<Vec<Arc<InputMethodSubtype>>, CallbackFailure> {
    // Original second Resources configuration read occurs only after the cache check.
    let locales = configuration(resources)?.locales;
    let first = locales.first_locale().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    let first_string = first.locale_string().map_err(boundary_string)?;
    if first_string.is_empty() { return Ok(Vec::new()); }
    let mut overriding = Vec::new();
    for subtype in info.subtypes() {
        let subtype = subtype?;
        if subtype.values().overrides_implicitly_enabled && !overriding.iter().any(|(mode, _)| mode == subtype.mode()) {
            array_map_put(&mut overriding, subtype.mode(), subtype.clone());
        }
    }
    if !overriding.is_empty() { return Ok(overriding.into_iter().map(|(_, value)| value).collect()); }
    let mut keyboard = Vec::new();
    let mut other = Vec::<(Vec<u16>, Vec<Arc<InputMethodSubtype>>)>::new();
    for subtype in info.subtypes() {
        let subtype = subtype?;
        if subtype.mode().iter().copied().eq("keyboard".encode_utf16()) { keyboard.push(subtype.clone()); }
        else if let Some((_, list)) = other.iter_mut().find(|(mode, _)| mode == subtype.mode()) { list.push(subtype.clone()); }
        else { array_map_put(&mut other, subtype.mode(), vec![subtype.clone()]); }
    }
    let mut result = Vec::new();
    filter_by_language(&keyboard, &locales, &mut result)?;
    if !result.is_empty() && !result.iter().any(|subtype| subtype.values().ascii_capable) {
        for subtype in &keyboard {
            if subtype.contains_extra_value_key("EnabledWhenDefaultIsNotAsciiCapable")? { result.push(subtype.clone()); }
        }
    }
    if result.is_empty() {
        let mode = "keyboard".to_utf16_vec();
        if let Some(subtype) = last_resort(resources, &info.subtypes().collect::<Result<Vec<_>, _>>()?, Some(&mode), Some(&first_string), true)? {
            result.push(subtype);
        }
    }
    for (_, subtypes) in other { filter_by_language(&subtypes, &locales, &mut result)?; }
    Ok(result)
}

fn boundary_string(error: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error))
}

/// Original last-resort scan: mode filtering, exact locale before first language match.
pub fn last_resort(resources: &Resources, subtypes: &[Arc<InputMethodSubtype>], mode: Option<&[u16]>,
    locale: Option<&[u16]>, ignore_locale: bool) -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
    if subtypes.is_empty() { return Ok(None); }
    let fallback;
    let locale = match locale.filter(|locale| !locale.is_empty()) {
        Some(locale) => locale,
        None => {
            let locale = configuration(resources)?.locales.first_locale()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            fallback = locale.locale_string().map_err(boundary_string)?;
            &fallback
        },
    };
    let language = language_from_string(locale);
    let mut partial = None;
    let mut first = None;
    for subtype in subtypes {
        if let Some(mode) = mode { if !mode_matches(subtype.mode(), mode)? { continue; } }
        if first.is_none() { first = Some(subtype.clone()); }
        if locale == subtype.locale() { return Ok(Some(subtype.clone())); }
        if partial.is_none() && language == language_from_string(subtype.locale()) { partial = Some(subtype.clone()); }
    }
    Ok(partial.or_else(|| if ignore_locale { first } else { None }))
}
