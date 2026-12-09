// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/UriGrantsManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Framework `android.app.UriGrantsManager` static service reference.
//!
//! The grant authority remains UriGrantsManagerService. This class retains only the original
//! process-local `Singleton<IUriGrantsManager>` reference; null and failed lookups are retried.

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{FromIBinder, Strong};
use native_handler_runtime::CallbackFailure;
use native_uri_grants_aidl::aidl::android::app::nativeurigrants::INativeUriGrantsManager::
    INativeUriGrantsManager;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;

type Service = Strong<dyn INativeUriGrantsManager>;

// Singleton.get synchronizes through create(), including the ServiceManager query. Its Java
// monitor is reentrant; do not replace it with a field mutex held across a Binder operation.
static SERVICE: Lazy<ReentrantMutex<RefCell<Option<Service>>>> =
    Lazy::new(|| ReentrantMutex::new(RefCell::new(None)));

/// Original `UriGrantsManager.getService`, using the shared Framework ServiceManager.
///
/// A missing service remains null, rather than becoming a failure or a cached absence. A
/// successful reference is retained across calls, including Binder death, as in Singleton.get.
pub fn get_service() -> Result<Option<Service>, CallbackFailure> {
    let singleton = SERVICE.lock();
    let cached = singleton.borrow().clone();
    if cached.is_some() {
        return Ok(cached);
    }
    let service = native_framework_service_manager::get_service("uri_grants")
        .map_err(CallbackFailure::new)?
        .map(<dyn INativeUriGrantsManager as FromIBinder>::try_from)
        .transpose()
        .map_err(CallbackFailure::new)?;
    // End the field borrow before releasing a replaced reference. Reentrant create() may
    // have assigned it; the outer assignment still follows the original Singleton order.
    let previous = singleton.replace(service.clone());
    drop(previous);
    Ok(service)
}
