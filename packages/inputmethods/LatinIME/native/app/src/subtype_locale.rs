// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LatinIME SubtypeLocaleUtils' original process maps and guarded initialization.
use native_handler_runtime::CallbackFailure;
use native_locale_client::{DisplayError, LocaleValue};
use native_system_resources_client::{ResourceReadError, Resources};
use std::{collections::HashMap, sync::{atomic::{AtomicBool, Ordering}, Mutex}};
use once_cell::sync::OnceCell;
use super::latin_ime::LatinIME;

pub(crate) const NO_LANGUAGE: &str = "zz";
#[allow(dead_code)] // Original layout constant is retained before keyboard layout consumers.
pub(crate) const QWERTY: &str = "qwerty";
const RESOURCE_PACKAGE: &str = "com.android.inputmethod.latin";

struct Fields {
    resources: Option<Resources>,
    layout_display_names: HashMap<Option<String>, Option<String>>,
    layout_name_ids: HashMap<Option<String>, u32>,
    exceptional_root_ids: HashMap<Option<String>, u32>,
    exceptional_name_ids: HashMap<Option<String>, u32>,
    exceptional_with_layout_ids: HashMap<Option<String>, u32>,
    locale_extra_layouts: HashMap<Option<String>, Option<String>>,
}
pub(crate) struct SubtypeLocaleUtils {
    initialized: AtomicBool,
    initialize_monitor: parking_lot::ReentrantMutex<()>,
    fields: Mutex<Fields>,
}
fn instance() -> &'static SubtypeLocaleUtils {
    static INSTANCE: OnceCell<SubtypeLocaleUtils> = OnceCell::new();
    INSTANCE.get_or_init(|| SubtypeLocaleUtils {
        initialized: AtomicBool::new(false),
        initialize_monitor: parking_lot::ReentrantMutex::new(()),
        fields: Mutex::new(Fields { resources: None,
            layout_display_names: HashMap::new(), layout_name_ids: HashMap::new(),
            exceptional_root_ids: HashMap::new(), exceptional_name_ids: HashMap::new(),
            exceptional_with_layout_ids: HashMap::new(), locale_extra_layouts: HashMap::new() }),
    })
}
fn java_text(value: Option<&str>) -> &str { value.unwrap_or("null") }
fn resource_id(resources: &Resources, name: &str) -> Result<u32, CallbackFailure> {
    // The qualified name contains its type ("string/..."). Empty defType is
    // the existing Assets lookup's original absent default, not a guessed ID.
    resources.named_identifier(name, "", RESOURCE_PACKAGE)
        .map_err(ResourceReadError::into_callback_failure)
}
impl SubtypeLocaleUtils {
    fn resources() -> Result<Resources, CallbackFailure> {
        instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .resources.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn display_locale(locale: &[u16])
        -> Result<Option<LocaleValue>, CallbackFailure> {
        if locale.iter().copied().eq(NO_LANGUAGE.encode_utf16()) {
            return Ok(Self::resources()?.configuration()?.locale());
        }
        let root = instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .exceptional_root_ids.keys().any(|stored| stored.as_ref()
                .map_or(false, |stored| stored.encode_utf16().eq(locale.iter().copied())));
        Ok(Some(if root { LocaleValue::root() }
            else { super::rich_subtype::locale_from_string(locale) }))
    }
    pub(crate) fn locale_display_name(locale: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
        let display = Self::display_locale(locale)?;
        Self::locale_display_name_internal(locale, display.as_ref())
    }
    fn locale_display_name_internal(locale: &[u16], display: Option<&LocaleValue>)
        -> Result<Vec<u16>, CallbackFailure> {
        if locale.iter().copied().eq(NO_LANGUAGE.encode_utf16()) {
            // Original early return does not dereference displayLocale or title-case.
            return Self::resources()?.string(super::resource_ids::SUBTYPE_NO_LANGUAGE)
                .map(|text| text.encode_utf16().collect())
                .map_err(ResourceReadError::into_callback_failure);
        }
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resource = {
            let fields = instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let find = |map: &HashMap<Option<String>, u32>| map.iter().find(|(stored, _)|
                stored.as_ref().map_or(false, |stored|
                    stored.encode_utf16().eq(locale.iter().copied()))).map(|(_, id)| *id);
            if display == &LocaleValue::root() {
                find(&fields.exceptional_root_ids).or_else(|| find(&fields.exceptional_name_ids))
            } else { find(&fields.exceptional_name_ids) }
        };
        let name = if let Some(id) = resource {
            super::run_in_locale::run(&Self::resources()?, Some(display), |resources|
                resources.string(id).map(|text| text.encode_utf16().collect())
                    .map_err(ResourceReadError::into_callback_failure))?
        } else {
            super::rich_subtype::locale_from_string(locale).display_name(display)
                .map_err(display_failure)?
        };
        capitalize_first_code_point(&name, display)
    }
    pub(crate) fn is_exceptional_locale(locale: &str) -> bool {
        instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .exceptional_name_ids.contains_key(&Some(locale.to_owned()))
    }
    pub(crate) fn init(context: &LatinIME) -> Result<(), CallbackFailure> {
        let owner = instance();
        let _monitor = owner.initialize_monitor.lock();
        if !owner.initialized.load(Ordering::SeqCst) {
            owner.init_locked(context)?;
            // No finally: a resource failure leaves the already-written maps
            // and Resources field visible, and permits the original retry.
            owner.initialized.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
    fn init_locked(&self, context: &LatinIME) -> Result<(), CallbackFailure> {
        let resources = context.base()?.resources()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resources = resources.clone();
        let resources = resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let layouts = resources.string_array_classified(super::resource_ids::PREDEFINED_LAYOUTS)
            .map_err(ResourceReadError::into_callback_failure)?;
        let display_names = resources.string_array_classified(super::resource_ids::PREDEFINED_LAYOUT_DISPLAY_NAMES)
            .map_err(ResourceReadError::into_callback_failure)?;
        for (index, layout) in layouts.into_iter().enumerate() {
            // Original array access precedes this iteration's first map write.
            let display_name = display_names.get(index).cloned().ok_or_else(|| {
                let message: Vec<u16> = format!("length={}; index={index}", display_names.len())
                    .encode_utf16().collect();
                native_throwable_sdk::array_index_out_of_bounds_message(Some(&message))
            })?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .layout_display_names.insert(layout.clone(), display_name);
            let name = format!("string/subtype_generic_{}", java_text(layout.as_deref()));
            let id = resource_id(resources, &name)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .layout_name_ids.insert(layout.clone(), id);
            let name = format!("string/subtype_no_language_{}", java_text(layout.as_deref()));
            let id = resource_id(resources, &name)?;
            let key = Some(format!("{NO_LANGUAGE}_{}", java_text(layout.as_deref())));
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .layout_name_ids.insert(key, id);
        }
        let root_locales = resources.string_array_classified(super::resource_ids::SUBTYPE_LOCALE_DISPLAYED_IN_ROOT_LOCALE)
            .map_err(ResourceReadError::into_callback_failure)?;
        for locale in root_locales {
            let name = format!("string/subtype_in_root_locale_{}", java_text(locale.as_deref()));
            let id = resource_id(resources, &name)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .exceptional_root_ids.insert(locale, id);
        }
        let exceptional = resources.string_array_classified(super::resource_ids::SUBTYPE_LOCALE_EXCEPTION_KEYS)
            .map_err(ResourceReadError::into_callback_failure)?;
        for locale in exceptional {
            let name = format!("string/subtype_{}", java_text(locale.as_deref()));
            let id = resource_id(resources, &name)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .exceptional_name_ids.insert(locale.clone(), id);
            let name = format!("string/subtype_with_layout_{}", java_text(locale.as_deref()));
            let id = resource_id(resources, &name)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .exceptional_with_layout_ids.insert(locale, id);
        }
        let entries = resources.string_array_classified(super::resource_ids::LOCALE_AND_EXTRA_VALUE_TO_KEYBOARD_LAYOUT_SET_MAP)
            .map_err(ResourceReadError::into_callback_failure)?;
        // The original ignores an unmatched final entry; null keys/values stay
        // distinct from empty strings in the original HashMap.
        for pair in entries.chunks_exact(2) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .locale_extra_layouts.insert(pair[0].clone(), pair[1].clone());
        }
        Ok(())
    }
    pub(crate) fn subtype_name_id(locale: &str, layout: &str) -> Result<u32, CallbackFailure> {
        let fields = instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let locale = Some(locale.to_owned());
        if fields.exceptional_name_ids.contains_key(&locale) {
            // Preserve the original nullable Map.get followed by unboxing. In
            // particular, a failed/reentrant initialization is not a fallback.
            return fields.exceptional_with_layout_ids.get(&locale).copied()
                .ok_or_else(native_throwable_sdk::null_pointer_failure);
        }
        let key = Some(if locale.as_deref() == Some(NO_LANGUAGE) {
            format!("{NO_LANGUAGE}_{layout}")
        } else { layout.to_owned() });
        Ok(fields.layout_name_ids.get(&key).copied().unwrap_or(super::resource_ids::SUBTYPE_GENERIC))
    }
    #[allow(dead_code)] // Original public APP helper remains; actual UTF-16 consumer uses legacy_layout_key.
    pub(crate) fn legacy_layout(locale: &str, extra: &str) -> Option<String> {
        instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .locale_extra_layouts.get(&Some(format!("{locale}:{extra}"))).cloned().flatten()
    }
    pub(crate) fn legacy_layout_key(key: &[u16]) -> Option<Vec<u16>> {
        instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .locale_extra_layouts.iter().find(|(stored, _)| stored.as_ref()
                .map_or(false, |stored| stored.encode_utf16().eq(key.iter().copied())))
            .and_then(|(_, value)| value.as_ref().map(|value| value.encode_utf16().collect()))
    }
    pub(crate) fn keyboard_layout_display_name(layout: &str) -> Option<String> {
        instance().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout_display_names.get(&Some(layout.to_owned())).cloned().flatten()
    }
}

fn display_failure(mut error: DisplayError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            // SAFETY: The original Locale failure transfers its retained payload,
            // readout, print and destructor as one shared Runtime lease.
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload,
                    destroy: original.destroy, describe: original.describe },
                thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}

/// Original StringUtils.capitalizeFirstCodePoint: only the first Unicode code
/// point is uppercased; Greek deliberately uses ROOT rather than Greek casing.
fn capitalize_first_code_point(value: &[u16], locale: &LocaleValue)
    -> Result<Vec<u16>, CallbackFailure> {
    let language = locale.language().map_err(CallbackFailure::new)?;
    let root;
    let locale = if language.iter().copied().eq("el".encode_utf16()) {
        root = LocaleValue::root(); &root
    } else { locale };
    let cutoff = if value.len() <= 1 { value.len() }
        else if (0xd800..=0xdbff).contains(&value[0])
            && (0xdc00..=0xdfff).contains(&value[1]) { 2 } else { 1 };
    let first = &value[..cutoff];
    let mut capitalized = native_string_case_client::uppercase_locale(first, Some(locale))?
        .unwrap_or_else(|| first.to_vec());
    capitalized.extend_from_slice(&value[cutoff..]);
    Ok(capitalized)
}
