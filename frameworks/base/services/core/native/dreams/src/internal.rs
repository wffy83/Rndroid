// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local DreamManager state listener and published service lookup.
use native_framework::native_handler_runtime::CallbackFailure;
use std::{any::Any, sync::Arc};

pub(crate) use super::local_service::DreamManagerInternal;

pub(crate) trait DreamManagerStateListener: Send + Sync + 'static {
    fn on_keep_dreaming_when_unplugging_changed(&self, _value: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_dreaming_started(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_dreaming_stopped(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
#[derive(Clone)]
pub(crate) struct DreamListener {
    callback: Arc<dyn DreamManagerStateListener>,
    _registration_source: Option<Arc<dyn Any + Send + Sync>>,
}

impl DreamListener {
    pub(crate) fn new(callback: Arc<dyn DreamManagerStateListener>) -> Self {
        Self { callback, _registration_source: None }
    }

    /// Retains the enclosing owner for an outward registration of the same callback.
    pub(crate) fn with_registration_source(&self, source: Arc<dyn Any + Send + Sync>) -> Self {
        Self { callback: self.callback.clone(), _registration_source: Some(source) }
    }

    pub(crate) fn same_listener(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.callback, &other.callback)
    }

    pub(crate) fn keep_changed(&self, value: bool) -> Result<(), CallbackFailure> {
        self.callback.on_keep_dreaming_when_unplugging_changed(value)
    }

    pub(crate) fn dreaming_started(&self) -> Result<(), CallbackFailure> {
        self.callback.on_dreaming_started()
    }

    pub(crate) fn dreaming_stopped(&self) -> Result<(), CallbackFailure> {
        self.callback.on_dreaming_stopped()
    }
}
