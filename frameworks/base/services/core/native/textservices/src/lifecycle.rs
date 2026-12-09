// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TSMS Lifecycle: constructor first, Internal then Binder publication.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::textservices::{service::TextServicesManagerService, Result};
use native_framework::native_context_impl::NativeApplicationContext;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser};
use std::sync::{Arc, Weak};

/// The original system-service wrapper retaining the same constructed authority.
pub struct Lifecycle {
    pub(super) service: Arc<TextServicesManagerService>,
    this: Weak<Self>,
}
impl Lifecycle {
    /// Original declared class name used before its constructor is invoked.
    pub const CLASS_NAME: &str =
        "com.android.server.textservices.TextServicesManagerService$Lifecycle";
    /// Runs the original TSMS constructor before SystemServiceManager registration.
    pub fn new(context: NativeApplicationContext) -> Result<Arc<Self>> {
        let service = TextServicesManagerService::new(context)?;
        Ok(Arc::new_cyclic(|this| Self {
            service,
            this: this.clone(),
        }))
    }
    fn start(&self) -> Result<()> {
        let owner = self.this.upgrade().ok_or_else(|| {
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "original TextServices Lifecycle allocation was retired",
            ))
        })?;
        crate::textservices::internal::publish(owner)?;
        let binder = crate::textservices::binder_service::new(self.service.clone());
        // Same SystemService.publishBinderService overload and original
        // ServiceManager RemoteException catch; no native addService substitute.
        native_framework::native_framework_service_manager::add_service_original(
            &"textservices".to_utf16_vec(),
            &binder,
        )
    }
}
impl SystemService for Lifecycle {
    fn name(&self) -> &'static str {
        Self::CLASS_NAME
    }
    fn on_start(&self) -> std::result::Result<(), String> {
        self.start().map_err(|error| error.to_string())
    }
    fn on_start_typed(&self) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_unlocking(&self, user: &TargetUser) -> std::result::Result<(), String> {
        self.service
            .unlock(user.user_id() as i32)
            .map_err(|error| error.to_string())
    }
    fn on_user_unlocking_typed(
        &self,
        user: &TargetUser,
    ) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.service
            .unlock(user.user_id() as i32)
            .map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_stopping(&self, user: &TargetUser) -> std::result::Result<(), String> {
        self.service
            .stop(user.user_id() as i32)
            .map_err(|error| error.to_string())
    }
    fn on_user_stopping_typed(
        &self,
        user: &TargetUser,
    ) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.service
            .stop(user.user_id() as i32)
            .map_err(SystemServicePhaseFailure::Original)
    }
}
