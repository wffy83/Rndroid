// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/AppSearch/framework/java/android/app/appsearch/AppSearchManager.java
// Copyright (C) 2020 The Android Open Source Project

//! Original AppSearchManager construction reached by ShortcutUser.
//! ContextImpl owns the cache; the original module also owns the actual Session.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_context_impl::{ManagerContext, NativeApplicationContext};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
pub mod exception;
pub mod model;
/// Original Module-owned model builders supplied to Frame's Shortcut converter.
pub mod model_factory;
pub mod service;
pub mod session;
pub mod visibility;
pub use session::{AppSearchSession, BatchCallback, Executor, ResultCallback};

/// Original immutable SearchContext built before ShortcutPackage's try.
/// Native representation removes only Builder/VM shape; validation stays at
/// the original constructor, not deferred into createSearchSession.
pub struct SearchContext {
    database: Arc<[u16]>,
}
impl SearchContext {
    /// Original SearchContext.Builder database requireNonNull then '/' check.
    pub fn new(database: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let database = database.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if database.contains(&47) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Database name cannot contain '/'"
                    .to_utf16_vec(),
            )));
        }
        Ok(Self {
            database: Arc::from(database),
        })
    }
    /// Original getDatabaseName, retaining exact immutable UTF-16 value.
    pub fn database(&self) -> &[u16] {
        &self.database
    }
}

struct Fields {
    // Same original inward outer Context fields. Only the Context-local cache
    // backedge is weak; outward API views below retain the real Context root.
    context: ManagerContext,
    service: binder::Strong<dyn service::SearchService>,
}

/// One original AppSearchManager allocation, shared by its Context-local cache.
#[derive(Clone)]
pub struct AppSearchManager {
    fields: Arc<Fields>,
    // Last: keep the escaping original Context/code source through Fields drop.
    _outward_root: Option<NativeApplicationContext>,
}
impl AppSearchManager {
    // The registry has resolved the original non-null Context and Binder.
    // Selecting the interface performs no transaction or session initialization.
    pub(crate) fn new(
        context: ManagerContext,
        service: binder::SpIBinder,
    ) -> Result<Self, CallbackFailure> {
        let service = service::from_binder(service)?;
        Ok(Self {
            fields: Arc::new(Fields { context, service }),
            _outward_root: None,
        })
    }
    pub(crate) fn with_context_root(mut self, context: &NativeApplicationContext) -> Self {
        self._outward_root = Some(context.clone());
        self
    }
    /// Identity of the same cached original instance, not its Binder service.
    pub fn same_object(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fields, &other.fields)
    }
    /// Original createSearchSession delegates after its requireNonNull inputs.
    /// The original module reads this same retained Context only after all three
    /// requireNonNull checks, in getUser then getAttributionSource order.
    pub fn create_search_session(
        &self,
        search_context: Option<&SearchContext>,
        executor: Option<Arc<dyn Executor>>,
        callback: Option<Arc<dyn ResultCallback<AppSearchSession>>>,
    ) -> Result<(), CallbackFailure> {
        let nn = native_throwable_sdk::null_pointer_failure;
        let search_context = search_context.ok_or_else(nn)?;
        let executor = executor.ok_or_else(nn)?;
        let callback = callback.ok_or_else(nn)?;
        let context = &self.fields.context;
        let user = context.user_id();
        let attribution = context.attribution_source()?;
        let database = search_context.database();
        AppSearchSession::create(
            self.fields.service.clone(),
            user,
            attribution,
            database.to_vec(),
            executor,
            callback,
        )
    }
}
