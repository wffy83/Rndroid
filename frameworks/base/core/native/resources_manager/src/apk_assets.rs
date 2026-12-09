// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesManager.mCachedApkAssets and mApplicationOwnedApks, shared by the process.
//! Mirrors loadApkAssets: inspect a weak entry, release the cache lock before file access,
//! return a current asset or load and replace the weak entry. Failed loads are not cached.
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::sync::{Arc, Mutex, Weak};
use crate::native_apk_assets::ApkAssets;

extern "C" {
    fn native_resources_manager_apk_open(path: *const c_char, shared: bool, overlay: bool,
        application_owned: bool) -> *mut c_void;
}

#[derive(Eq, PartialEq, Hash)]
struct ApkKey { path: String, shared: bool, overlay: bool }
// Same original ResourcesManager owner, not a Context-local or per-image asset cache.
static CACHE: Mutex<Option<HashMap<ApkKey, Weak<ApkAssets>>>> = Mutex::new(None);

/// Error produced by this original ApkAssets load operation, before ResourcesManager's catch.
pub struct ApkLoadFailure {
    pub(super) io_exception: bool,
    pub(super) original: native_handler_runtime::CallbackFailure,
}
fn boundary(detail: impl Into<String>) -> ApkLoadFailure {
    ApkLoadFailure { io_exception: false, original: native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, format!("NativeBoundary: {}", detail.into()))) }
}
fn io_exception(message: &str) -> ApkLoadFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let operations = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        runtime_exception: false, java_error: false, thread_death: false,
        unknown_host: false, dead_system: false,
    };
    // android_content_res_ApkAssets.cpp NativeLoad's failed native APK/idmap open throws
    // precisely IOException(message). Capture here, before the original ResourcesManager catch.
    let original = unsafe {
        let payload = leaf::native_throwable_leaf_create(
            native_throwable_text_abi::Description::utf8("java.io.IOException", Some(message)),
            native_stack_trace_capture());
        native_handler_runtime::CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload,
                destroy: Some(leaf::native_throwable_leaf_release), describe: operations.describe },
            print_stack: operations.print_stack, thread_death: false,
            readout: BorrowedException { context: payload, operations },
        })
    };
    ApkLoadFailure { io_exception: true, original }
}
struct DescriptionLease(native_thread_client::UncaughtFailure);
impl Drop for DescriptionLease {
    fn drop(&mut self) { unsafe {
        self.0.error.destroy.expect("original ApkAssets Throwable release")(self.0.error.payload);
    } }
}
impl ApkLoadFailure {
    /// Transfers the actual original load failure without a diagnostic reparse.
    pub fn into_failure(self) -> native_handler_runtime::CallbackFailure { self.original }
    pub(super) fn describe(&self) -> Result<String, native_handler_runtime::CallbackFailure> {
        let lease = self.original.uncaught().map(DescriptionLease)
            .ok_or_else(|| boundary("ApkAssets IOException readout is unavailable").original)?;
        let source = &lease.0;
        let operation = source.readout.operations.describe
            .ok_or_else(|| boundary("ApkAssets IOException toString is unavailable").original)?;
        let text = unsafe { native_throwable_text_abi::Description::described(
            "", source.readout.context, operation) };
        if text.code() != 0 {
            return Err(boundary("ApkAssets IOException toString failed").original);
        }
        text.message().map(String::from_utf16_lossy)
            .ok_or_else(|| boundary("ApkAssets IOException toString returned no text").original)
    }
}

/// Same-owner loadApkAssets operation. Its original Throwable is retained through the catch;
/// no private C wrapper, truncating diagnostic buffer, or second APK authority is involved.
pub unsafe fn load_apk(path: &str, shared: bool, overlay: bool)
    -> Result<Arc<ApkAssets>, ApkLoadFailure> {
    let key = ApkKey { path: path.to_owned(), shared, overlay };
    let cached = {
        let mut slot = CACHE.lock().map_err(|_| boundary("ResourcesManager APK cache lock poisoned"))?;
        slot.get_or_insert_with(HashMap::new).get(&key).and_then(Weak::upgrade)
    };
    if let Some(cached) = cached {
        if cached.is_up_to_date() { return Ok(cached); }
    }
    let application_owned = {
        let monitor = super::INSTANCE.lock();
        let mut slot = monitor.borrow_mut();
        slot.get_or_insert_with(super::ResourcesManager::default)
            .application_owned.contains(&key.path)
    };
    let load_path = if overlay {
        let path = key.path.strip_prefix('/')
            .ok_or_else(|| boundary("overlay APK path must be absolute"))?;
        format!("/data/resource-cache/{}@idmap", path.replace('/', "@"))
    } else { key.path.clone() };
    let load_path = CString::new(load_path).map_err(|error| boundary(error.to_string()))?;
    #[cfg(native_framework_libcore)]
    let preloaded = if !shared && !overlay && !application_owned {
        crate::native_system_assets::alias_loaded_framework_apk(&load_path)
    } else { None };
    #[cfg(not(native_framework_libcore))]
    let preloaded = None;
    let asset = if let Some(asset) = preloaded {
        asset
    } else {
        let strong = native_resources_manager_apk_open(load_path.as_ptr(), shared, overlay,
            application_owned);
        if strong.is_null() {
            return Err(io_exception(&format!("Failed to load asset path {}", load_path.to_string_lossy())));
        }
        ApkAssets::from_loaded(strong)
    };
    let weak = Arc::downgrade(&asset);
    match CACHE.lock() {
        Ok(mut slot) => { slot.get_or_insert_with(HashMap::new).insert(key, weak); }
        Err(_) => {
            return Err(boundary("ResourcesManager APK cache lock poisoned after load"));
        }
    }
    Ok(asset)
}

/// The original application-owned path set is seeded once.
pub(crate) fn initialize_application_paths(base: &str, splits: &[String]) -> Result<(), String> {
    // Preserve validation at the old Rust caller before taking mLock.
    for path in std::iter::once(base).chain(splits.iter().map(String::as_str)) {
        CString::new(path).map_err(|cause| cause.to_string())?;
    }
    let monitor = super::INSTANCE.lock();
    let mut slot = monitor.borrow_mut();
    let cache = slot.get_or_insert_with(super::ResourcesManager::default);
    if cache.application_owned.is_empty() {
        cache.application_owned.insert(base.to_owned());
        cache.application_owned.extend(splits.iter().cloned());
    }
    Ok(())
}
