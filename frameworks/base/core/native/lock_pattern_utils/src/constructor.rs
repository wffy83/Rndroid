// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/widget/LockPatternUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! Original LockPatternUtils instance, per-user manager cache and lazy LockSettings reference.
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
#[cfg(native_framework_libcore)]
use crate::native_locksettings_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::{Handler, Looper};
use property_cache::PropertyInvalidatedCache;
use std::{ffi::c_void, sync::{Arc, Mutex}};

#[cfg(target_os = "android")]
#[path = "credential_check.rs"]
mod credential_check;

struct LockPatternUtils {
    // The allocating ContextImpl interprets its reference, not this manager. Cached manager
    // arguments keep the original inward cache edge; outward arguments retain the Context.
    #[cfg(target_os = "android")]
    context: crate::native_context_impl::ManagerContext,
    #[cfg(not(target_os = "android"))]
    _context: Reference,
    // Original final mContentResolver snapshot, before the Handler constructor.
    #[cfg(target_os = "android")]
    content_resolver: crate::native_content_runtime::NativeContentResolver,
    _credential_type: PropertyInvalidatedCache,
    _handler: Option<Handler>,
    lock_settings: Mutex<Option<Arc<native_locksettings_client::LockSettingsClient>>>,
    #[cfg(target_os = "android")]
    lockout_deadlines: Mutex<std::collections::BTreeMap<i32, i64>>,
    #[cfg(target_os = "android")]
    user_manager: Mutex<Option<Arc<crate::native_context_impl::NativeContextUserManager>>>,
    #[cfg(target_os = "android")]
    user_managers: Mutex<std::collections::BTreeMap<i32,
        Option<Arc<crate::native_context_impl::NativeContextUserManager>>>>,
}
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LockPatternUtils>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LockPatternUtils>()));
}
/// # Safety
/// Live original ContextImpl owner reference and writable uninitialized output. Only success
/// transfers the new owner; failure transfers one original CallbackFailure, without output.
// API: C:com.android.internal.widget.LockPatternUtils#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_new(context: *const Reference,
    output: *mut Reference) -> *mut c_void {
    match construct(&*context) {
        Ok(owner) => {
            output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(owner)).cast(), retain, release) });
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

unsafe fn construct(context: &Reference) -> Result<LockPatternUtils, native_handler_runtime::CallbackFailure> {
    // Original instance initializer, before constructor assignments. The query handler is
    // invoked only by a later query, never by registration with PropertyInvalidatedCache.
    let cache = PropertyInvalidatedCache::new("cache_key.system_server.get_credential_type",
        "getCredentialType", 4).expect("constant LockPatternUtils cache identifiers");
    #[cfg(target_os = "android")]
    let context = crate::native_context_impl::ManagerContext::from_reference(context)?;
    #[cfg(target_os = "android")]
    let content_resolver = context.content_resolver()?;
    #[cfg(not(target_os = "android"))]
    let context = context.clone();
    let handler = Looper::current_queue().map(|queue| queue.create_handler(false, false));
    Ok(LockPatternUtils {
        #[cfg(target_os = "android")]
        context,
        #[cfg(target_os = "android")]
        content_resolver,
        #[cfg(not(target_os = "android"))]
        _context: context,
        _credential_type: cache, _handler: handler,
        lock_settings: Mutex::new(None),
        #[cfg(target_os = "android")]
        lockout_deadlines: Mutex::new(std::collections::BTreeMap::new()),
        #[cfg(target_os = "android")]
        user_manager: Mutex::new(None),
        #[cfg(target_os = "android")]
        user_managers: Mutex::new(std::collections::BTreeMap::new()),
    })
}

// Capture only where the original LPU itself throws. The original RemoteException catch
// intentionally creates a RuntimeException without chaining the remote cause.
fn thrown(class: &'static str, message: &str) -> native_handler_runtime::CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    use native_throwable_text_abi::Description;
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    static RUNTIME: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false,
        thread_death: false, runtime_exception: true, root_view: None, get_cause: None,
        unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..RUNTIME };
    let description = Description::utf8(class, Some(message));
    let readout = if description.code() == 0 { &RUNTIME } else { &INCOMPLETE };
    let exception = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, native_stack_trace_capture()),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_binder_death::failure::status_to_callback_failure(
        binder::Status::from(binder::StatusCode::UNKNOWN_TRANSACTION).with_local_exception(exception))
}

impl LockPatternUtils {
    #[cfg(target_os = "android")]
    fn boolean(&self, key: &str, default: bool, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let key: Vec<u16> = key.to_utf16_vec();
        let service = self.lock_settings()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match service.get_boolean(Some(&key), default, user) {
            Ok(value) => Ok(value),
            Err(error) => {
                let original = error.into_callback_failure();
                // Only the original RemoteException catch chooses the supplied default.
                if native_binder_death::is_remote_callback_failure(&original) { Ok(default) }
                else { Err(original) }
            }
        }
    }
    #[cfg(target_os = "android")]
    fn lock_screen_disabled(&self, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        use native_binder_death::failure::status_to_callback_failure;
        if self.credential_type(user)? != -1 { return Ok(false); }
        let disabled_by_default = self.context.boolean_resource(
            crate::native_lock_pattern_utils::resources::CONFIG_DISABLELOCKSCREENBYDEFAULT)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let cached = self.user_manager.lock().unwrap_or_else(|error| error.into_inner()).clone();
        let manager = if let Some(manager) = cached { Some(manager) } else {
            let manager = self.context.user_manager()?.map(Arc::new);
            let previous = {
                let mut field = self.user_manager.lock().unwrap_or_else(|error| error.into_inner());
                std::mem::replace(&mut *field, manager.clone())
            };
            drop(previous);
            manager
        }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // getUserInfo is evaluated before the demo setting, even when defaults disable it.
        let user_info = manager.get_user_info(user).map_err(status_to_callback_failure)?;
        let settings = crate::native_content_settings_client::NativeAppContextSettingsClient::new(
            self.content_resolver.clone(), self.context.user_id())
            .map_err(crate::native_content_runtime::ContentError::into_callback_failure)?;
        let is_demo_user = settings.global_int("device_demo_mode", 0)
            .map_err(crate::native_content_runtime::ContentError::into_callback_failure)? > 0
            && user_info.map_or(false, |info|
                info.userType == "android.os.usertype.full.DEMO" || info.flags & 0x0200 != 0);
        Ok(self.boolean("lockscreen.disabled", false, user)?
            || disabled_by_default || is_demo_user)
    }
    #[cfg(target_os = "android")]
    fn credential_type(&self, user: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        let result = self._credential_type.query(&user.to_le_bytes(), user == -9999, || {
            let service = self.lock_settings()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let credential = match service.get_credential_type(user) {
                Ok(value) => value,
                Err(error) => {
                    let failure = error.into_callback_failure();
                    if !native_binder_death::is_remote_callback_failure(&failure) {
                        return Err(failure);
                    }
                    let original = native_throwable_sdk::borrowed_readout(&failure)
                        .ok_or_else(|| failure.clone())?;
                    unsafe { crate::native_log_output::write_exception_utf16(0, 6,
                        &"LockPatternUtils".to_utf16_vec(),
                        &"failed to get credential type".to_utf16_vec(), original) }
                        .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                    -1
                },
            };
            Ok(Some(credential.to_le_bytes().to_vec()))
        });
        let value = match result {
            Ok(value) => value,
            Err(property_cache::QueryError::Recompute(error)) => return Err(error),
            Err(property_cache::QueryError::Protocol(code)) => {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    format!("LockPatternUtils credential cache protocol {code}"))));
            },
        };
        let bytes: [u8; 4] = value.as_deref().and_then(|value| value.try_into().ok())
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "LockPatternUtils credential cache returned a malformed Native value")))?;
        Ok(i32::from_le_bytes(bytes))
    }
    fn lock_settings(&self)
        -> Result<Option<Arc<native_locksettings_client::LockSettingsClient>>,
            native_handler_runtime::CallbackFailure> {
        let cached = self.lock_settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if cached.is_some() { return Ok(cached); }
        let service = native_locksettings_client::LockSettingsClient::get_service()
            .map_err(native_locksettings_client::LookupError::into_callback_failure)?.map(Arc::new);
        let previous = {
            let mut cached = self.lock_settings.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *cached, service.clone())
        };
        drop(previous);
        Ok(service)
    }
    fn register_tracker(&self, tracker: binder::SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let service = self.lock_settings()?.ok_or_else(|| thrown("java.lang.NullPointerException",
            "LockPatternUtils.getLockSettings() returned null"))?;
        match service.register_strong_auth_tracker(tracker) {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) =>
                Err(thrown("java.lang.RuntimeException", "Could not register StrongAuthTracker")),
            Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
        }
    }
}
/// Original isSecure, preserving this constructor allocation's live cache and service.
/// # Safety
/// reference is the live, constructor-issued LockPatternUtils reference, retained by caller.
#[cfg(target_os = "android")]
pub unsafe fn is_secure(reference: &Reference, user: i32)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    Ok((*reference.as_ptr().cast::<LockPatternUtils>()).credential_type(user)? != -1)
}

/// Original query on the same constructor-owned object, never a Context-local policy.
/// # Safety
/// `reference` is the live constructor-issued LockPatternUtils object.
#[cfg(target_os = "android")]
pub unsafe fn is_lock_screen_disabled(reference: &Reference, user: i32)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    (*reference.as_ptr().cast::<LockPatternUtils>()).lock_screen_disabled(user)
}

/// Original isSecure result; failure transfers the producer's same owned callback failure.
/// # Safety
/// Owner is constructor-issued and stays live; output is writable and used only on success.
// API: M:com.android.internal.widget.LockPatternUtils#isSecure(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_is_secure(owner: *const c_void,
    user: i32, output: *mut bool) -> *mut c_void {
    match (*owner.cast::<LockPatternUtils>()).credential_type(user) {
        Ok(value) => { output.write(value != -1); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

#[cfg(target_os = "android")]
fn password_quality(credential_type: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
    match credential_type {
        -1 => Ok(0),
        1 => Ok(0x10000),
        3 => Ok(0x20000),
        4 => Ok(0x40000),
        _ => Err(native_throwable_sdk::illegal_state_message(
            Some(&format!("Unknown type: {credential_type}").to_utf16_vec()))),
    }
}

/// Original credential quality from the same cached type and credential authority.
/// # Safety
/// Owner is constructor-issued and stays live. Output is read only on success.
// API: M:com.android.internal.widget.LockPatternUtils#getActivePasswordQuality(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_get_active_password_quality(
    owner: *const c_void, user: i32, output: *mut i32,
) -> *mut c_void {
    let owner = &*owner.cast::<LockPatternUtils>();
    match owner.credential_type(user).and_then(password_quality) {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// Original isLockScreenDisabled on the same Context/Resources/UserManager and LSS cache.
/// # Safety
/// Owner is constructor-issued and stays live; output is writable and used only on success.
// API: M:com.android.internal.widget.LockPatternUtils#isLockScreenDisabled(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_is_lock_screen_disabled(owner: *const c_void,
    user: i32, output: *mut bool) -> *mut c_void {
    match (*owner.cast::<LockPatternUtils>()).lock_screen_disabled(user) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

/// Read the user's original LSS setting, with the original true default.
/// # Safety
/// Owner and result slot obey the same constructor API contract as isSecure.
// API: M:com.android.internal.widget.LockPatternUtils#getPowerButtonInstantlyLocks(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_get_power_button_instantly_locks(
    owner: *const c_void, user: i32, output: *mut bool) -> *mut c_void {
    match (*owner.cast::<LockPatternUtils>()).boolean("lockscreen.power_button_instantly_locks", true, user) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

/// Original separate-profile credential domain on the same LockPatternUtils.
/// # Safety
/// Owner is a live constructor-issued object, and output is writable.
// API: M:com.android.internal.widget.LockPatternUtils#isSeparateProfileChallengeEnabled(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_lock_pattern_utils_is_separate_profile_challenge_enabled(
    owner: *const c_void, user: i32, output: *mut bool) -> *mut c_void {
    match separate_profile_challenge_enabled(&*owner.cast::<LockPatternUtils>(), user) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

/// Same-platform projection of the constructor-created LPU instance; no new C API.
///
/// # Safety
/// The borrowed Reference was produced by native_lock_pattern_utils_new and stays owned by
/// its constructor client throughout this call. Its retained Context is the original owner.
#[cfg(target_os = "android")]
pub unsafe fn is_separate_profile_challenge_enabled(reference: &Reference, user: i32)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    separate_profile_challenge_enabled(&*reference.as_ptr().cast::<LockPatternUtils>(), user)
}

#[cfg(target_os = "android")]
fn separate_profile_challenge_enabled(owner: &LockPatternUtils, user: i32)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    use native_binder_death::failure::status_to_callback_failure;
    use native_locksettings_client::LockSettingsQueryError;
    let cached = owner.user_managers.lock().unwrap_or_else(|e| e.into_inner())
        .get(&user).cloned();
    let manager = if let Some(manager) = cached { manager } else {
        // Original getUserManager(user): distinct system-package Context and its service cache,
        // not the parent's UserManager or an internal User snapshot.
        let user_context = owner.context.create_system_package_context_as_user(user)?;
        let manager = user_context.user_manager()
            .map_err(status_to_callback_failure)?.map(Arc::new);
        let previous = owner.user_managers.lock().unwrap_or_else(|e| e.into_inner())
            .insert(user, manager.clone());
        drop(previous);
        manager
    }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !manager.is_credential_sharable_with_parent().map_err(status_to_callback_failure)? {
        return Ok(false);
    }
    let service = owner.lock_settings()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match service.get_separate_profile_challenge_enabled(user) {
        Ok(value) => Ok(value),
        Err(LockSettingsQueryError::Framework(status))
            if native_binder_death::is_remote_aidl_exception_status(&status) => {
            let tag: Vec<u16> = "LockPatternUtils".to_utf16_vec();
            let message: Vec<u16> = "Couldn't get separate profile challenge enabled"
                .to_utf16_vec();
            native_log_sdk::error_nullable(Some(&tag), Some(&message))?;
            Ok(false)
        }
        Err(error) => Err(error.into_callback_failure()),
    }
}

/// # Safety
/// `owner` belongs to this DSO's live constructor Reference; `tracker` borrows a non-null
/// StrongAuthTracker Binder for this synchronous call. An error transfers one Runtime lease.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_lock_pattern_utils_register_tracker(owner: *const c_void,
    tracker: *mut binder::unstable_api::AIBinder) -> *mut c_void {
    extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
    AIBinder_incStrong(tracker);
    let tracker = binder::unstable_api::new_spibinder(tracker).expect("non-null typed tracker");
    (*owner.cast::<LockPatternUtils>()).register_tracker(tracker).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
