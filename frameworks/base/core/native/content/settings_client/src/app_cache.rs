// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NameValueCache state, compiled only in the original process-shared Framework owner.
//! The Config prefix path shares this same cache and provider holder in every process.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_process_uid;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{abi, export_content_error, holder, Holder};
use crate::native_content_runtime::{ContentArguments, ContentCall, ContentError, ContentQuery,
    ContentResolverClient, ContentUri, ContentValue, MemoryIntArray};
use native_memory_int_array_client::Error as ArrayError;
use std::{collections::BTreeMap, ffi::c_void};
#[cfg(target_os = "android")]
#[path = "app_cache_global_uri.rs"]
mod global_uri;

#[cfg(target_os = "android")]
fn global_content_uri() -> std::sync::Arc<crate::native_uri::Uri> {
    static CONTENT_URI: std::sync::Mutex<Option<std::sync::Arc<crate::native_uri::Uri>>> =
        std::sync::Mutex::new(None);
    CONTENT_URI.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| std::sync::Arc::new(crate::native_uri::Uri::parse(
            &"content://settings/global".to_utf16_vec())))
        .clone()
}

/// Same Global CONTENT_URI field and original unmoved transition scale name.
/// # Safety
/// output receives one owned original Uri lease.
// API: M:android.provider.Settings.Global#getUriFor(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_transition_scale_uri(output: *mut native_uri_abi::UriReference) {
    output.write(crate::native_uri::sdk_reference(std::sync::Arc::new(global_content_uri()
        .with_appended_path(Some(&"transition_animation_scale".to_utf16_vec())))));
}

/// Original Global.getUriFor names consumed by the two Debug echo observers.
/// No value/provider lookup is performed by this class-field URI operation.
/// # Safety
/// output is writable for one owned Uri reference.
// API: M:android.provider.Settings.Global#getUriFor(String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_log_echo_uri(tag_path: bool,
    output: *mut native_uri_abi::UriReference) {
    let base = global_content_uri();
    let name = if tag_path { "systemui/tag" } else { "systemui/buffer" };
    output.write(crate::native_uri::sdk_reference(std::sync::Arc::new(base.with_appended_path(
        Some(&name.to_utf16_vec())))));
}

const TRACK: &str = "_track_generation";
const INDEX: &str = "_generation_index";
const GENERATION: &str = "_generation";

struct Tracker { array: MemoryIntArray, index: i32, current: i32 }
impl Tracker {
    fn changed(&mut self) -> Result<bool, ArrayError> {
        let current = self.array.get(self.index)?;
        if current >= 0 {
            if current == self.current { return Ok(false); }
            self.current = current;
        }
        Ok(true)
    }
}
impl Drop for Tracker {
    fn drop(&mut self) {
        // In system_server this is the provider's same backing object. Drop still
        // releases this reference, but must not close the provider-owned array.
        if !super::is_in_system_server() && !self.array.is_closed() {
            if let Err(error) = self.array.close() {
                log::error!(target: "Settings", "Error closing backing array: {error}");
            }
        }
    }
}

#[derive(Default)]
pub(super) struct AppValueCache {
    values: BTreeMap<String, Option<String>>,
    trackers: BTreeMap<String, Tracker>,
}
impl AppValueCache {
    fn changed(&mut self, name: &str) -> Result<Option<bool>, ContentError> {
        let Some(tracker) = self.trackers.get_mut(name) else { return Ok(None); };
        match tracker.changed() {
            Ok(changed) => Ok(Some(changed)),
            Err(error @ ArrayError::Io { .. }) => {
                log::error!(target: "Settings", "Error getting current generation: {error}");
                log::error!(target: "Settings", "Error accessing generation tracker - removing");
                self.trackers.remove(name);
                self.values.remove(name);
                Ok(Some(true))
            }
            Err(error) => Err(ContentError::Original(
                native_handler_runtime::CallbackFailure::new(error))),
        }
    }
    fn cache_if_current(&mut self, name: &str, value: &Option<String>) -> Result<(), ContentError> {
        if self.changed(name)? == Some(false) {
            self.values.insert(name.to_owned(), value.clone());
        }
        Ok(())
    }
}

fn result_value(values: &mut BTreeMap<String, ContentValue>) -> Result<Option<String>, ContentError> {
    match values.remove("value") {
        None | Some(ContentValue::Null) => Ok(None),
        Some(ContentValue::String(value)) => Ok(Some(value)),
        Some(_) => Err(ContentError::Operation("Settings value is not a string".to_owned())),
    }
}

impl Holder {
    fn put_global_string(&self, resolver: ContentResolverClient, resolver_user: i32,
        user: i32, name: &str, value: Option<&str>) -> Result<bool, ContentError> {
        self.put_string(resolver, resolver_user, user, "global", name, value)
    }
    fn put_string(&self, resolver: ContentResolverClient, resolver_user: i32,
        user: i32, table: &str, name: &str, value: Option<&str>) -> Result<bool, ContentError> {
        // NameValueCache constructs its Bundle before acquiring its existing
        // provider. The target _user is independent of the resolver's user.
        let extras = ContentArguments(BTreeMap::from([
            ("value".to_owned(), value.map_or(ContentValue::Null,
                |value| ContentValue::String(value.to_owned()))),
            ("_user".to_owned(), ContentValue::Integer(i64::from(user))),
        ]));
        let provider = self.get(resolver.clone(), resolver_user)?;
        let attribution = resolver.attribution();
        let call = ContentCall { authority: "settings".to_owned(),
            method: format!("PUT_{table}"), argument: Some(name.to_owned()),
            extras: Some(extras) };
        match provider.call(&attribution, &call) {
            Ok(_) => Ok(true),
            Err(error) if error.is_provider_remote_exception() => {
                super::logging::failed_operation(
                    format!("Can't set key {name} in content://settings/{table}"), error)?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
    fn read_prefix(&self, resolver: ContentResolverClient, user: i32, prefix: &str,
        names: &[String]) -> Result<BTreeMap<String, Option<String>>, ContentError> {
        let mut current = -1;
        let mut needs_tracker = false;
        {
            let mut cache = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if cache.trackers.contains_key(prefix) {
                if cache.changed(prefix)? == Some(true) {
                    cache.values.retain(|key, _| !key.starts_with(prefix));
                } else if cache.values.contains_key(prefix) {
                    return Ok(select_prefix(&cache.values, prefix, names));
                }
                if let Some(tracker) = cache.trackers.get(prefix) { current = tracker.current; }
            } else { needs_tracker = true; }
        }
        let attribution = resolver.attribution();
        let provider = self.get(resolver, user)?;
        let mut extras = BTreeMap::from([("_prefix".to_owned(), ContentValue::String(prefix.to_owned()))]);
        if needs_tracker { extras.insert(TRACK.to_owned(), ContentValue::Null); }
        let call = ContentCall { authority: "settings".to_owned(), method: "LIST_config".to_owned(),
            argument: None, extras: Some(ContentArguments(extras)) };
        let response = {
            // Provider acquisition, cache/permission work and argument construction precede
            // this original workaround. Restore identity before decoding even a failed call.
            let namespace = prefix.strip_suffix('/').unwrap_or(prefix);
            let _identity = (namespace == "device_policy_manager" && super::is_in_system_server()
                && native_binder_process::BinderTransactionContext::capture().calling_uid()
                    != native_process_uid::my_uid() as u32)
                .then(native_binder_process::BinderCallingIdentity::clear);
            provider.call(&attribution, &call)
        };
        let response = match response {
            Ok(Some(response)) => response,
            Ok(None) => return Ok(BTreeMap::new()),
            Err(error) if error.is_provider_remote_exception() => return Ok(BTreeMap::new()),
            Err(error) => return Err(error),
        };
        let mut values = response.values.ok_or_else(||
            ContentError::NullPointer("Config call result has no values map".to_owned()))?.0;
        // These three fields belong to the call result, outside the original Config map.
        let array = values.remove(TRACK);
        let index = values.remove(INDEX);
        let generation = values.remove(GENERATION);
        let mut flags = BTreeMap::new();
        for (name, value) in values {
            let value = match value {
                ContentValue::Null => None,
                ContentValue::String(value) => Some(value),
                _ => return Err(ContentError::Operation("Config value is not a string".to_owned())),
            };
            flags.insert(name, value);
        }
        let selected = if names.is_empty() { flags.clone() } else {
            flags.iter().filter(|(key, _)| names.contains(key))
                .map(|(key, value)| (key.clone(), value.clone())).collect()
        };
        let mut cache = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if needs_tracker {
            if let (Some(ContentValue::MemoryIntArray(array)), Some(ContentValue::Integer(index))) = (array, index) {
                let index = index as i32;
                if index >= 0 {
                    current = match generation { Some(ContentValue::Integer(value)) => value as i32, _ => 0 };
                    cache.trackers.insert(prefix.to_owned(), Tracker { array, index, current });
                }
            }
        }
        // Original getStringsForPrefix compares the tracker snapshot, not another
        // atomic read: a concurrent reader may already have advanced this snapshot.
        if cache.trackers.get(prefix).map(|tracker| tracker.current) == Some(current) {
            cache.values.extend(flags);
            cache.values.insert(prefix.to_owned(), None);
        }
        Ok(selected)
    }

    fn read_app(&self, resolver: ContentResolverClient, table: &str, user: i32, process_user: i32,
        name: &str) -> Result<Option<String>, ContentError> {
        let is_self = user == process_user;
        if is_self {
            let mut cache = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match cache.changed(name)? {
                Some(false) => if let Some(value) = cache.values.get(name) { return Ok(value.clone()); },
                Some(true) => { cache.values.remove(name); cache.trackers.remove(name); }
                None => {}
            }
        }
        let attribution = resolver.attribution();
        // The holder acquires the provider from the resolver's Context. The
        // requested Settings user, including USER_CURRENT, travels in _user
        // for SettingsProvider and its incoming-user permission check.
        let resolver_user = resolver.context_user_id()?;
        let provider = self.get(resolver, resolver_user)?;
        let mut extras = BTreeMap::new();
        if !is_self { extras.insert("_user".to_owned(), ContentValue::Integer(i64::from(user))); }
        if is_self { extras.insert(TRACK.to_owned(), ContentValue::Null); }
        let call = ContentCall { authority: "settings".to_owned(), method: format!("GET_{table}"),
            argument: Some(name.to_owned()), extras: Some(ContentArguments(extras)) };
        match provider.call(&attribution, &call) {
            Ok(Some(result)) => {
                let mut values = result.values.unwrap_or_default().0;
                let value = result_value(&mut values)?;
                if is_self {
                    let mut cache = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let array = match values.remove(TRACK) {
                        Some(ContentValue::MemoryIntArray(array)) => Some(array),
                        _ => None,
                    };
                    let index = match values.remove(INDEX) {
                        Some(ContentValue::Integer(value)) => value as i32, _ => -1,
                    };
                    if let Some(array) = array.filter(|_| index >= 0) {
                        let current = match values.remove(GENERATION) {
                            Some(ContentValue::Integer(value)) => value as i32, _ => 0,
                        };
                        cache.trackers.insert(name.to_owned(), Tracker { array, index, current });
                    }
                    cache.cache_if_current(name, &value)?;
                }
                return Ok(value);
            }
            Ok(None) => {}
            Err(error) if error.is_provider_remote_exception() => {}
            Err(error) => return Err(error),
        }
        let query = ContentQuery {
            uri: ContentUri::parse(format!("content://settings/{table}"))?,
            projection: Some(vec!["value".to_owned()]),
            arguments: ContentArguments::sql_query(Some("name=?"),
                Some(&[Some(name.to_utf16_vec())]), None),
        };
        let value = match provider.query(&attribution, &query) {
            Ok(Some(result)) => match result.rows.first().and_then(|row| row.first()) {
                None | Some(ContentValue::Null) => None,
                Some(ContentValue::String(value)) => Some(value.clone()),
                Some(_) => return Err(ContentError::Operation("Settings value cursor is not a string".to_owned())),
            },
            Ok(None) => {
                log::warn!(target: "Settings", "Can't get key {name} from content://settings/{table}");
                return Ok(None);
            }
            Err(error) if error.is_provider_remote_exception() => {
                super::logging::failed_operation(
                    format!("Can't get key {name} from content://settings/{table}"), error)?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cache_if_current(name, &value)?;
        Ok(value)
    }
}

fn select_prefix(values: &BTreeMap<String, Option<String>>, prefix: &str, names: &[String])
    -> BTreeMap<String, Option<String>> {
    values.iter().filter(|(key, _)| if names.is_empty() {
        key.starts_with(prefix) && key.as_str() != prefix
    } else { names.contains(key) }).map(|(key, value)| (key.clone(), value.clone())).collect()
}

type ReceiveEntry = unsafe extern "C" fn(*mut c_void, abi::Bytes, bool, abi::Bytes);

/// Original APP Config prefix read after the caller's Context permission check.
/// # Safety
/// All input views are borrowed for this call. Entries are borrowed during each
/// callback; false returns exactly one original error through the error callback.
#[no_mangle]
pub unsafe extern "C" fn native_settings_config_read_app(
    resolver: *const abi::Resolver, user: i32, prefix: abi::Bytes,
    names: *const abi::Bytes, names_len: usize, output: *mut c_void,
    entry: ReceiveEntry, error: abi::ErrorReceiver,
) -> bool {
    unsafe fn string(bytes: abi::Bytes) -> Result<String, ContentError> {
        let data = if bytes.len == 0 { &[] } else { std::slice::from_raw_parts(bytes.data, bytes.len) };
        std::str::from_utf8(data).map(str::to_owned)
            .map_err(|_| ContentError::Operation("invalid Config identity UTF-8".to_owned()))
    }
    let attempt = (|| {
        let resolver = resolver.as_ref().ok_or_else(|| ContentError::NullPointer("Config resolver".to_owned()))?;
        let prefix = string(prefix)?;
        let names = if names_len == 0 { &[] } else { std::slice::from_raw_parts(names, names_len) };
        let names = names.iter().map(|name| string(*name)).collect::<Result<Vec<_>, _>>()?;
        (resolver.retain)(resolver.data);
        holder(3)?.read_prefix(ContentResolverClient::from_owned(*resolver), user, &prefix, &names)
    })();
    match attempt {
        Ok(values) => {
            for (name, value) in values {
                let bytes = value.as_deref().unwrap_or("").as_bytes();
                entry(output, abi::Bytes { data: name.as_ptr(), len: name.len() }, value.is_some(),
                    abi::Bytes { data: bytes.as_ptr(), len: bytes.len() });
            }
            true
        }
        Err(cause) => { export_content_error(cause, output, error); false }
    }
}

type ReceiveValue = unsafe extern "C" fn(*mut c_void, bool, *const u8, usize);

/// Selected original Global.putStringForUser(cr,name,value,user). It uses the
/// same process-static provider holder; no APP cache or Binder identity change.
/// # Safety
/// The resolver and non-null name are owner-issued borrowed views. Nullable
/// value and output are live until the single synchronous completion returns.
// API: M:android.provider.Settings.Global#putStringForUser(android.content.ContentResolver,String,String,int)
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_put_string_for_user(
    resolver: *const abi::Resolver, resolver_user: i32, user: i32,
    name: abi::Bytes, value: abi::Bytes, value_present: bool,
    output: *mut c_void, result: unsafe extern "C" fn(*mut c_void, bool),
    error: abi::ErrorReceiver,
) {
    let attempt = (|| {
        let resolver = resolver.as_ref().ok_or_else(||
            ContentError::NullPointer("Settings resolver".to_owned()))?;
        let units = |value: abi::Bytes| if value.len == 0 { &[][..] }
            else { std::slice::from_raw_parts(value.data, value.len) };
        let name = std::str::from_utf8_unchecked(units(name));
        let value = value_present.then(|| std::str::from_utf8_unchecked(units(value)));
        (resolver.retain)(resolver.data);
        holder(0)?.put_global_string(ContentResolverClient::from_owned(*resolver),
            resolver_user, user, name, value)
    })();
    match attempt {
        Ok(value) => result(output, value),
        Err(cause) => export_content_error(cause, output, error),
    }
}

/// Original Secure.putIntForUser: Integer.toString followed by the same Secure holder's
/// NameValueCache.putStringForUser with tag null, makeDefault/overrideableByRestore false.
/// The reached original Shell names are not in Secure.MOVED_TO_GLOBAL.
/// # Safety
/// Resolver/key/output are live borrowed API values through synchronous completion.
// API: M:android.provider.Settings.Secure#putIntForUser(android.content.ContentResolver,String,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_settings_secure_put_int_for_user(resolver: *const abi::Resolver,
    name: abi::Bytes, value: i32, user: i32, output: *mut bool) -> *mut c_void {
    let attempt = (|| {
        let resolver = resolver.as_ref().ok_or_else(||
            ContentError::NullPointer("Settings resolver".to_owned()))?;
        let name = std::str::from_utf8_unchecked(if name.len == 0 { &[] }
            else { std::slice::from_raw_parts(name.data, name.len) });
        let text = value.to_string();
        (resolver.retain)(resolver.data);
        let resolver = ContentResolverClient::from_owned(*resolver);
        let resolver_user = resolver.context_user_id()?;
        holder(1)?.put_string(resolver, resolver_user, user, "secure", name, Some(&text))
    })();
    match attempt {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

/// Original Settings.System.putString(cr, name, value) through the shared System provider holder.
/// Nullable value clears the setting key (matching AOSP SettingsProvider PUT_system with null value).
/// # Safety
/// Resolver, non-null name, optional value, and writable output remain live through synchronous completion.
// API: M:android.provider.Settings.System#putString(android.content.ContentResolver,String,String)
#[no_mangle]
pub unsafe extern "C" fn native_settings_system_put_string(
    resolver: *const abi::Resolver,
    name: abi::Bytes,
    value: abi::Bytes,
    value_present: bool,
    output: *mut bool,
) -> *mut c_void {
    let attempt = (|| {
        let resolver = resolver.as_ref().ok_or_else(||
            ContentError::NullPointer("Settings resolver".to_owned()))?;
        let units = |b: abi::Bytes| if b.len == 0 { &[][..] } else { std::slice::from_raw_parts(b.data, b.len) };
        let name = std::str::from_utf8_unchecked(units(name));
        let value = value_present.then(|| std::str::from_utf8_unchecked(units(value)));
        (resolver.retain)(resolver.data);
        let resolver = ContentResolverClient::from_owned(*resolver);
        let user = resolver.context_user_id()?;
        holder(2)?.put_string(resolver, user, user, "system", name, value)
    })();
    match attempt {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

/// APP-only read; system-server uses its original identity-clearing, uncached wrapper.
/// # Safety
/// Resolver/name are borrowed for this synchronous call. Exactly one callback runs.
#[no_mangle]
pub unsafe extern "C" fn native_settings_name_value_read_app(
    resolver: *const abi::Resolver, table: u32, user: i32, process_user: i32,
    name: abi::Bytes, output: *mut c_void, result: ReceiveValue, error: abi::ErrorReceiver,
) {
    let attempt = (|| {
        let table_name = match table { 0 => "global", 1 => "secure", 2 => "system",
            _ => return Err(ContentError::Operation("unsupported Settings table".to_owned())) };
        let resolver = resolver.as_ref().ok_or_else(|| ContentError::NullPointer("Settings resolver".to_owned()))?;
        let name = if name.len == 0 { &[] } else { std::slice::from_raw_parts(name.data, name.len) };
        let name = std::str::from_utf8(name).map_err(|_| ContentError::Operation("invalid Settings key UTF-8".to_owned()))?;
        (resolver.retain)(resolver.data);
        holder(table)?.read_app(ContentResolverClient::from_owned(*resolver), table_name, user, process_user, name)
    })();
    match attempt {
        Ok(value) => { let bytes = value.as_deref().unwrap_or("").as_bytes();
            result(output, value.is_some(), bytes.as_ptr(), bytes.len()); }
        Err(cause) => export_content_error(cause, output, error),
    }
}
