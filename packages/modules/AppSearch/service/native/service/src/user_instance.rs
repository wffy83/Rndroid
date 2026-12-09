// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-user AppSearchUserInstanceManager, with separate instance and
//! storage-info monitors. No shared service/Context state is relocated here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    config::FrameworkAppSearchConfig,
    environment::{appsearch_directory, operation_error},
    platform_logger::PlatformLogger,
    user_storage::UserStorageInfo,
};
use native_appsearch_localstorage::{stats::InitializeStats, AppSearchImpl};
use native_framework::{
    native_array_map::ArrayMap,
    native_context_impl::{NativeApplicationContext, NativeContextPermissionManager},
    native_monitor_client::Monitor,
};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> {
    v.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Actual VisibilityCheckerImpl constructor/retained fields. The selected
/// initialize/setSchema/put branch has no registered observer/global query and
/// does not invent an ACL answer from its nullable constructor PermissionManager.
pub struct VisibilityCheckerImpl {
    _context: NativeApplicationContext,
    _permission_manager: Option<NativeContextPermissionManager>,
}
impl VisibilityCheckerImpl {
    fn new(context: NativeApplicationContext) -> Result<Arc<Self>> {
        let manager = context
            .permission_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(Arc::new(Self {
            _context: context,
            _permission_manager: manager,
        }))
    }
}
impl native_appsearch_localstorage::VisibilityChecker for VisibilityCheckerImpl {}
/// Original AppSearchUserInstance owner/value for the selected AppSearch path.
pub struct AppSearchUserInstance {
    /// Original logger field.
    pub logger: Arc<PlatformLogger>,
    /// Original backend field.
    pub backend: Arc<AppSearchImpl>,
    /// Original visibility checker field.
    pub visibility_checker: Arc<VisibilityCheckerImpl>,
}
/// Original AppSearchUserInstanceManager owner/value for the selected AppSearch path.
pub struct AppSearchUserInstanceManager {
    instances_monitor: Monitor,
    instances: Mutex<ArrayMap<i32, Arc<AppSearchUserInstance>>>,
    storage_monitor: Monitor,
    storage: Mutex<ArrayMap<i32, Arc<UserStorageInfo>>>,
}
impl AppSearchUserInstanceManager {
    /// Original get instance operation on this owner's actual fields/objects.
    pub fn get_instance() -> Arc<Self> {
        static VALUE: OnceCell<Arc<AppSearchUserInstanceManager>> = OnceCell::new();
        VALUE
            .get_or_init(|| {
                Arc::new(Self {
                    instances_monitor: Monitor::new(),
                    instances: Mutex::new(ArrayMap::new()),
                    storage_monitor: Monitor::new(),
                    storage: Mutex::new(ArrayMap::new()),
                })
            })
            .clone()
    }
    /// Original get or create operation on this owner's actual fields/objects.
    pub fn get_or_create(
        &self,
        context: NativeApplicationContext,
        user: i32,
        config: Arc<FrameworkAppSearchConfig>,
    ) -> Result<Arc<AppSearchUserInstance>> {
        let _monitor = self.instances_monitor.enter();
        if let Some(instance) = lock(&self.instances).get(&user).cloned() {
            return Ok(instance);
        }
        // Hold the SAME original mInstancesLocked monitor over the full
        // constructor, Icing/Visibility recovery, storage TWR and logger.
        let total_start = native_framework::native_system_clock_client::elapsed_realtime();
        let mut stats = InitializeStats::default();
        let logger = PlatformLogger::new(context.clone(), config.clone());
        let directory = appsearch_directory(user)?;
        let icing = directory
            .child(Some(&"icing".to_utf16_vec()))
            .map_err(|error| operation_error(error.into()))?;
        crate::config::log(
            4,
            "AppSearchUserInstanceMa",
            &format!(
                "Creating new AppSearch instance at: {}",
                native_framework::native_app_search_manager::model::proto_text(icing.as_utf16())
            ),
        )?;
        let visibility_checker = VisibilityCheckerImpl::new(context.clone())?;
        let absolute = icing
            .absolute_file()
            .map_err(|error| operation_error(error.into()))?;
        let backend = AppSearchImpl::new_with_stats(
            &native_framework::native_app_search_manager::model::proto_text(absolute.as_utf16()),
            config,
            Some(&mut stats),
            Some(visibility_checker.clone()),
        )
        .map_err(|error| error.failure())?;
        let storage = self.get_or_create_storage(context, user)?;
        storage.update_file(&backend)?;
        stats.total =
            native_framework::native_system_clock_client::elapsed_realtime().wrapping_sub(total_start) as i32;
        logger.log_initialize(&stats)?;
        let instance = Arc::new(AppSearchUserInstance {
            logger,
            backend,
            visibility_checker,
        });
        lock(&self.instances).insert(user, instance.clone()); // commit only after all above
        Ok(instance)
    }
    /// Original get or create storage operation on this owner's actual fields/objects.
    pub fn get_or_create_storage(
        &self,
        _context: NativeApplicationContext,
        user: i32,
    ) -> Result<Arc<UserStorageInfo>> {
        let _monitor = self.storage_monitor.enter();
        if let Some(info) = lock(&self.storage).get(&user).cloned() {
            return Ok(info);
        }
        let directory = appsearch_directory(user)?;
        let storage = UserStorageInfo::new(&directory)?;
        lock(&self.storage).insert(user, storage.clone());
        Ok(storage)
    }
    /// Original get operation on this owner's actual fields/objects.
    pub fn get(&self, user: i32) -> Result<Arc<AppSearchUserInstance>> {
        let _monitor = self.instances_monitor.enter();
        lock(&self.instances).get(&user).cloned().ok_or_else(|| {
            native_throwable_sdk::illegal_state_message(Some(
                &format!("AppSearchUserInstance has never been created for: UserHandle{{{user}}}")
                    .to_utf16_vec(),
            ))
        })
    }
    /// Original get or null operation on this owner's actual fields/objects.
    pub fn get_or_null(&self, user: i32) -> Option<Arc<AppSearchUserInstance>> {
        let _monitor = self.instances_monitor.enter();
        lock(&self.instances).get(&user).cloned()
    }
    /// Original users operation on this owner's actual fields/objects.
    pub fn users(&self) -> Vec<i32> {
        let _monitor = self.instances_monitor.enter();
        lock(&self.instances).keys().copied().collect()
    }
    /// Original close and remove operation on this owner's actual fields/objects.
    pub fn close_and_remove(&self, user: i32) -> Result<()> {
        {
            let _monitor = self.instances_monitor.enter();
            let instance = lock(&self.instances).remove(&user);
            if let Some(instance) = instance {
                instance.backend.close().map_err(|error| error.failure())?;
            }
        }
        let _monitor = self.storage_monitor.enter();
        lock(&self.storage).remove(&user);
        Ok(())
    }
}
