// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Strong reference to the original cached IMM instance, without a View dependency.
//! The full IMM class retains all state, Binder members and instance-map authority.
#![deny(missing_docs)]
use std::{any::Any, sync::Arc};
/// One actual cached instance lease. The erased value is only dereferenced by the
/// allocating IMM class; View/Context may clone this strongly typed reference.
#[derive(Clone)]
pub struct InputMethodManagerReference {
    instance: Arc<dyn Any + Send + Sync>,
}
impl InputMethodManagerReference {
    /// Adopts this same cached Instance allocation, including its original IMM and
    /// client/connection Binder roots. This is not a second instance or a copied state.
    /// # Safety
    /// instance is the original InputMethodManager class's cached Instance, created
    /// by its real constructor/registration, with its code resident in Framework.
    pub unsafe fn from_original_instance(instance: Arc<dyn Any + Send + Sync>) -> Self {
        Self { instance }
    }
    /// Borrow for the same allocating IMM class's statically known downcast.
    /// No consumer may substitute another owner or use this as a service registry.
    pub fn original_instance(&self) -> &(dyn Any + Send + Sync) { self.instance.as_ref() }
}

