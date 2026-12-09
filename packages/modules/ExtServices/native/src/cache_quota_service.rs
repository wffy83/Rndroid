// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ExtServices CacheQuotaServiceImpl, behind its Framework Service lifecycle.
//!
//! The image factory pairs the original ServiceInfo and ActivityThread base Context with this
//! owner. Publication remains gated on the complete APP and StorageStats consumer path.

use binder::{BinderFeatures, Interface, SpIBinder, Status, Strong};
use native_application_client::Application;
use native_bundle_object_client::Bundle;
use native_cache_quota_hint_client::CacheQuotaHint;
use native_cache_quota_service_client::{BnCacheQuotaService, ICacheQuotaService};
use native_handler_runtime::{
    CallbackFailure, HandlerError, Looper, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_remote_callback_client::RemoteCallback;
use native_service_context_client::{ServiceContext, StorageManager};
use native_storage_manager_client::{compute_storage_cache_bytes, StorageCacheBytesSnapshot};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Mutex};

const REQUEST_LIST_KEY: &str = "requests";
const MSG_SEND_LIST: i32 = 1;
const STORAGE_NAMESPACE: &str = "storage_native_boot";

/// One original Service instance. The wrapper and Handler are assigned in `onCreate` order.
pub(crate) struct CacheQuotaService {
    core: Arc<Core>,
    wrapper: Option<Strong<dyn ICacheQuotaService>>,
}

struct Core {
    application: Application,
    user_id: i32,
    base_context: Mutex<Option<ServiceContext>>,
    handler: Mutex<Option<TypedHandler<Request>>>,
}

// The queued Message.obj Pair strongly retains the Service while the Handler owns only its
// dispatcher. This preserves queued work without a permanent Rust Arc cycle.
struct Request {
    service: Arc<Core>,
    callback: Option<RemoteCallback>,
    requests: Option<Vec<Option<CacheQuotaHint>>>,
}

struct Dispatcher;

#[derive(Debug)]
struct CacheQuotaDispatchError(String);
impl fmt::Display for CacheQuotaDispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl Error for CacheQuotaDispatchError {}

impl CacheQuotaService {
    /// The image factory calls this only after the same Application's original onCreate.
    pub(crate) fn new(application: Application, user_id: i32) -> Self {
        Self {
            core: Arc::new(Core {
                application,
                user_id,
                base_context: Mutex::new(None),
                handler: Mutex::new(None),
            }),
            wrapper: None,
        }
    }

    /// `CacheQuotaService.onCreate`: default Service hook, wrapper, then async main Handler.
    pub(crate) fn on_create(&mut self, base_context: ServiceContext) -> Result<(), String> {
        *self
            .core
            .base_context
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(base_context);
        if self.wrapper.is_some() {
            return Err("CacheQuotaService.onCreate called twice".to_owned());
        }
        self.wrapper = Some(BnCacheQuotaService::new_binder(
            Endpoint {
                service: Arc::clone(&self.core),
            },
            BinderFeatures::default(),
        ));
        let queue = Looper::main_queue().ok_or("CacheQuotaService has no main Looper")?;
        let handler = queue.create_handler(true, false);
        let dispatcher: Arc<dyn TypedEventDispatcher<Request>> = Arc::new(Dispatcher);
        *self
            .core
            .handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handler.typed(dispatcher));
        Ok(())
    }

    /// `CacheQuotaService.onBind` returns the one wrapper Binder created at onCreate.
    pub(crate) fn on_bind(&self) -> Option<SpIBinder> {
        self.wrapper.as_ref().map(|wrapper| wrapper.as_binder())
    }

    /// Original default Service.onDestroy leaves already queued messages and Binder leases live.
    pub(crate) fn on_destroy(&mut self) {}
}

struct Endpoint {
    service: Arc<Core>,
}
impl Interface for Endpoint {}
impl ICacheQuotaService for Endpoint {
    fn compute_cache_quota_hints(
        &self,
        callback: Option<RemoteCallback>,
        requests: Option<Vec<Option<CacheQuotaHint>>>,
    ) -> binder::Result<()> {
        let handler = self
            .service
            .handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let handler = handler.ok_or_else(|| {
            Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("CacheQuotaService mHandler is null"),
            )
        })?;
        let event = Request {
            service: Arc::clone(&self.service),
            callback,
            requests,
        };
        match handler.send(
            event,
            MessageOptions {
                what: MSG_SEND_LIST,
                ..Default::default()
            },
        ) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => {
                // A synchronous Runtime failure is not a second Binder result channel; the
                // original Handler exception escapes on its owning main thread.
                panic!("CacheQuotaService Handler failed: {error}")
            }
            Err(HandlerError::NullTokenOnSharedHandler) => {
                panic!("CacheQuotaService sent a null token to a shared Handler")
            }
        }
    }
}

impl TypedEventDispatcher<Request> for Dispatcher {
    fn dispatch(&self, event: Request) {
        if let Err(error) = self.try_dispatch(event) {
            panic!("CacheQuotaService dispatch failed: {error}");
        }
    }

    fn try_dispatch(&self, event: Request) -> Result<(), CallbackFailure> {
        event.service.process(event.callback, event.requests)
    }
}

impl Core {
    fn process(
        &self,
        callback: Option<RemoteCallback>,
        requests: Option<Vec<Option<CacheQuotaHint>>>,
    ) -> Result<(), CallbackFailure> {
        // `requests.size()` is evaluated by the subclass before the null callback dereference.
        let requests = requests.ok_or_else(null_dereference_failure)?;
        let processed = native_extservices_cache_quota_algorithm::compute(requests, |uuid| {
            self.reserved_cache_size(uuid)
        })
        .map_err(|error| CallbackFailure::new(CacheQuotaDispatchError(error)))?;
        let result = Bundle::new();
        let values = processed.iter().map(|value| value.as_ref().map(CacheQuotaHint::as_parcelable))
            .collect::<Vec<_>>();
        let values = values.iter().map(Option::as_ref).collect::<Vec<_>>();
        result.put_parcelable_list(Some(REQUEST_LIST_KEY), Some(&values))?;
        let callback = callback.ok_or_else(null_dereference_failure)?;
        // RemoteCallback catches only an actual RemoteException. An unchecked direct-listener
        // or proxy failure remains the same producer on this original APP main Handler.
        callback.send_result(Some(&result))
    }

    fn reserved_cache_size(&self, uuid: Option<&str>) -> Result<i64, String> {
        // Preserve `getSystemService(StorageManager.class)` before TextUtils.isEmpty(uuid).
        let context = self
            .base_context
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .ok_or("CacheQuotaService lacks its attached base Context")?;
        let storage = context
            .storage_manager()?
            .ok_or("CacheQuotaService StorageManager is null")?;
        if uuid.map_or(true, str::is_empty) {
            let path = native_environment_root::data_path().map_err(|error| error.to_string())?;
            let data = native_file_path_client::FilePath::new(Some(path))
                .map_err(|error| error.to_string())?;
            return self.compute_storage_cache_bytes(&storage, Some(&data));
        }
        let uuid = uuid.expect("nonempty UUID branch");
        for volume in storage
            .storage_volumes()
            .map_err(|error| error.to_string())?
        {
            let volume = volume.ok_or_else(null_dereference_failure)
                .map_err(|error| error.to_string())?;
            if volume.uuid() == Some(uuid) {
                return self.compute_storage_cache_bytes(&storage, volume.directory());
            }
        }
        Ok(0)
    }

    fn compute_storage_cache_bytes(
        &self,
        manager: &StorageManager,
        path: Option<&native_file_path_client::FilePath>,
    ) -> Result<i64, String> {
        // A matched volume may return a null File. StorageManager reads all three live
        // DeviceConfig values before its first path.getTotalSpace dereference.
        let config = native_device_config_read::ApplicationDeviceConfig::new(
            self.application.clone(),
            self.user_id,
        );
        let high_threshold = config
            .get_int(STORAGE_NAMESPACE, "storage_threshold_percent_high", 20)
            .map_err(|error| error.to_string())?;
        let high_reserve = config
            .get_int(STORAGE_NAMESPACE, "cache_reserve_percent_high", 10)
            .map_err(|error| error.to_string())?;
        let low_reserve = config
            .get_int(STORAGE_NAMESPACE, "cache_reserve_percent_low", 2)
            .map_err(|error| error.to_string())?;
        let path = path.ok_or("StorageManager.computeStorageCacheBytes received null path")?;
        let file = path;
        let total = file.total_space().map_err(|error| error.to_string())?;
        let usable = file.usable_space().map_err(|error| error.to_string())?;
        // getStorageLowBytes reads Settings percentage, calls File.getTotalSpace again,
        // then reads Settings maximum. The two File calls are intentionally not collapsed.
        let settings = manager.threshold_settings()?;
        let low_percent = settings.percentage().map_err(|error| error.to_string())?;
        let second_total = file.total_space().map_err(|error| error.to_string())?;
        let low_bytes = second_total.wrapping_mul(i64::from(low_percent)) / 100;
        let max_low_bytes = settings.max_bytes().map_err(|error| error.to_string())?;
        Ok(compute_storage_cache_bytes(StorageCacheBytesSnapshot {
            threshold_percent_high: high_threshold,
            reserve_percent_high: high_reserve,
            reserve_percent_low: low_reserve,
            total_bytes: total,
            usable_bytes: usable,
            threshold_low_bytes: low_bytes.min(max_low_bytes),
        }))
    }
}

fn null_dereference_failure() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
