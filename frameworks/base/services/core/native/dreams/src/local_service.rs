// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocalService retains the same DreamManagerService instance as its Binder.
use super::{DreamManagerService, Result, internal::DreamListener};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::{add_typed_service, get_typed_service};
use native_framework::native_local_services::DuplicateService;
use std::sync::Arc;

const NAME: &str = "android.service.dreams.DreamManagerInternal";

pub(super) fn publish(owner: Arc<DreamManagerService>) -> Result<()> {
    if add_typed_service(NAME, owner) != 0 {
        return Err(Box::new(DuplicateService));
    }
    Ok(())
}

pub(crate) struct DreamManagerInternal(Arc<DreamManagerService>);

impl DreamManagerInternal {
    pub(crate) fn get() -> Option<Self> {
        get_typed_service(NAME).map(|owner| {
            Self(owner.downcast().expect("DreamManagerInternal provider type"))
        })
    }

    pub(crate) fn register(&self, listener: &DreamListener) -> std::result::Result<(), CallbackFailure> {
        self.0.register_listener(listener.clone()).map_err(callback_failure)
    }

    pub(crate) fn unregister(&self, listener: &DreamListener) {
        self.0.unregister_listener(listener);
    }

    pub(crate) fn is_dreaming(&self) -> bool {
        self.0.is_dreaming(false)
    }

    pub(crate) fn start_dream(&self, doze: bool, reason: &str) -> std::result::Result<(), CallbackFailure> {
        self.0.start_dream(doze, reason).map_err(callback_failure)
    }

    pub(crate) fn stop_dream(&self, immediate: bool, reason: &str) -> std::result::Result<(), CallbackFailure> {
        self.0.stop_dream(immediate, reason).map_err(callback_failure)
    }
}

fn callback_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    match error.downcast::<CallbackFailure>() {
        Ok(failure) => *failure,
        Err(error) => CallbackFailure::from_boxed(error),
    }
}
