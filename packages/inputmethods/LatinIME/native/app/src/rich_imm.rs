// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual RichInputMethodManager singleton, Info cache and initial subtype/shortcut refresh.
use native_handler_runtime::CallbackFailure;
use native_input_method_info_client::InputMethodInfo;
use native_input_method_manager_client::InputMethodManager;
use native_input_method_subtype_client::InputMethodSubtype;
use std::{collections::HashMap, sync::{Arc, Mutex}};
use once_cell::sync::OnceCell;
use super::{latin_ime::{LatinContext, LatinIME}, rich_subtype::RichSubtype};

type SubtypeList = Option<Vec<Option<InputMethodSubtype>>>;
struct Entry { key: Option<InputMethodInfo>, value: SubtypeList }
struct CacheFields {
    this_ime: Option<InputMethodInfo>,
    implicit: HashMap<i32, Vec<Entry>>,
    explicit: HashMap<i32, Vec<Entry>>,
}
struct InfoCache {
    imm: Option<InputMethodManager>,
    package: Vec<u16>,
    monitor: parking_lot::ReentrantMutex<()>,
    fields: Mutex<CacheFields>,
}
fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
fn string_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}
fn key_hash(key: Option<&InputMethodInfo>) -> Result<i32, CallbackFailure> {
    Ok(match key { None => 0, Some(key) => string_hash(&key.id()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?) })
}
fn same_key(key: Option<&InputMethodInfo>, stored: Option<&InputMethodInfo>)
    -> Result<bool, CallbackFailure> {
    match (key, stored) {
        (None, None) => Ok(true), (None, Some(_)) => Ok(false),
        (Some(key), Some(stored)) if key.object.as_ptr() == stored.object.as_ptr() => Ok(true),
        (Some(key), stored) => key.equals(stored),
    }
}
impl InfoCache {
    fn new(imm: Option<InputMethodManager>, package: Vec<u16>) -> Self {
        Self { imm, package, monitor: parking_lot::ReentrantMutex::new(()),
            fields: Mutex::new(CacheFields { this_ime: None, implicit: HashMap::new(), explicit: HashMap::new() }) }
    }
    fn imm(&self) -> Result<&InputMethodManager, CallbackFailure> {
        self.imm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn this_ime(&self) -> Result<InputMethodInfo, CallbackFailure> {
        let _monitor = self.monitor.lock();
        if let Some(info) = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).this_ime.clone() {
            return Ok(info);
        }
        // Iterates the FULL real list. A null list/element is its original
        // receiver failure, not an empty result or the selected-IME shortcut.
        let list = self.imm()?.input_method_list()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for info in list {
            let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if info.package_name() == self.package {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).this_ime = Some(info.clone());
                return Ok(info);
            }
        }
        let mut message = units("Input method id for "); message.extend(&self.package); message.extend(units(" not found."));
        Err(native_throwable_sdk::runtime_exception_message(Some(&message)))
    }
    fn enabled(&self, info: Option<&InputMethodInfo>, implicit: bool) -> Result<SubtypeList, CallbackFailure> {
        let _monitor = self.monitor.lock();
        // Original HashMap first reads InputMethodInfo.hashCode (mId String
        // hash), then identity/equals in that bucket. No private Info layout.
        let hash = key_hash(info)?;
        let candidates = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = if implicit { &fields.implicit } else { &fields.explicit };
            map.get(&hash).map(|bucket| bucket.iter().map(|entry| (entry.key.clone(), entry.value.clone()))
                .collect::<Vec<_>>()).unwrap_or_default()
        };
        for (key, value) in candidates {
            if same_key(info, key.as_ref())? && value.is_some() { return Ok(value); }
        }
        let result = self.imm()?.enabled_input_method_subtype_list(info, implicit)?;
        let keys = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = if implicit { &fields.implicit } else { &fields.explicit };
            map.get(&hash).map(|bucket| bucket.iter().map(|entry| entry.key.clone())
                .collect::<Vec<_>>()).unwrap_or_default()
        };
        let mut existing = None;
        for (index, key) in keys.iter().enumerate() {
            if same_key(info, key.as_ref())? { existing = Some(index); break; }
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let map = if implicit { &mut fields.implicit } else { &mut fields.explicit };
        let bucket = map.entry(hash).or_default();
        if let Some(index) = existing { bucket[index].value = result.clone(); return Ok(result); }
        bucket.push(Entry { key: info.cloned(), value: result.clone() });
        Ok(result)
    }
    fn clear(&self) {
        let _monitor = self.monitor.lock();
        let previous = std::mem::replace(&mut *self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            CacheFields { this_ime: None, implicit: HashMap::new(), explicit: HashMap::new() });
        drop(previous);
    }
}
struct ImmWrapper { imm: Option<InputMethodManager> }
struct Fields {
    wrapper: Option<ImmWrapper>,
    context: Option<LatinContext>,
    cache: Option<Arc<InfoCache>>,
    current: Option<Arc<RichSubtype>>,
    shortcut_info: Option<InputMethodInfo>,
    shortcut_subtype: Option<InputMethodSubtype>,
}
pub(crate) struct RichIMM { fields: Mutex<Fields> }
struct SpacebarFields { enabled: SubtypeList, system_language_same: bool }
fn spacebar() -> &'static Mutex<SpacebarFields> {
    static FIELDS: OnceCell<Mutex<SpacebarFields>> = OnceCell::new();
    FIELDS.get_or_init(|| Mutex::new(SpacebarFields { enabled: Some(Vec::new()), system_language_same: false }))
}
impl RichIMM {
    pub(crate) fn get_instance() -> Result<Arc<Self>, CallbackFailure> {
        let owner = Self::instance();
        if owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wrapper.is_none() {
            return Err(native_throwable_sdk::runtime_exception_message(Some(&units(
                "RichInputMethodManager is used before initialization"))));
        }
        Ok(owner)
    }
    fn instance() -> Arc<Self> {
        static INSTANCE: OnceCell<Arc<RichIMM>> = OnceCell::new();
        INSTANCE.get_or_init(|| Arc::new(Self { fields: Mutex::new(Fields {
            wrapper: None, context: None, cache: None, current: None,
            shortcut_info: None, shortcut_subtype: None,
        }) })).clone()
    }
    pub(crate) fn init(context: &Arc<LatinIME>) -> Result<(), CallbackFailure> {
        let owner = Self::instance();
        if owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wrapper.is_some() { return Ok(()); }
        let imm = context.base()?.input_method_manager()?;
        owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).wrapper = Some(ImmWrapper { imm: imm.clone() });
        let root = context.context_reference()?;
        let previous = owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.replace(root);
        drop(previous);
        let cache = Arc::new(InfoCache::new(imm, context.base()?.package_name()?));
        owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cache = Some(cache);
        super::subtype_locale::SubtypeLocaleUtils::init(context)?;
        let preferences = context.base()?.default_shared_preferences()?;
        let resources = context.base()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let predefined = resources.string_array_classified(super::resource_ids::PREDEFINED_SUBTYPES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut default = String::new();
        for subtype in predefined {
            if !default.is_empty() { default.push(';'); }
            default.push_str(subtype.as_deref().unwrap_or("null"));
        }
        let preference = preferences.get_string("custom_input_styles", &default)?;
        let additional = super::additional_subtypes::create(Some(&preference))?;
        // Java evaluates a nullable IMM receiver, then this-IME id and the
        // actual array; the receiver's NPE occurs only at the invocation.
        let imm = owner.imm_nullable()?;
        let id = owner.cache()?.this_ime()?.id();
        imm.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_additional_input_method_subtypes(id.as_deref(), Some(&additional))?;
        owner.refresh_subtype_caches()
    }
    fn cache(&self) -> Result<Arc<InfoCache>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cache.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn imm(&self) -> Result<InputMethodManager, CallbackFailure> {
        self.imm_nullable()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn imm_nullable(&self) -> Result<Option<InputMethodManager>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.wrapper.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.imm.clone())
    }
    pub(crate) fn current_subtype_locale(&self) -> Result<native_locale_client::LocaleValue, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current.as_ref()
            .map(|subtype| subtype.locale.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn current_subtype(&self) -> Result<Arc<RichSubtype>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .current.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn refresh_subtype_caches(&self) -> Result<(), CallbackFailure> {
        self.cache()?.clear();
        let raw = self.imm()?.current_input_method_subtype()?;
        let subtype = RichSubtype::get(raw, self)?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current.replace(subtype);
        drop(previous);
        self.update_shortcut_ime()
    }
    pub(crate) fn my_enabled(&self, implicit: bool) -> Result<SubtypeList, CallbackFailure> {
        let info = self.cache()?.this_ime()?;
        self.cache()?.enabled(Some(&info), implicit)
    }
    pub(crate) fn has_multiple_keyboards(&self, include_other_imes: bool) -> Result<bool, CallbackFailure> {
        let cache = self.cache()?;
        let imes = if include_other_imes {
            self.imm()?.enabled_input_method_list()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        } else { vec![Some(cache.this_ime()?)] };
        let mut included = 0;
        for ime in imes {
            let ime = ime.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let subtypes = cache.enabled(Some(&ime), true)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut has_non_aux = subtypes.is_empty();
            for subtype in subtypes {
                has_non_aux |= !subtype.ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_auxiliary();
            }
            if has_non_aux { included += 1; }
            if included > 1 { return Ok(true); }
        }
        let mut keyboards = 0;
        for subtype in self.my_enabled(true)?.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
            let subtype = subtype.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if subtype.mode().as_deref().is_some_and(|mode| mode.iter().copied().eq("keyboard".encode_utf16())) {
                keyboards += 1;
            }
        }
        Ok(keyboards > 1)
    }
    fn contains(subtype: &InputMethodSubtype, list: SubtypeList) -> Result<bool, CallbackFailure> {
        for candidate in list.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
            if candidate.ok_or_else(native_throwable_sdk::null_pointer_failure)?.equals(Some(subtype))? { return Ok(true); }
        }
        Ok(false)
    }
    fn update_shortcut_ime(&self) -> Result<(), CallbackFailure> {
        let subtype = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let enabled = Self::contains(&subtype.raw, self.my_enabled(true)?)?;
        // This separate query is evaluated even when enabled is false.
        let explicit = Self::contains(&subtype.raw, self.my_enabled(false)?)?;
        let implicit = enabled && !explicit;
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).context.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.object.base()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let system_locale = resources.configuration()?.locale().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let same_language = if system_locale == subtype.locale { true } else {
            let language = system_locale.fields().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?.language;
            let new_language = subtype.locale.fields().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?.language;
            language == new_language && implicit
        };
        spacebar().lock().unwrap_or_else(std::sync::PoisonError::into_inner).system_language_same = same_language;
        let enabled = self.my_enabled(true)?;
        let previous = std::mem::replace(&mut spacebar().lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled, enabled);
        drop(previous);
        let shortcuts = self.imm()?.shortcut_input_methods_and_subtypes()?;
        // Both fields clear only after the real query succeeds, then commit Info
        // before choosing its first nullable subtype, as in the original loop.
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.shortcut_info.take(), fields.shortcut_subtype.take())
        }; drop(previous);
        if let Some((info, subtypes)) = shortcuts.into_iter().next() {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shortcut_info = Some(info);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shortcut_subtype =
                subtypes.into_iter().next().flatten();
        }
        Ok(())
    }
    pub(crate) fn find_subtype(&self, locale: &str, layout: &str) -> Result<Option<InputMethodSubtype>, CallbackFailure> {
        let info = self.cache()?.this_ime()?;
        let count = info.subtype_count();
        for index in 0..count {
            let subtype = info.subtype_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let subtype_layout = keyboard_layout(&subtype)?;
            if subtype.locale().as_deref() == Some(units(locale).as_slice()) && subtype_layout == units(layout) {
                return Ok(Some(subtype));
            }
        }
        Ok(None)
    }
}
fn java_nullable(value: Option<Vec<u16>>) -> Vec<u16> { value.unwrap_or_else(|| units("null")) }
pub(crate) fn keyboard_layout(subtype: &InputMethodSubtype) -> Result<Vec<u16>, CallbackFailure> {
    if let Some(layout) = subtype.extra_value_of(Some(&units("KeyboardLayoutSet")))? { return Ok(layout); }
    let mut key = java_nullable(subtype.locale()); key.push(u16::from(b':')); key.extend(java_nullable(subtype.extra_value()));
    if let Some(layout) = super::subtype_locale::SubtypeLocaleUtils::legacy_layout_key(&key) { return Ok(layout); }
    let mut message = units("KeyboardLayoutSet not found, use QWERTY: locale=");
    message.extend(java_nullable(subtype.locale())); message.extend(units(" extraValue=")); message.extend(java_nullable(subtype.extra_value()));
    native_log_output::warning_nullable(native_log_output::MAIN, Some(&units("SubtypeLocaleUtils")), Some(&message))?;
    Ok(units("qwerty"))
}
