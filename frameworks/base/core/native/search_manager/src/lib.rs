// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/SearchManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Original SearchManager's Context-cached constructor and reached search read.
//! Searchables and its user/visibility authority remain in SearchManagerService.

#[cfg(not(native_framework_libcore))]
extern crate self as native_search_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_component_name_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_intent::component_reference::ComponentReference;
use std::sync::Arc;

pub mod binder;
pub mod sdk;

/// Same manager allocation, with inward Context cache backedge. Its outward API
/// lease below retains the selecting Context; no second service lookup occurs.
pub struct SearchManager {
    _context: SharedReference,
    _handler: Handler,
    service: ::binder::Strong<dyn binder::ISearchManager>,
}
impl SearchManager {
    /// Original fetcher evaluates outer Context then main Handler; the constructor
    /// stores both before getServiceOrThrow and Stub.asInterface.
    pub fn new(context: Reference, handler: Handler, service: ::binder::SpIBinder)
        -> Result<Self, CallbackFailure> {
        Ok(Self {
            _context: unsafe { SharedReference::from_owned(context) },
            _handler: handler,
            service: binder::from_binder(service)?,
        })
    }
    /// Original RemoteException-only catch and rethrowFromSystemServer. Runtime
    /// errors, true null and same local ComponentName allocation remain distinct.
    pub fn global_search_activity(&self) -> Result<Option<ComponentReference>, CallbackFailure> {
        self.service.global_search_activity().map_err(|original| {
            if native_binder_death::is_remote_callback_failure(&original) {
                native_binder_failure_sdk::rethrow_callback_failure_from_system_server(original)
            } else { original }
        })
    }
}

/// Original returned manager plus its complete outward Context root. The
/// manager is dropped before the selecting Context's independent code lease.
pub struct ManagerLease {
    /// Same original Context-cached manager, not a reconstructed facade cache.
    pub manager: Arc<SearchManager>,
    /// Same selecting Context, held through invocation and final release return.
    pub context: Reference,
}
