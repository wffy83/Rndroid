// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::SavedStateRegistry;
use native_androidx_lifecycle_engine::LifecycleOwner;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

/// The same original ViewLifecycleOwner implements both owner interfaces.
pub trait SavedStateRegistryOwner: LifecycleOwner {
    fn saved_state_registry(&self) -> Result<Arc<SavedStateRegistry>, CallbackFailure>;
}

/// Original owner relation is inward Weak to avoid the owner/controller cycle.
/// Every synchronous use explicitly owns the same actual allocation.
pub(crate) fn acquire(owner:&Weak<dyn SavedStateRegistryOwner>)
    ->Result<Arc<dyn SavedStateRegistryOwner>,CallbackFailure>{
    owner.upgrade().ok_or_else(||crate::unpaired("expired inward SavedStateRegistryOwner"))
}
