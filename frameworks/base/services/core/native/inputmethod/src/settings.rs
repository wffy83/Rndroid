// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputMethodUtils.InputMethodSettings's startup settings, on the same per-user resolver.
//! The copy-on-write map is the original pre-unlock store, not a second provider cache.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::{boundary, MethodMap};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_content_runtime,
    native_content_settings_client, native_handler_runtime, native_input_method_info,
    native_input_method_subtype, native_system_resources_client};
use native_context_impl::NativeApplicationContext;
use native_content_settings_client::NativeSettingsIntClient;
use native_handler_runtime::CallbackFailure;
use native_input_method_info::InputMethodInfo;
use native_input_method_subtype::InputMethodSubtype;
use native_system_resources_client::Resources;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

const ENABLED: &str = "enabled_input_methods";
const DEFAULT: &str = "default_input_method";
const VOICE: &str = "default_voice_input_method";
const SUBTYPE: &str = "selected_input_method_subtype";
const HISTORY: &str = "input_methods_subtype_history";
const SHOW_WITH_HARD_KEYBOARD: &str = "show_ime_with_hard_keyboard";

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct UserContent {
    context: NativeApplicationContext,
    resources: Option<Resources>,
    resolver: native_content_runtime::NativeContentResolver,
    settings: NativeSettingsIntClient,
}

impl UserContent {
    fn new(context: &NativeApplicationContext, user: i32) -> Result<Self, CallbackFailure> {
        let context = if context.registration_user_id() == user { context.clone() } else {
            let user = u32::try_from(user).map_err(|_| boundary(
                "InputMethodSettings requires the original concrete current UserHandle"))?;
            context.create_system_context_as_user(user)
        };
        // Original initContentWithUserContext: Context assignment, then Resources, then resolver.
        let resources = context.context_resources().map_err(crate::input_method::resource_failure)?;
        let resolver = context.content_resolver().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
        let settings = native_content_settings_client::attach_d01_d03_settings_consumers(
            resolver.clone()).map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?.integers();
        Ok(Self { context, resources, resolver, settings })
    }
}

struct Fields {
    current_user: i32,
    copy_on_write: bool,
    copy_on_write_data: BTreeMap<String, Option<String>>,
    enabled_cache: String,
}

/// Original per-IMMS settings object. The owner supplies its actual mMethodMap allocation.
/// All *Locked methods are called under the original ImfLock; short field guards never span
/// a provider operation or a derived Context construction.
pub struct InputMethodSettings {
    method_map: Arc<Mutex<MethodMap>>,
    user_content: Mutex<UserContent>,
    fields: Mutex<Fields>,
    current_profile_ids: Mutex<Vec<i32>>,
}

impl InputMethodSettings {
    /// Original constructor: capture the map, initialize user Context, then switchCurrentUser.
    pub fn new(context: &NativeApplicationContext, method_map: Arc<Mutex<MethodMap>>,
        user: i32, copy_on_write: bool) -> Result<Self, CallbackFailure> {
        let result = Self { method_map, user_content: Mutex::new(UserContent::new(context, user)?),
            fields: Mutex::new(Fields { current_user: 0, copy_on_write: false,
                copy_on_write_data: BTreeMap::new(), enabled_cache: String::new() }),
            current_profile_ids: Mutex::new(Vec::new()) };
        result.switch_current_user(user, copy_on_write)?;
        Ok(result)
    }

    /// Clear COW/cache on user or mode change before the original Context reinitialization.
    /// The original profile array is intentionally not cleared by this method.
    pub fn switch_current_user(&self, user: i32, copy_on_write: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = lock(&self.fields);
            if fields.current_user != user || fields.copy_on_write != copy_on_write {
                fields.copy_on_write_data.clear();
                fields.enabled_cache.clear();
            }
        }
        let context = lock(&self.user_content).context.clone();
        if context.registration_user_id() != user {
            let user_id = u32::try_from(user).map_err(|_| boundary(
                "InputMethodSettings requires the original concrete current UserHandle"))?;
            let context = context.create_system_context_as_user(user_id);
            // Preserve initContentWithUserContext's published assignment prefix, including
            // an exception from the later resolver getter: don't roll back mUserAwareContext.
            let previous = std::mem::replace(&mut lock(&self.user_content).context, context.clone());
            drop(previous);
            let resources = context.context_resources().map_err(crate::input_method::resource_failure)?;
            let previous = std::mem::replace(&mut lock(&self.user_content).resources, resources);
            drop(previous);
            let resolver = context.content_resolver().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
            let previous = std::mem::replace(&mut lock(&self.user_content).resolver, resolver.clone());
            drop(previous);
            let settings = native_content_settings_client::attach_d01_d03_settings_consumers(resolver)
                .map_err(|error| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?.integers();
            let previous = std::mem::replace(&mut lock(&self.user_content).settings, settings);
            drop(previous);
        }
        let mut fields = lock(&self.fields);
        fields.current_user = user;
        fields.copy_on_write = copy_on_write;
        Ok(())
    }

    /// Original current user, read at each original caller site rather than cached by IMMS.
    pub fn current_user_id(&self) -> i32 { lock(&self.fields).current_user }

    /// Same nullable Resources obtained during initContentWithUserContext.
    pub fn resources(&self) -> Option<Resources> { lock(&self.user_content).resources.clone() }

    /// Same resolver for the original SettingsObserver registrations.
    pub fn resolver(&self) -> native_content_runtime::NativeContentResolver {
        lock(&self.user_content).resolver.clone()
    }

    /// Same Context for user-specific provider/package calls, not a reconstructed attribution.
    pub fn user_context(&self) -> NativeApplicationContext { lock(&self.user_content).context.clone() }

    /// Original settings-object monitor protects its profile array independently of ImfLock.
    pub fn set_current_profile_ids(&self, ids: Vec<i32>) { *lock(&self.current_profile_ids) = ids; }

    /// Includes the current user before scanning the original profile array.
    pub fn is_current_profile(&self, user: i32) -> bool {
        let profiles = lock(&self.current_profile_ids);
        user == self.current_user_id() || profiles.contains(&user)
    }

    fn get_string(&self, key: &str, fallback: Option<&str>)
        -> Result<Option<String>, CallbackFailure> {
        let (cached, user) = {
            let fields = lock(&self.fields);
            (if fields.copy_on_write { fields.copy_on_write_data.get(key).cloned() } else { None },
                fields.current_user)
        };
        let value = match cached {
            Some(value) => value,
            None => {
                let settings = lock(&self.user_content).settings.clone();
                settings.secure_string_for_user(key, user)?
            }
        };
        Ok(value.or_else(|| fallback.map(str::to_owned)))
    }

    fn put_startup_string(&self, key: &str, value: Option<&str>)
        -> Result<(), CallbackFailure> {
        // These original startup writer keys are not members of Secure's clone-to-managed
        // set (Settings.java11636). SHOW_IME_WITH_HARD_KEYBOARD's separate setter is not here.
        let user = {
            let mut fields = lock(&self.fields);
            if fields.copy_on_write {
                fields.copy_on_write_data.insert(key.to_owned(), value.map(str::to_owned));
                return Ok(());
            }
            fields.current_user
        };
        let settings = lock(&self.user_content).settings.clone();
        // Java's void private writer ignores a genuine false provider write result.
        let _ = settings.secure_put_string_for_user(key, value, user)?;
        Ok(())
    }

    fn get_int(&self, key: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        let (cached, user) = {
            let fields = lock(&self.fields);
            (if fields.copy_on_write { fields.copy_on_write_data.get(key).cloned() } else { None },
                fields.current_user)
        };
        if let Some(value) = cached {
            return match value {
                None => Ok(fallback),
                Some(value) => native_decimal_parse::i32_from_utf16(
                    &value.to_utf16_vec()).ok_or_else(|| {
                    let message: Vec<_> = format!("For input string: \"{value}\"").to_utf16_vec();
                    native_throwable_sdk::number_format_message(Some(&message))
                }),
            };
        }
        let settings = lock(&self.user_content).settings.clone();
        settings.secure_for_user(key, fallback, user)
    }

    /// Each read refreshes the original enabled-string field, including empty-on-null.
    pub fn enabled_input_methods_string(&self) -> Result<String, CallbackFailure> {
        let value = self.get_string(ENABLED, Some(""))?.expect("non-null original default");
        lock(&self.fields).enabled_cache = value.clone();
        Ok(value)
    }

    /// SimpleStringSplitter retains interior empty tokens but no trailing empty token.
    pub fn enabled_methods_and_subtypes(&self) -> Result<Vec<(String, Vec<String>)>, CallbackFailure> {
        Ok(Self::parse_enabled(&self.enabled_input_methods_string()?))
    }

    fn parse_enabled(value: &str) -> Vec<(String, Vec<String>)> {
        if value.is_empty() { return Vec::new(); }
        value.split_terminator(':').filter_map(|entry| {
            let mut parts = entry.split_terminator(';');
            parts.next().map(|id| (id.to_owned(), parts.map(str::to_owned).collect()))
        }).collect()
    }

    /// Original ordering and duplicate IDs are retained; unknown/VR-only entries are excluded.
    pub fn enabled_input_method_list(&self) -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        let enabled = self.enabled_methods_and_subtypes()?;
        let map = lock(&self.method_map);
        Ok(enabled.into_iter().filter_map(|(id, _)| map.get(&id)
            .filter(|info| !info.is_vr_only()).cloned()).collect())
    }

    /// Includes unknown IDs exactly as the original setting parser, before the PM query.
    pub fn enabled_input_method_names(&self) -> Result<Vec<String>, CallbackFailure> {
        Ok(self.enabled_methods_and_subtypes()?.into_iter().map(|(id, _)| id).collect())
    }

    /// The false-reload branch uses the original cache, not another provider read.
    pub fn append_and_put_enabled_input_method(&self, id: &str, reload: bool)
        -> Result<(), CallbackFailure> {
        if reload { let _ = self.enabled_input_methods_string()?; }
        let cached = lock(&self.fields).enabled_cache.clone();
        let value = if cached.is_empty() { id.to_owned() } else { format!("{cached}:{id}") };
        self.put_enabled_input_methods_string(Some(&value))
    }

    /// Null/empty write coalesces to provider null only here, then updates the cache after write.
    pub fn put_enabled_input_methods_string(&self, value: Option<&str>)
        -> Result<(), CallbackFailure> {
        self.put_startup_string(ENABLED, value.filter(|value| !value.is_empty()))?;
        lock(&self.fields).enabled_cache = value.unwrap_or_default().to_owned();
        Ok(())
    }

    /// Original explicitly enabled subtype enumeration: XML order, then saved hashes.
    pub fn explicitly_enabled_subtypes(&self, info: &InputMethodInfo)
        -> Result<Vec<Arc<InputMethodSubtype>>, CallbackFailure> {
        for (id, hashes) in self.enabled_methods_and_subtypes()? {
            let candidate = lock(&self.method_map).get(&id).cloned();
            if candidate.as_ref().map_or(false, |candidate| candidate.id() == info.id()) {
                let mut result = Vec::new();
                for subtype in info.subtypes() {
            let subtype = subtype?;
                    for hash in &hashes {
                        if subtype.hash_code().to_string() == *hash { result.push(subtype.clone()); }
                    }
                }
                return Ok(result);
            }
        }
        Ok(Vec::new())
    }

    /// Original explicit-or-implicit read followed by InputMethodSubtype.sort's ID equality.
    /// Every source here comes from this Info's XML array, so the remaining HashSet is empty;
    /// the returned objects are those same XML objects, not hash-only reconstructions.
    pub fn enabled_subtypes(&self, info: &Arc<InputMethodInfo>, allow_implicit: bool)
        -> Result<Vec<Arc<InputMethodSubtype>>, CallbackFailure> {
        let mut enabled = self.explicitly_enabled_subtypes(info)?;
        if allow_implicit && enabled.is_empty() {
            let resources = self.resources().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            enabled = crate::input_method::locale_matching::implicitly_applicable(&resources, info)?;
        }
        let mut sorted = Vec::new();
        for subtype in info.subtypes() {
            let subtype = subtype?;
            if enabled.iter().any(|entry| entry.as_ref() == subtype.as_ref()) {
                sorted.push(subtype.clone());
                enabled.retain(|entry| entry.as_ref() != subtype.as_ref());
            }
        }
        // No unrelated subtype is produced by either input above. Don't invent a
        // traversal order for arbitrary caller-supplied HashSet leftovers.
        debug_assert!(enabled.is_empty());
        Ok(sorted)
    }

    /// Original getLastSubtypeForInputMethodLocked: enabled-list read precedes history read,
    /// and an enabled IME with an invalid/disabled saved subtype returns the literal "-1".
    pub fn last_subtype_for_input_method(&self, requested: Option<&str>)
        -> Result<Option<String>, CallbackFailure> {
        let enabled = self.enabled_methods_and_subtypes()?;
        let history = self.subtype_history()?;
        for (ime, subtype_hash) in history {
            if requested.filter(|id| !id.is_empty()).map_or(false, |id| id != ime) { continue; }
            for (enabled_ime, explicit_hashes) in &enabled {
                if enabled_ime != &ime { continue; }
                let info = lock(&self.method_map).get(&ime).cloned();
                if explicit_hashes.is_empty() {
                    if let Some(info) = info.filter(|info| info.subtype_count() != 0) {
                        let resources = self.resources()
                            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                        for subtype in crate::input_method::locale_matching::implicitly_applicable(&resources, &info)? {
                            if subtype.hash_code().to_string() == subtype_hash {
                                return Ok(Some(subtype_hash));
                            }
                        }
                    }
                } else {
                    for explicit in explicit_hashes {
                        if explicit != &subtype_hash { continue; }
                        // Original NumberFormatException catch returns NOT_A_SUBTYPE_ID_STR;
                        // no Throwable is manufactured when the pure original parse rejects it.
                        let hash = native_decimal_parse::i32_from_utf16(
                            &subtype_hash.to_utf16_vec());
                        if match (hash, info.as_ref()) {
                            (Some(hash), Some(info)) => info.subtype_index_for_hash(hash)? >= 0,
                            _ => false,
                        } {
                            return Ok(Some(explicit.clone()));
                        }
                        return Ok(Some("-1".to_owned()));
                    }
                }
                return Ok(Some("-1".to_owned()));
            }
        }
        Ok(None)
    }

    /// Nullable DEFAULT_INPUT_METHOD is not coalesced to an empty ID by its getter.
    pub fn selected_input_method(&self) -> Result<Option<String>, CallbackFailure> {
        self.get_string(DEFAULT, None)
    }
    /// Original nullable string write; callers determine the null/empty value.
    pub fn put_selected_input_method(&self, id: Option<&str>) -> Result<(), CallbackFailure> {
        self.put_startup_string(DEFAULT, id)
    }
    /// Original default voice selection is independent of current keyboard selection.
    pub fn default_voice_input_method(&self) -> Result<Option<String>, CallbackFailure> {
        self.get_string(VOICE, None)
    }

    /// Original same-UID PMS check, then live additional map commit/save. A failed
    /// save keeps the committed map and does not enter the normal-only rebuild.
    pub(super) fn set_additional_input_method_subtypes(&self, id: &[u16],
        values: Vec<Option<Arc<InputMethodSubtype>>>, additional: &crate::input_method::AdditionalSubtypeMap,
        manager: Option<&native_framework::native_package_manager_internal_client::PackageManagerInternal>,
        caller: i32) -> Result<bool, CallbackFailure> {
        let info = lock(&self.method_map).get_utf16(id).cloned();
        let Some(info) = info else { return Ok(false); };
        let manager = manager.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        if !manager.is_same_app(Some(info.package_name()), caller, caller.div_euclid(100_000))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)? { return Ok(false); }
        if values.is_empty() { additional.remove(info.id()); }
        else { additional.insert(info.id().to_owned(), values); }
        crate::input_method::additional_subtypes::save(additional, &self.method_map, self.current_user_id())?;
        Ok(true)
    }

    /// Original getCurrentInputMethodSubtypeForNonCurrentUsers; this never mutates
    /// the live service's current-subtype field or substitutes the current user's settings.
    pub(super) fn current_input_method_subtype_for_non_current_user(&self)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        let Some(selected) = self.selected_input_method()? else { return Ok(None); };
        let info = lock(&self.method_map).get(&selected).cloned();
        let Some(info) = info.filter(|info| info.subtype_count() != 0) else { return Ok(None); };
        let hash = self.selected_subtype_hash()?;
        if hash != -1 {
            let index = info.subtype_index_for_hash(hash)?;
            if index >= 0 { return info.subtype_at(index); }
        }
        let enabled = self.enabled_subtypes(&info, true)?;
        if enabled.is_empty() { return Ok(None); }
        if enabled.len() == 1 { return Ok(Some(enabled[0].clone())); }
        let resources = lock(&self.user_content).resources.clone()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let mode: Vec<_> = "keyboard".to_utf16_vec();
        let first = crate::input_method::locale_matching::last_resort(&resources, &enabled, Some(&mode), None, true)?;
        match first {
            Some(subtype) => Ok(Some(subtype)),
            None => crate::input_method::locale_matching::last_resort(&resources, &enabled, None, None, true),
        }
    }

    /// Original default voice write on this same resolver/COW map.
    pub fn put_default_voice_input_method(&self, id: &str) -> Result<(), CallbackFailure> {
        self.put_startup_string(VOICE, Some(id))
    }
    /// Original selected subtype hash, default NOT_A_SUBTYPE_ID.
    pub fn selected_subtype_hash(&self) -> Result<i32, CallbackFailure> { self.get_int(SUBTYPE, -1) }
    /// Original putIntForUser, with the same COW representation and ignored false result.
    pub fn put_selected_subtype(&self, hash: i32) -> Result<(), CallbackFailure> {
        let user = {
            let mut fields = lock(&self.fields);
            if fields.copy_on_write {
                fields.copy_on_write_data.insert(SUBTYPE.to_owned(), Some(hash.to_string()));
                return Ok(());
            }
            fields.current_user
        };
        let settings = lock(&self.user_content).settings.clone();
        let _ = settings.secure_put_int_for_user(SUBTYPE, hash, user)?;
        Ok(())
    }
    /// Original MenuController startup read, with ==1 rather than !=0.
    pub fn show_ime_with_hard_keyboard(&self) -> Result<bool, CallbackFailure> {
        Ok(self.get_int(SHOW_WITH_HARD_KEYBOARD, 0)? == 1)
    }
    /// Resolves the selected hash only after the original map lookup succeeds.
    pub fn selected_subtype_id(&self, id: &str) -> Result<i32, CallbackFailure> {
        let info = match lock(&self.method_map).get(id).cloned() {
            Some(info) => info, None => return Ok(-1),
        };
        let hash = self.selected_subtype_hash()?;
        info.subtype_index_for_hash(hash)
    }

    fn subtype_history(&self) -> Result<Vec<(String, String)>, CallbackFailure> {
        let value = self.get_string(HISTORY, Some(""))?.expect("non-null original history default");
        if value.is_empty() { return Ok(Vec::new()); }
        Ok(value.split_terminator(':').filter_map(|entry| {
            let mut parts = entry.split_terminator(';');
            parts.next().map(|id| (id.to_owned(), parts.next().unwrap_or("-1").to_owned()))
        }).collect())
    }

    /// Auxiliary subtype history is intentionally omitted; null current subtype stores -1.
    pub fn save_current_input_method_and_subtype_to_history(&self, id: Option<&str>,
        subtype: Option<&InputMethodSubtype>) -> Result<(), CallbackFailure> {
        if subtype.map_or(false, InputMethodSubtype::is_auxiliary) { return Ok(()); }
        let hash = subtype.map_or(-1, InputMethodSubtype::hash_code).to_string();
        let mut history = self.subtype_history()?;
        if let Some(index) = history.iter().position(|(existing, _)| Some(existing.as_str()) == id) {
            history.remove(index); // original removes only the first equal history entry
        }
        let mut result = String::new();
        if let Some(id) = id.filter(|id| !id.is_empty()) { result.push_str(id); result.push(';'); result.push_str(&hash); }
        for (id, hash) in history {
            if !result.is_empty() { result.push(':'); }
            result.push_str(&id);
            result.push(';');
            result.push_str(if hash.is_empty() { "-1" } else { &hash });
        }
        self.put_startup_string(HISTORY, (!result.is_empty()).then_some(result.as_str()))
    }
}
