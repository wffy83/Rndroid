// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/display/DisplayManager.java
// Copyright (C) 2012 The Android Open Source Project

//! Original per-Context DisplayManager and its weak Display cache.
use super::{instance, query_error, DisplayManagerGlobal, DisplayQueryError, GlobalReference, ResourceDisplay, RetainedGlobal};
use crate::native_display_manager_client::{prepare_display_listener, CreationError, DisplayListener, GetDisplayError, GetDisplaysError};
use native_display_client::Display;
use super::DisplayResources as Resources;
use native_handler_runtime::Handler;
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

struct Fields {
    global: Option<Arc<DisplayManagerGlobal>>,
    lock: Monitor,
    cache: Mutex<BTreeMap<i32, Weak<ResourceDisplay>>>,
}

/// Same original Context-owned DisplayManager and its retained Global.
#[derive(Clone)]
pub struct DisplayManager(Arc<Fields>);

impl DisplayManager {
    /// Original DisplayManager constructor, including its nullable Global.
    pub fn new() -> Result<Self, CreationError> {
        let lock = Monitor::new();
        let cache = Mutex::new(BTreeMap::new());
        let global = instance()?;
        Ok(Self(Arc::new(Fields { global, lock, cache })))
    }

    pub(super) fn retained_global(&self) -> Option<GlobalReference> {
        self.0.global.clone().map(GlobalReference)
    }

    fn global(&self) -> Result<&Arc<DisplayManagerGlobal>, DisplayQueryError> {
        self.0.global.as_ref().ok_or_else(|| DisplayQueryError::Framework(binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("DisplayManager.mGlobal is null"),
        )))
    }

    /// The default listener mask and its original Handler overload.
    pub fn register_display_listener(&self, listener: Arc<dyn DisplayListener>, handler: &Handler)
        -> Result<(), DisplayQueryError> {
        self.register_display_listener_with_optional_handler(listener, Some(handler))
    }

    /// Constructs the original Handler springboard before looking up the Global.
    pub fn register_display_listener_with_optional_handler(&self,
        listener: Arc<dyn DisplayListener>, handler: Option<&Handler>,
    ) -> Result<(), DisplayQueryError> {
        let delegate = prepare_display_listener(listener, handler, 7).map_err(|failure|
            DisplayQueryError::Framework(native_binder_failure_sdk::callback_failure_to_status(failure)))?;
        self.global()?.register_listener(delegate, 7)
    }

    /// Removes the same listener from the original Global.
    pub fn unregister_display_listener(&self, listener: &Arc<dyn DisplayListener>) -> Result<(), DisplayQueryError> {
        self.unregister_display_listener_identity(listener.identity())
    }

    /// Removes the original listener allocation supplied by an SDK projection.
    pub fn unregister_display_listener_identity(&self, identity: usize) -> Result<(), DisplayQueryError> {
        self.global()?.unregister_listener(identity)
    }

    /// Original Global ID query in its original Binder order.
    pub fn get_display_ids(&self, include_disabled: bool) -> Result<Vec<i32>, DisplayQueryError> {
        self.global()?.display_ids(include_disabled).map_err(query_error)
    }

    /// Original getDisplays(null) with Context resource selection per cache miss.
    pub fn get_displays<E>(&self, select: impl FnMut(i32) -> Result<Option<Resources>, E>)
        -> Result<Vec<Display>, GetDisplaysError<E>> {
        self.displays_for_category(false, select)
    }

    /// Original DISPLAY_CATEGORY_ALL_INCLUDING_DISABLED.
    pub fn get_displays_including_disabled<E>(&self, select: impl FnMut(i32) -> Result<Option<Resources>, E>)
        -> Result<Vec<Display>, GetDisplaysError<E>> {
        self.displays_for_category(true, select)
    }

    fn displays_for_category<E>(&self, include_disabled: bool,
        mut select: impl FnMut(i32) -> Result<Option<Resources>, E>,
    ) -> Result<Vec<Display>, GetDisplaysError<E>> {
        let ids = self.get_display_ids(include_disabled).map_err(GetDisplaysError::Query)?;
        let mut displays = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(display) = self.get_display_with_validity(id, true, || select(id))
                .map_err(GetDisplaysError::Display)? {
                displays.push(display);
            }
        }
        Ok(displays)
    }

    /// Original getDisplay and conditional Resources lookup within the same monitor.
    pub fn get_display<E>(&self, id: i32, select: impl FnOnce() -> Result<Option<Resources>, E>)
        -> Result<Option<Display>, GetDisplayError<E>> {
        self.get_display_with_validity(id, false, select)
    }

    fn get_display_with_validity<E>(&self, id: i32, assume_valid: bool,
        select: impl FnOnce() -> Result<Option<Resources>, E>,
    ) -> Result<Option<Display>, GetDisplayError<E>> {
        let _lock = self.0.lock.enter();
        let cached = self.0.cache.lock().unwrap().get(&id).and_then(Weak::upgrade);
        if let Some(display) = cached {
            let valid = assume_valid || display.is_valid(|global, id| global.display_info(id))
                .map_err(|error| GetDisplayError::Query(query_error(error)))?;
            return Ok(valid.then(|| super::into_display_reference(display)));
        }
        let resources = select().map_err(GetDisplayError::Context)?;
        let global = self.global().map_err(GetDisplayError::Query)?;
        let info = global.display_info(id).map_err(|error| GetDisplayError::Query(query_error(error)))?;
        let Some(info) = info else { return Ok(None) };
        let display = ResourceDisplay::new(RetainedGlobal(global.clone()), id, info, resources)
            .map_err(GetDisplayError::Resources)?;
        let display = Arc::new(display);
        let mut cache = self.0.cache.lock().unwrap();
        // Only a successful put removes stale weak entries.
        cache.retain(|_, value| value.strong_count() != 0);
        cache.insert(id, Arc::downgrade(&display));
        Ok(Some(super::into_display_reference(display)))
    }
}
