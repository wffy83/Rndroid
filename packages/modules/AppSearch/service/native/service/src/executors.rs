// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ExecutorManager and the original process shared/default TPEs. All worker,
//! queue and ThreadFactory state remains in CoreOj, not in this module.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::config::{FrameworkAppSearchConfig, RateLimitConfig};
use native_core_oj::{
    native_thread_pool_executor::{RustRunnable, RustThreadPool},
};
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::{native_array_map::ArrayMap, native_monitor_client::Monitor, native_runtime_shutdown};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard};

/// Original Work owner/value for the selected AppSearch path.
pub(crate) type Work = Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// The same original ThreadPoolExecutor returned by FrameworkAppSearchEnvironment.
pub struct ExecutorService {
    pool: RustThreadPool,
}
struct Runnable(Work);
impl RustRunnable for Runnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        (self.0)()
    }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        // Actual native private Runnable class and allocation. We do not
        // invent a Java VM's synthetic lambda class or formatter result.
        let identity = (self as *const Self as usize as u32) & 0x7fff_ffff;
        Ok(format!("{}@{identity:x}", std::any::type_name::<Self>())
            .to_utf16_vec())
    }
}
impl ExecutorService {
    /// Original live static flag, two Runtime CPU queries and LBQ/default factory.
    /// No worker is started by construction.
    pub fn create_default(
        properties: &SystemServerDeviceConfig,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let fixed = properties
            .get_boolean("appsearch", "use_fixed_executor_service", false)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let core = if fixed {
            native_runtime_shutdown::available_processors().map_err(CallbackFailure::new)?
        } else {
            1
        };
        let maximum =
            native_runtime_shutdown::available_processors().map_err(CallbackFailure::new)?;
        let pool = RustThreadPool::lbq_with_default_factory(
            core,
            maximum,
            if fixed { 0 } else { 60_000_000_000 },
        )?;
        Ok(Arc::new(Self { pool }))
    }
    /// execute(Runnable), not submit: the original uncaught Thread boundary
    /// receives the same Throwable rather than an unobserved Future result.
    pub(crate) fn execute(&self, body: Work) -> Result<(), CallbackFailure> {
        self.pool.execute(Arc::new(Runnable(body)))
    }
    /// Original shutdown and awaitTermination, without shutdownNow/cancellation.
    pub(crate) fn shutdown_and_wait(&self) -> Result<(), CallbackFailure> {
        self.pool.shutdown()?;
        self.pool.await_termination(30_000_000_000)?;
        Ok(())
    }
}
/// AppSearchManagerService.SHARED_EXECUTOR, initialized before its constructor.
pub fn shared_executor(
    properties: &SystemServerDeviceConfig,
) -> Result<Arc<ExecutorService>, CallbackFailure> {
    static MONITOR: OnceCell<Monitor> = OnceCell::new();
    static VALUE: Mutex<Option<Arc<ExecutorService>>> = Mutex::new(None);
    let _monitor = MONITOR.get_or_init(Monitor::new).enter();
    if let Some(value) = lock(&VALUE).clone() {
        return Ok(value);
    }
    let value = ExecutorService::create_default(properties)?;
    *lock(&VALUE) = Some(value.clone());
    Ok(value)
}
/// Original per-user executor membership. Removing a user does not change a
/// worker/task's independent reference to its old executor or AppSearch owner.
pub struct ExecutorManager {
    config: Arc<FrameworkAppSearchConfig>,
    properties: SystemServerDeviceConfig,
    monitor: Monitor,
    users: Mutex<ArrayMap<i32, UserExecutor>>,
}
#[derive(Clone)]
/// Original UserExecutor owner/value for the selected AppSearch path.
pub(crate) enum UserExecutor {
    /// Original Plain alternative.
    Plain(Arc<ExecutorService>),
    /// Original Limited alternative.
    Limited(Arc<RateLimitedExecutor>),
}
impl UserExecutor {
    /// Original execute operation on this owner's actual fields/objects.
    pub(crate) fn execute(&self, work: Work) -> Result<(), CallbackFailure> {
        self.underlying().execute(work)
    }
    /// Original execute for package operation on this owner's actual fields/objects.
    pub(crate) fn execute_for_package(
        &self,
        work: Work,
        package: &str,
        kind: i32,
    ) -> Result<bool, CallbackFailure> {
        match self {
            Self::Plain(executor) => {
                executor.execute(work)?;
                Ok(true)
            }
            Self::Limited(executor) => executor.execute(work, package, kind),
        }
    }
    fn underlying(&self) -> &Arc<ExecutorService> {
        match self {
            Self::Plain(value) => value,
            Self::Limited(value) => &value.executor,
        }
    }
}
struct Cost {
    count: i32,
    total: i32,
}
struct RateFields {
    config: Arc<RateLimitConfig>,
    size: i32,
    total: i32,
    packages: ArrayMap<String, Cost>,
}
/// Original RateLimitedExecutor owner/value for the selected AppSearch path.
pub(crate) struct RateLimitedExecutor {
    executor: Arc<ExecutorService>,
    monitor: Monitor,
    fields: Mutex<RateFields>,
}
impl RateLimitedExecutor {
    fn new(executor: Arc<ExecutorService>, config: Arc<RateLimitConfig>) -> Arc<Self> {
        Arc::new(Self {
            executor,
            monitor: Monitor::new(),
            fields: Mutex::new(RateFields {
                config,
                size: 0,
                total: 0,
                packages: ArrayMap::new(),
            }),
        })
    }
    fn execute(
        self: &Arc<Self>,
        work: Work,
        package: &str,
        kind: i32,
    ) -> Result<bool, CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            let mut fields = lock(&self.fields);
            let cost = fields.config.cost(kind);
            let package_total = fields.packages.get(package).map_or(0, |value| value.total);
            if package_total.wrapping_add(cost) > fields.config.per_package
                || fields.total.wrapping_add(cost) > fields.config.total
            {
                return Ok(false);
            }
            fields.size = fields.size.wrapping_add(1);
            fields.total = fields.total.wrapping_add(cost);
            if !fields.packages.contains_key(package) {
                fields
                    .packages
                    .insert(package.to_owned(), Cost { count: 0, total: 0 });
            }
            let info = fields
                .packages
                .get_mut(package)
                .expect("same original inserted task cost");
            info.count = info.count.wrapping_add(1);
            info.total = info.total.wrapping_add(cost);
        }
        let executor = self.clone();
        let package = package.to_owned();
        // No rejection compensation: original add commits before execute;
        // only the actually run wrapper finally removes its accounted task.
        self.executor.execute(Box::new(move || {
            let result = work();
            executor.remove(&package, kind)?; // finally failure replaces body failure
            result
        }))?;
        Ok(true)
    }
    fn remove(&self, package: &str, kind: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let mut fields = lock(&self.fields);
        if !fields.packages.contains_key(package) {
            drop(fields);
            return crate::config::log(
                6,
                "AppSearchRateLimitExec",
                &format!("There are no tasks to remove from the queue for package: {package}"),
            );
        }
        // Original rereads the CURRENT config, not the cost captured at add.
        let cost = fields.config.cost(kind);
        fields.size = fields.size.wrapping_sub(1);
        fields.total = fields.total.wrapping_sub(cost);
        let info = fields
            .packages
            .get_mut(package)
            .expect("same original task cost entry");
        info.count = info.count.wrapping_sub(1);
        info.total = info.total.wrapping_sub(cost);
        if info.count <= 0 || info.total <= 0 {
            fields.packages.remove(package);
        }
        Ok(())
    }
}
impl ExecutorManager {
    /// Original constructor only retains the same config.
    pub fn new(
        config: Arc<FrameworkAppSearchConfig>,
        properties: SystemServerDeviceConfig,
    ) -> Self {
        Self {
            config,
            properties,
            monitor: Monitor::new(),
            users: Mutex::new(ArrayMap::new()),
        }
    }
    /// Reads the real cached rate-limit flag on every request, before membership.
    pub(crate) fn user_executor(&self, user: i32) -> Result<UserExecutor, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.config.rate_limit_enabled()? {
            let config = self.config.rate_limit_config()?;
            if let Some(UserExecutor::Limited(value)) = lock(&self.users).get(&user).cloned() {
                let _rate_monitor = value.monitor.enter();
                lock(&value.fields).config = config;
                return Ok(UserExecutor::Limited(value.clone()));
            }
            let executor = ExecutorService::create_default(&self.properties)?;
            let value = UserExecutor::Limited(RateLimitedExecutor::new(executor, config));
            lock(&self.users).insert(user, value.clone());
            return Ok(value);
        }
        if let Some(value) = lock(&self.users).get(&user).cloned() {
            return Ok(UserExecutor::Plain(value.underlying().clone()));
        }
        let value = UserExecutor::Plain(ExecutorService::create_default(&self.properties)?);
        lock(&self.users).insert(user, value.clone());
        Ok(value)
    }
    /// Commits map removal first. Neither shutdown nor interrupted/timed-out
    /// termination restores membership or invokes shutdownNow.
    pub fn remove_user(&self, user: i32) -> Result<(), CallbackFailure> {
        let value = {
            let _monitor = self.monitor.enter();
            lock(&self.users).remove(&user)
        };
        if let Some(value) = value {
            value.underlying().shutdown_and_wait()?;
        }
        Ok(())
    }
}
