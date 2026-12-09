// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl's one process-shared package/file SharedPreferences cache.
#![deny(missing_docs)]
#![deny(warnings)]
use crate::native_shared_preferences_impl::SharedPreferences;
use native_handler_runtime::CallbackFailure;
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}};

static CACHE: Mutex<Option<HashMap<(String, PathBuf), Arc<SharedPreferences>>>> = Mutex::new(None);

/// Gets the original package/file instance under the same physical ContextImpl class monitor.
pub fn get(package_name: &str, file: &Path, mode: u32) -> Result<Arc<SharedPreferences>, CallbackFailure> {
    get_with_constructor_check(package_name, file, mode, || Ok(())).map(|(preferences, _)| preferences)
}

/// Same cache/monitor and original constructor point. The caller's checkMode
/// and CE/user check run only on a real miss; true identifies a cached instance
/// so its original reload can run after this class monitor has been released.
pub fn get_with_constructor_check(package_name: &str, file: &Path, mode: u32,
    check: impl FnOnce() -> Result<(), CallbackFailure>)
    -> Result<(Arc<SharedPreferences>, bool), CallbackFailure> {
    let _monitor = crate::native_context_shared_preferences_class_monitor::enter();
    let key = (package_name.to_owned(), file.to_owned());
    let cached = CACHE.lock().unwrap_or_else(|error| error.into_inner()).as_ref()
        .and_then(|cache| cache.get(&key)).cloned();
    if let Some(preferences) = cached { return Ok((preferences, true)); }
    check()?;
    let preferences = SharedPreferences::create(file.to_owned(), mode)?;
    let previous = CACHE.lock().unwrap_or_else(|error| error.into_inner())
        .get_or_insert_with(HashMap::new).insert(key, preferences.clone());
    drop(previous);
    Ok((preferences, false))
}
