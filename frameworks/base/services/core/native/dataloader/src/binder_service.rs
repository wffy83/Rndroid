// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder server for API-34's `android.content.pm.IDataLoaderManager` authority.

use super::runtime::{NativeDataLoaderRuntime, PendingDataLoaderBinding};
use super::system_server::{DataLoaderPackageCaller, DataLoaderPackageResolver};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_data_loader_aidl::aidl::android::content::pm::DataLoaderParamsParcel::DataLoaderParamsParcel;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoader::IDataLoader;
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderManager::{
    BnDataLoaderManager, IDataLoaderManager,
};
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderStatusListener::IDataLoaderStatusListener;
use std::sync::{Arc, RwLock};

const PER_USER_RANGE: u32 = 100_000;

pub(crate) trait DataLoaderPublication: Send + Sync {
    fn require_published(&self) -> Result<(), String>;
}

pub(crate) struct DataLoaderPackageResolverSlot {
    package: RwLock<Option<Arc<dyn DataLoaderPackageResolver>>>,
}

impl DataLoaderPackageResolverSlot {
    pub(crate) fn new() -> Self {
        Self {
            package: RwLock::new(None),
        }
    }

    pub(crate) fn attach(&self, package: Arc<dyn DataLoaderPackageResolver>) -> Result<(), String> {
        let mut slot = self
            .package
            .write()
            .map_err(|_| "DataLoaderManager Package resolver lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "DataLoaderManager Package resolver was attached more than once".to_owned(),
            );
        }
        *slot = Some(package);
        Ok(())
    }

    fn get(&self) -> Option<Arc<dyn DataLoaderPackageResolver>> {
        self.package
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn clear(&self) {
        self.package
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }
}

pub(crate) struct NativeDataLoaderManagerService {
    runtime: Arc<NativeDataLoaderRuntime>,
    package: Arc<DataLoaderPackageResolverSlot>,
    publication: Arc<dyn DataLoaderPublication>,
}

impl NativeDataLoaderManagerService {
    pub(crate) fn new(
        runtime: Arc<NativeDataLoaderRuntime>,
        package: Arc<DataLoaderPackageResolverSlot>,
        publication: Arc<dyn DataLoaderPublication>,
    ) -> Self {
        Self {
            runtime,
            package,
            publication,
        }
    }

    pub(crate) fn into_binder(self) -> Strong<dyn IDataLoaderManager> {
        BnDataLoaderManager::new_binder(self, BinderFeatures::default())
    }

    fn transaction(&self) -> binder::Result<BinderTransactionContext> {
        self.publication
            .require_published()
            .map_err(illegal_state)?;
        Ok(BinderTransactionContext::capture())
    }

    fn caller(transaction: &BinderTransactionContext) -> binder::Result<DataLoaderPackageCaller> {
        let uid = i32::try_from(transaction.calling_uid())
            .map_err(|_| illegal_state("Binder calling UID exceeds Android signed range"))?;
        let user_id = i32::try_from(transaction.calling_uid() / PER_USER_RANGE)
            .map_err(|_| illegal_state("Binder calling user exceeds Android signed range"))?;
        Ok(DataLoaderPackageCaller {
            uid,
            pid: transaction.calling_pid(),
            user_id,
        })
    }
}

impl Interface for NativeDataLoaderManagerService {}

impl IDataLoaderManager for NativeDataLoaderManagerService {
    fn r#bindToDataLoader(
        &self,
        id: i32,
        params: &DataLoaderParamsParcel,
        bind_delay_ms: i64,
        listener: &Strong<dyn IDataLoaderStatusListener>,
    ) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let caller = Self::caller(&transaction)?;
        if let Some(matches) = self.runtime.active_id_matches(id, caller) {
            return Ok(matches);
        }
        if self.runtime.has_foreign_connection(id, caller) {
            return Ok(false);
        }
        // Without D03 there is no legitimate component bind. Reject synchronously rather than
        // acknowledging a Handler post that can never reach ActiveServices.
        if !self.runtime.has_bindings() {
            return Ok(false);
        }
        if params.packageName.is_empty() || params.className.is_empty() {
            return Ok(false);
        }
        let Some(package) = self.package.get() else {
            self.runtime
                .diagnostic_error("DataLoader Package resolver is not attached");
            return Ok(false);
        };
        let requested = super::system_server::DataLoaderComponentName {
            package_name: params.packageName.clone(),
            class_name: params.className.clone(),
        };
        // Package resolution runs under the original caller identity/user before any Handler
        // handoff, matching queryIntentServicesAsUser. The returned component is only an
        // ephemeral candidate: the Handler re-enters this same live resolver before D03 performs
        // its independent system-identity ActiveServices bind checks.
        let resolved = match package.resolve_data_loader_service(&requested, caller) {
            Ok(resolved) => resolved,
            Err(error) => {
                self.runtime.diagnostic_error(&format!(
                    "Failed to resolve DataLoader component {}: {error}",
                    requested.flatten()
                ));
                return Ok(false);
            }
        };
        let Some(resolved) = resolved else {
            return Ok(false);
        };
        let delay = u64::try_from(bind_delay_ms.max(0))
            .map_err(|_| illegal_argument("invalid DataLoader bind delay"))?;
        let request = PendingDataLoaderBinding {
            id,
            requested_component: requested,
            resolved_component: resolved,
            caller,
            package_resolver: package,
            delay_millis: delay,
            listener: listener.clone(),
        };
        match self.runtime.request_binding(request) {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    fn r#getDataLoader(
        &self,
        data_loader_id: i32,
    ) -> binder::Result<Option<Strong<dyn IDataLoader>>> {
        let transaction = self.transaction()?;
        let caller = Self::caller(&transaction)?;
        self.runtime
            .loader(data_loader_id, caller)
            .map_err(security)
    }

    fn r#unbindFromDataLoader(&self, data_loader_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let caller = Self::caller(&transaction)?;
        self.runtime
            .destroy_and_unbind(data_loader_id, caller)
            .map_err(security)
    }
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}
