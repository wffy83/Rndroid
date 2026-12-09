// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LatinIME DictionaryFacilitatorImpl instance fields and constructor.
//! The mature dictionary objects stay in this APP and its existing native engine.
use super::latin_ime::LatinContext;
use super::expandable_dictionary::{Expandable, ExpandableBinaryDictionary};
use native_handler_runtime::CallbackFailure;
use native_count_down_latch_client::CountDownLatch;
use native_locale_client::LocaleValue;
use std::{collections::HashMap, sync::{Arc, Mutex}};
use parking_lot::ReentrantMutex;

/// Original Dictionary abstract object's selected lifecycle, not a replacement authority.
pub(crate) trait Dictionary: Send + Sync {
    fn close(&self) -> Result<(), CallbackFailure>;
    // Original Dictionary.isInitialized base implementation is genuinely true;
    // collection overrides it from its actual list, not a readiness substitute.
    fn is_initialized(&self) -> bool { true }
}
pub(crate) struct DictionaryGroup {
    pub(crate) locale: Option<LocaleValue>,
    pub(crate) account: Option<Vec<u16>>,
    pub(crate) main: Mutex<Option<Arc<dyn Dictionary>>>,
    // Original DictionaryGroup prediction confidence/locale weights are read
    // by getSuggestionResults; that editing consumer is not in this startup batch.
    #[allow(dead_code)]
    pub(crate) confidence: i32,
    #[allow(dead_code)]
    pub(crate) weight_for_typing: f32,
    #[allow(dead_code)]
    pub(crate) weight_for_gesturing: f32,
    pub(crate) sub_dictionaries: Mutex<HashMap<String, Arc<dyn Expandable>>>,
}
impl DictionaryGroup {
    fn new() -> Self {
        // Original default constructor delegates with null locale/main/account
        // and empty subDicts; setMainDict(null) has no old dictionary to close.
        Self { locale: None, account: None, main: Mutex::new(None), confidence: 0,
            weight_for_typing: 1.0, weight_for_gesturing: 1.0,
            sub_dictionaries: Mutex::new(HashMap::new()) }
    }
    pub(crate) fn for_locale(locale: LocaleValue, main: Option<Arc<dyn Dictionary>>,
        account: Option<Vec<u16>>, sub_dictionaries: HashMap<String, Arc<dyn Expandable>>)
        -> Arc<Self> {
        Arc::new(Self { locale: Some(locale), account, main: Mutex::new(main), confidence: 0,
            weight_for_typing: 1.0, weight_for_gesturing: 1.0,
            sub_dictionaries: Mutex::new(sub_dictionaries) })
    }
    pub(crate) fn main(&self) -> Option<Arc<dyn Dictionary>> {
        self.main.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(crate) fn set_main(&self, dictionary: Option<Arc<dyn Dictionary>>)
        -> Result<(), CallbackFailure> {
        let old = {
            let mut field = self.main.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *field, dictionary.clone())
        };
        // Original field commits before closing the old instance. Compare the
        // object allocation, not Rust trait vtables; do not hold a storage guard
        // across virtual close, executor submission, log, or original releases.
        if let Some(old) = old {
            let same = dictionary.as_ref().map_or(false, |new|
                std::ptr::eq(Arc::as_ptr(&old) as *const (), Arc::as_ptr(new) as *const ()));
            if !same { old.close()?; }
        }
        Ok(())
    }
    pub(crate) fn sub_dictionary(&self, kind: &str) -> Option<Arc<dyn Expandable>> {
        self.sub_dictionaries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(kind).cloned()
    }
    pub(crate) fn has_dictionary(&self, kind: &str, account: Option<&[u16]>) -> bool {
        if kind == "main" { return self.main().is_some(); }
        if kind == "history" && account != self.account.as_deref() { return false; }
        self.sub_dictionaries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(kind)
    }
    fn close_dictionary(&self, kind: &str) -> Result<(), CallbackFailure> {
        if kind == "main" {
            if let Some(dictionary) = self.main() { dictionary.close()?; }
        } else {
            let dictionary = self.sub_dictionaries.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).remove(kind);
            if let Some(dictionary) = dictionary { dictionary.close()?; }
        }
        Ok(())
    }
}
pub(crate) struct SpellingWordCache {
    pub(crate) entries: Vec<(Vec<u16>, bool)>,
    // Original LruCache bound belongs to spelling lookups/puts, not reset's evictAll.
    #[allow(dead_code)]
    pub(crate) maximum_size: i32,
}
pub(crate) struct DictionaryFacilitator {
    pub(crate) group: Mutex<Arc<DictionaryGroup>>,
    pub(crate) loading_main_dictionaries: Mutex<Arc<CountDownLatch>>,
    pub(crate) original_lock: ReentrantMutex<()>,
    // Original isValidSpellingWord reads this cache; startup only clears the
    // distinct write cache. Keep both fields until that real editing consumer is paired.
    #[allow(dead_code)]
    pub(crate) valid_spelling_read_cache: Mutex<Option<Arc<Mutex<SpellingWordCache>>>>,
    pub(crate) valid_spelling_write_cache: Mutex<Option<Arc<Mutex<SpellingWordCache>>>>,
}
impl DictionaryFacilitator {
    pub(crate) fn new() -> Result<Arc<Self>, CallbackFailure> {
        let group = Arc::new(DictionaryGroup::new());
        let loading = CountDownLatch::new(0)
            .map_err(|failure| unsafe { CallbackFailure::from_uncaught(failure) })?;
        Ok(Arc::new(Self { group: Mutex::new(group),
            loading_main_dictionaries: Mutex::new(Arc::new(loading)),
            original_lock: ReentrantMutex::new(()),
            valid_spelling_read_cache: Mutex::new(None),
            valid_spelling_write_cache: Mutex::new(None) }))
    }
    // Original two methods are genuinely empty in DictionaryFacilitatorImpl.
    // Their actual Latin onStartInput/onFinishInput senders are the separate
    // receiver/binding successor, not fabricated calls in dictionary reset.
    #[allow(dead_code)]
    pub(crate) fn on_start_input(&self) {}
    #[allow(dead_code)]
    pub(crate) fn on_finish_input(&self) {}
    pub(crate) fn is_for_locale(&self, locale: Option<&LocaleValue>) -> bool {
        let group = self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        locale.map_or(false, |locale| group.locale.as_ref() == Some(locale))
    }
    pub(crate) fn is_for_account(&self, account: Option<&[u16]>) -> bool {
        self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .account.as_deref() == account
    }
    pub(crate) fn has_initialized_main_dictionary(&self) -> bool {
        let group = self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        group.main().map_or(false, |dictionary| dictionary.is_initialized())
    }
    fn group_for_locale(&self, locale: &LocaleValue) -> Option<Arc<DictionaryGroup>> {
        let group = self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if group.locale.as_ref() == Some(locale) { Some(group) } else { None }
    }
    // Preserve the original resetDictionaries arguments/evaluation order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reset_dictionaries(self: &Arc<Self>, context: LatinContext,
        new_locale: Option<&LocaleValue>, use_contacts: bool, use_personalized: bool,
        force_reload_main: bool, account: Option<&[u16]>, prefix: &[u16],
        listener: Option<LatinContext>) -> Result<(), CallbackFailure> {
        // Original permission lookup precedes findDictionaryGroupWithLocale's
        // locale.equals call, even when the caller disabled contacts.
        let contacts_granted = super::settings_values::build_compat()?.sdk <= 22
            || context.object.base()?.check_self_permission("android.permission.READ_CONTACTS")? == 0;
        let locale = new_locale.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut cleanup = Vec::new();
        // These are two separate live mDictionaryGroup reads in the original.
        // Do not carry a storage borrow through permission/factory callbacks.
        if let Some(group) = self.group_for_locale(locale) {
            for kind in ["contacts", "history", "user"] {
                if group.has_dictionary(kind, account) { cleanup.push(kind); }
            }
            if group.has_dictionary("main", account) { cleanup.push("main"); }
        }
        let existing = self.group_for_locale(locale);
        let main = if force_reload_main || existing.as_ref()
            .map_or(true, |group| !group.has_dictionary("main", account)) {
            None
        } else {
            let dictionary = existing.as_ref().unwrap().main();
            remove_cleanup(&mut cleanup, "main");
            dictionary
        };
        let mut sub_dictionaries = HashMap::new();
        // The original local HashSet has only these three immutable String
        // keys and never grows beyond capacity 16. HashMap.hash/String.hashCode
        // put history/user/contacts in buckets 11/13/14 respectively; preserve
        // that actual factory order without an APP-randomized iteration order.
        for (kind, enabled) in [("history", use_personalized), ("user", true),
            ("contacts", use_contacts && contacts_granted)] {
            if !enabled { continue; }
            // This optional personalization consumer is deferred as a whole, before either
            // factory work or reuse; any old user entry remains in the original close list.
            if kind == "user" && defer_user_startup_for_core_diagnostic()? {
                continue;
            }
            let dictionary = if existing.as_ref().map_or(true,
                |group| !group.has_dictionary(kind, account)) {
                // This is the actual new-factory point, after original settings/permission
                // and earlier dictionary factories. Existing contacts remain reusable;
                // neither permission nor preference nor a Provider result is substituted.
                if kind == "contacts" && defer_contacts_startup_for_core_diagnostic()? {
                    continue;
                }
                get_sub_dictionary(kind, context.clone(), locale, prefix, account)?
            } else {
                let dictionary = existing.as_ref().unwrap().sub_dictionary(kind);
                remove_cleanup(&mut cleanup, kind);
                dictionary
            };
            // Original setSubDict drops an actually null factory result only;
            // no missing provider/factory is converted to an empty dictionary.
            if let Some(dictionary) = dictionary {
                sub_dictionaries.insert(kind.to_owned(), dictionary);
            }
        }
        let new_group = DictionaryGroup::for_locale(locale.clone(), main,
            account.map(<[u16]>::to_vec), sub_dictionaries);
        let old = {
            let _original = self.original_lock.lock();
            let old = {
                let mut field = self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::replace(&mut *field, new_group)
            };
            if !self.has_initialized_main_dictionary() {
                self.async_reload_main(context, locale.clone(), listener.clone())?;
            }
            old
        };
        if let Some(listener) = listener {
            listener.object.on_update_main_dictionary_availability(
                self.has_initialized_main_dictionary())?;
        }
        let matching_old = if old.locale.as_ref() == Some(locale) { Some(old) } else { None };
        for kind in cleanup {
            matching_old.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .close_dictionary(kind)?;
        }
        let cache = self.valid_spelling_write_cache.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(cache) = cache {
            cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entries.clear();
        }
        Ok(())
    }
    fn async_reload_main(self: &Arc<Self>, context: LatinContext, locale: LocaleValue,
        listener: Option<LatinContext>) -> Result<(), CallbackFailure> {
        let latch = Arc::new(CountDownLatch::new(1)
            .map_err(|failure| unsafe { CallbackFailure::from_uncaught(failure) })?);
        let previous = {
            let mut field = self.loading_main_dictionaries.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *field, latch.clone())
        };
        drop(previous);
        // The original latch field commits before executor acquisition/enqueue.
        // Rejection keeps that partial state; accepted work roots the outer
        // facilitator and actual Context/listener plus the resident APP code.
        let facilitator = self.clone();
        super::executor_utils::execute_keyboard(context.clone(), move || {
            facilitator.reload_main(&context, &locale, listener.as_ref(), &latch)
        })
    }
    fn reload_main(&self, context: &LatinContext, locale: &LocaleValue,
        listener: Option<&LatinContext>, latch: &CountDownLatch) -> Result<(), CallbackFailure> {
        let Some(group) = self.group_for_locale(locale) else {
            let mut message: Vec<u16> = "Expected a dictionary group for ".encode_utf16().collect();
            message.extend(locale.locale_string().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?);
            message.extend(" but none found".encode_utf16());
            native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&"DictionaryFacilitatorImpl".encode_utf16().collect::<Vec<_>>()),
                Some(&message))?;
            // Original return skips countDown; this is not a finally tail.
            return Ok(());
        };
        let main: Arc<dyn Dictionary> =
            super::dictionary_factory::create_main_dictionary(context, Some(locale))?;
        {
            let _original = self.original_lock.lock();
            // Original tests the captured group's final locale, not a fresh
            // mDictionaryGroup snapshot after a concurrent reset.
            if group.locale.as_ref() == Some(locale) { group.set_main(Some(main))?; }
            else { main.close()?; }
        }
        if let Some(listener) = listener {
            listener.object.on_update_main_dictionary_availability(
                self.has_initialized_main_dictionary())?;
        }
        latch.count_down();
        Ok(())
    }
    // Original LatinIME.onDestroy calls this lifecycle tail. Its complete
    // Service/receiver successor is isolated, not part of this startup query batch.
    #[allow(dead_code)]
    pub(crate) fn close_dictionaries(&self) -> Result<(), CallbackFailure> {
        let old = {
            let _original = self.original_lock.lock();
            let mut field = self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *field, Arc::new(DictionaryGroup::new()))
        };
        // Original ALL_DICTIONARY_TYPES order. Replace the group first so its
        // strong dictionary Context fields no longer form a Service-owned ring;
        // accepted close jobs retain the complete old object until release.
        for kind in ["main", "contacts", "history", "user"] {
            old.close_dictionary(kind)?;
        }
        Ok(())
    }
    pub(crate) fn clear_user_history_dictionary(&self) -> Result<bool, CallbackFailure> {
        let group = self.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(dictionary) = group.sub_dictionary("history") else { return Ok(false); };
        ExpandableBinaryDictionary::async_clear(dictionary)?;
        Ok(true)
    }
}

fn remove_cleanup(cleanup: &mut Vec<&'static str>, kind: &str) {
    if let Some(index) = cleanup.iter().position(|row| *row == kind) { cleanup.remove(index); }
}

fn defer_user_startup_for_core_diagnostic() -> Result<bool, CallbackFailure> {
    // Reuse the existing contacts deferral's immutable boot selections and shared property API.
    // Do not instantiate a dictionary, observer or queued reload on this diagnostic branch.
    let integration = native_system_properties_read_sdk::get_boolean(
        "ro.boot.native_core_diagnostic_ams_ready", false)?;
    let core = native_system_properties_read_sdk::get_boolean(
        "ro.boot.native_core_diagnostic", false)?;
    if !core && !integration { return Ok(false); }
    native_log_output::warning_nullable(native_log_output::MAIN,
        Some(&"DictionaryFacilitatorImpl".encode_utf16().collect::<Vec<_>>()),
        Some(&"CORE DIAGNOSTIC: user dictionary loading DEFERRED (factory, observer and asynchronous provider query); shared acore/Contacts startup is outside the current minimum; NOT normal product or dictionary readiness"
            .encode_utf16().collect::<Vec<_>>()))?;
    Ok(true)
}

fn defer_contacts_startup_for_core_diagnostic() -> Result<bool, CallbackFailure> {
    // Same two existing immutable boot selections as the host, through the already-issued
    // Framework SystemProperties API SDK. No APP property parser/cache/selection authority.
    let integration = native_system_properties_read_sdk::get_boolean(
        "ro.boot.native_core_diagnostic_ams_ready", false)?;
    let core = native_system_properties_read_sdk::get_boolean(
        "ro.boot.native_core_diagnostic", false)?;
    if !core && !integration { return Ok(false); }
    native_log_output::warning_nullable(native_log_output::MAIN,
        Some(&"DictionaryFacilitatorImpl".encode_utf16().collect::<Vec<_>>()),
        Some(&"CORE DIAGNOSTIC: contacts dictionary startup NOT_IMPLEMENTED/DEFERRED (factory, ContactsManager registration and asynchronous fill); real preference/READ_CONTACTS unchanged; NOT normal product or completed personalization"
            .encode_utf16().collect::<Vec<_>>()))?;
    Ok(true)
}

fn get_sub_dictionary(kind: &str, context: LatinContext, locale: &LocaleValue,
    prefix: &[u16], account: Option<&[u16]>) -> Result<Option<Arc<dyn Expandable>>, CallbackFailure> {
    // The original map has a known static factory for each represented class;
    // no reflection or class loading mechanism is simulated. A thrown original
    // Throwable still crosses Method.invoke's observable wrapper boundary.
    let result: Result<Arc<dyn Expandable>, CallbackFailure> = match kind {
        "history" => super::user_history_dictionary::UserHistoryDictionary::get(context, locale, account)
            .map(|dictionary| dictionary as Arc<dyn Expandable>),
        "user" => super::user_dictionary::UserDictionary::get(context, locale, None, prefix, account)
            .map(|dictionary| dictionary as Arc<dyn Expandable>),
        "contacts" => return Err(super::latin_ime::invariant(
            "LatinIME granted ContactsBinaryDictionary factory/Provider consumer is not paired")),
        _ => return Ok(None), // The actual original DICT_TYPE_TO_CLASS has no class for this key.
    };
    match result {
        Ok(dictionary) => Ok(Some(dictionary)),
        Err(original) => {
            let failure = native_throwable_sdk::invocation_target_exception_cause(Some(&original));
            if !native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::InvocationTarget) {
                // Opaque Native failures and constructor errors are not the
                // original reflection catch, and may not turn into absence.
                return Err(failure);
            }
            let mut message: Vec<u16> = "Cannot create dictionary: ".encode_utf16().collect();
            message.extend(kind.encode_utf16());
            let readout = native_throwable_sdk::failure_throwable(&failure)
                .ok_or_else(|| failure.clone())?;
            // The original checked wrapper and its exact target remain owned
            // through the synchronous original Log.e Throwable overload.
            native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                &"DictionaryFacilitatorImpl".encode_utf16().collect::<Vec<_>>(),
                &message, &readout)?;
            Ok(None)
        },
    }
}
