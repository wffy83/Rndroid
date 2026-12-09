// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Service.java
// Copyright (C) 2006 The Android Open Source Project

//! Internal Service lifecycle contract used by ActivityThread and actual service implementations.
//! APP SDK capabilities stay in context.rs; these Rust callbacks do not become an APP ABI.

#[cfg(not(native_framework_libcore))]
extern crate self as native_service_lifecycle;

use native_service_context_client::{Configuration, ServiceClassIdentity};

/// Complete Service start delivery owned by the original Service lifecycle.
/// - intent / owned nullable delivery representation / actual start argument / args drop.
/// - owner_payload / owned action bytes / actual action-owner input / args drop.
#[derive(Clone, Debug)]
pub struct ServiceStartArgs<I> {
    /// Original task-removal delivery bit.
    pub task_removed: bool,
    /// ActiveServices start identifier.
    pub start_id: i32,
    /// Original start flags.
    pub flags: u32,
    /// Nullable delivered Intent value.
    pub intent: Option<I>,
    /// Action-owner payload accompanying this delivery.
    pub owner_payload: Vec<u8>,
}


/// One app-owned Service instance. The runtime calls every method on the application main Looper.
/// `I` is the caller's actual delivery representation. This state-free callback
/// contract neither owns an Intent implementation nor creates an APP ABI.
pub trait ServiceLifecycle<I>: Send + 'static {
    /// Names issued by this actual allocating class's constructor. Neither a
    /// ServiceInfo request nor the resident adapter supplies getClass() identity.
    fn constructor_class_identity(&self) -> ServiceClassIdentity;
    /// Original virtual Object.toString on the actual Service allocation.
    /// Image adapters invoke the image's object, not their resident envelope.
    fn object_to_string_utf16(&self)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure>;
    /// Identity of the complete Service allocation, not a callback/adapter address.
    fn identity_hash_code(&self) -> i32;
    /// Original Service.onCreate callback.
    fn on_create(&mut self) -> Result<(), String>;
    /// Existing owned failure projection of the same onCreate callback.
    fn on_create_typed(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.on_create().map_err(|message| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)))
    }
    /// Receives the complete ActiveServices start delivery, including its action-owner payload.
    fn on_start_command(&mut self, args: &ServiceStartArgs<I>) -> Result<i32, String>;
    /// Receives the complete task-removal delivery, including its action-owner payload.
    fn on_task_removed(&mut self, args: &ServiceStartArgs<I>) -> Result<(), String>;
    /// Original nullable binding endpoint.
    fn on_bind(&mut self, intent: &I) -> Result<Option<binder::SpIBinder>, native_handler_runtime::CallbackFailure>;
    /// Original rebind callback.
    fn on_rebind(&mut self, intent: &I) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original unbind callback and rebind decision.
    fn on_unbind(&mut self, intent: &I) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Original instance destruction callback.
    fn on_destroy(&mut self) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// API-34 `Service.onTimeout(startId)`. The platform default implementation is a no-op.
    fn on_timeout(&mut self, _start_id: i32) -> Result<(), String> {
        Ok(())
    }

    /// Native counterpart of `Service.onLowMemory()`.
    fn on_low_memory(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Native counterpart of `Service.onTrimMemory(int)`.
    fn on_trim_memory(&mut self, _level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        Ok(())
    }
    /// Base Service ComponentCallbacks.onConfigurationChanged is empty.
    fn on_configuration_changed(&mut self, _configuration: &Configuration)
        -> Result<(), String> { Ok(()) }
}
