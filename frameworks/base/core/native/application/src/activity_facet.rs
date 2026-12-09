// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Application's same-object Activity/context projection, independent of
//! ContextWrapper implementation dependencies. No Application state or class slot lives here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_application_activity_facet;
#[cfg(not(native_framework_libcore))]
extern crate native_autofill_options;
#[cfg(not(native_framework_libcore))]
extern crate native_content_capture_options;

use native_application_abi::{ActivityEvent, Context, Reference};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Same-platform projection of the original derived Application. This interface belongs
/// to Application; an Activity retains and consumes it without constructing another base.
pub trait ActivityApplication: Send + Sync {
    /// The actual virtual Context.getApplicationContext result. The returned
    /// Application projection retains that object, not the caller's base by assumption.
    /// # Safety
    /// Invoke on the original APP callback owner while retaining this object and its image.
    unsafe fn application_context(&self)
        -> Result<Option<Arc<dyn ActivityApplication>>, CallbackFailure>;
    /// The actual virtual Context.getResources, including its legal null return.
    /// This resource-only virtual may run on the instantaneous Binder caller.
    /// Its implementation reads the same synchronized resource fields and keeps
    /// the actual Application/image live; other APP callbacks remain owner-local.
    fn application_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, CallbackFailure>;
    /// The inherited ContextWrapper API projection of this same attached mBase.
    fn context_reference(&self) -> Result<Context, CallbackFailure>;
    /// Retains this same Application SDK object, not its Context or a replacement instance.
    fn application_reference(&self) -> native_application_context_sdk::ApplicationReference;
    /// Reads the same attached ApplicationInfo, not ActivityInfo or a fresh PM query.
    fn application_debuggable(&self) -> Result<bool, CallbackFailure>;
    /// Reads this same Application's bind-time AutofillOptions value.
    fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, CallbackFailure>;
    /// Reads this same Application's bind-time nullable ContentCaptureOptions.
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure>;

    /// Original synchronous callback snapshot on this same Application object.
    /// # Safety
    /// Activity/Bundle references and callback code remain live throughout the call.
    unsafe fn dispatch_activity_lifecycle_callbacks(&self, event: ActivityEvent,
        activity: &Reference, state: Option<&mut Reference>) -> Result<(), CallbackFailure>;
}

// This immutable projection contains the actual Application Arc, not another
// Context or a registry. Only this trait's owner downcasts its own capture type.
struct ActivityApplicationOwner(Arc<dyn ActivityApplication>);

/// Capture the same actual Application for the existing allocator-owned reader.
/// The shared process-field owner must not interpret this owner's Rust layout.
pub fn capture_activity_application(application: Arc<dyn ActivityApplication>)
    -> Arc<dyn std::any::Any + Send + Sync> {
    Arc::new(ActivityApplicationOwner(application))
}

/// Read this owner's capture after its exact resident type has been validated.
/// The caller retains the original Application lease through this synchronous call.
pub fn activity_application_from_owner(owner: &Arc<dyn std::any::Any + Send + Sync>)
    -> Result<Arc<dyn ActivityApplication>, CallbackFailure> {
    owner.downcast_ref::<ActivityApplicationOwner>().map(|owner| owner.0.clone())
        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Application object lease is not issued by the original Application owner")))
}
