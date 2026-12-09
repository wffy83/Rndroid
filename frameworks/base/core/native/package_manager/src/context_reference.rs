// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same cached ApplicationPackageManager fields, without a View dependency.
#![deny(missing_docs)]
use std::{any::Any, sync::Arc};

/// Strong lease of this Context's original ApplicationPackageManager allocation.
/// It carries no second service cache, package property state or user authority.
#[derive(Clone)]
pub struct PackageManagerReference {
    fields: Arc<dyn Any + Send + Sync>,
}
impl PackageManagerReference {
    /// Retains the original ContextImpl mPackageManager field allocation.
    /// # Safety
    /// The value is the real PackageFields allocated and cached by ContextImpl,
    /// and its allocating Framework code remains resident for this lease.
    pub unsafe fn from_original_fields(fields: Arc<dyn Any + Send + Sync>) -> Self {
        Self { fields }
    }
    /// Borrow only for the allocating ApplicationPackageManager's known downcast.
    /// No other owner may substitute an instance or use this as a service registry.
    pub fn original_fields(&self) -> &(dyn Any + Send + Sync) { self.fields.as_ref() }
}

/// One returned original application-Property query result. The platform-only
/// PMS/Framework callers share its exact Rust result type and the allocating
/// Framework image; this leaf has no Property, Runtime or service authority.
pub struct ApplicationPropertyQueryReference {
    result: Box<dyn Any + Send + Sync>,
}
impl ApplicationPropertyQueryReference {
    /// Moves the original query Result<Vec<Arc<Property>>, CallbackFailure> or
    /// getter Result<Option<Arc<Property>>, CallbackFailure> without
    /// copying its objects, formatting its failure or creating a second cache.
    /// # Safety
    /// This is that exact original typed result, with its Framework code resident.
    pub unsafe fn from_original_result(result: Box<dyn Any + Send + Sync>) -> Self {
        Self { result }
    }
    /// Consumes the carrier only for the original allocating owner's downcast.
    pub fn into_original_result(self) -> Box<dyn Any + Send + Sync> { self.result }
}
