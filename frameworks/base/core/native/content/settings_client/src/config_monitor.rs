// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings.Config's real RemoteCallback over the same process-shared Config provider holder.
//! The only selected caller supplies its original Executors.newSingleThreadExecutor. There is
//! no provider-side executor, private callback service, identity clear or second Settings cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_content_runtime::{ContentArguments, ContentCall, ContentError, ContentResolverClient, ContentValue};
use native_handler_runtime::CallbackFailure;
use crate::native_remote_callback_client::OnResultListener;
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor::{RunnableTask, SingleThreadExecutor, native_thread_client::RustRun};
#[cfg(not(native_framework_libcore))]
use native_thread_pool_executor_client::{Run, SingleThreadExecutor, Task};
#[cfg(native_framework_libcore)]
use native_thread_client::UncaughtFailure;
#[cfg(not(native_framework_libcore))]
use native_thread_pool_executor_client::UncaughtFailure;
use std::{ffi::c_void, sync::Arc};

pub use native_device_config_values::MonitorCallback;
struct Listener {
    executor: Arc<SingleThreadExecutor>,
    callback: Arc<dyn MonitorCallback>,
}
enum Event { Namespace(Vec<u16>), Access(Vec<u16>, Vec<u16>) }
struct Posted { callback: Arc<dyn MonitorCallback>, event: Event }
impl Posted {
    fn run(&self) -> UncaughtFailure {
        let result = match &self.event {
            Event::Namespace(namespace) => self.callback.on_namespace_update(namespace.clone()),
            Event::Access(package, namespace) => self.callback.on_device_config_access(package.clone(), namespace.clone()),
        };
        match result {
            Ok(()) => UncaughtFailure::success(),
            Err(original) => original.into_future_completion().clone_failure(),
        }
    }
}

#[cfg(native_framework_libcore)]
impl RustRun for Posted {
    unsafe fn run(&self, _: *const c_void) -> UncaughtFailure { self.run() }
}

// API: M:java.util.concurrent.Executor#execute(Runnable)
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn run(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    (*context.cast::<Posted>()).run()
}

// API: M:java.util.concurrent.Executor#execute(Runnable)
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release(context: *mut c_void) { drop(Box::from_raw(context.cast::<Posted>())); }

fn rejected_callback() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "Config monitor executor rejection has no original Throwable projection"))
}

impl OnResultListener for Listener {
    fn on_result(&self, result: Option<native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure> {
        let result = result.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bundle = result;
        let kind = bundle.get_string(Some("monitor_callback_type"))?.unwrap_or_default();
        let event = if kind == "namespace_updated_callback".to_utf16_vec() {
            let Some(namespace) = bundle.get_string(Some("namespace"))? else { return Ok(()); };
            Event::Namespace(namespace)
        } else if kind == "access_callback".to_utf16_vec() {
            // Original evaluates the two getters in this order even if the first is null.
            let package = bundle.get_string(Some("calling_package"))?;
            let namespace = bundle.get_string(Some("namespace"))?;
            let (Some(namespace), Some(package)) = (namespace, package) else { return Ok(()); };
            Event::Access(package, namespace)
        } else {
            crate::native_log_output::warning(crate::native_log_output::SYSTEM, "Settings", "Unrecognized DeviceConfig callback");
            return Ok(());
        };
        let posted = Posted { callback: self.callback.clone(), event };
        #[cfg(native_framework_libcore)]
        {
            let task = RunnableTask::new(Arc::new(posted));
            match self.executor.execute_task(&task) {
                Ok(true) => Ok(()),
                Ok(false) => Err(rejected_callback()),
                Err(original) => Err(unsafe { CallbackFailure::from_uncaught(original) }),
            }
        }
        #[cfg(not(native_framework_libcore))]
        {
            let task = unsafe { Task::new(Run { context: Box::into_raw(Box::new(posted)).cast(),
                invoke: run, release }) };
            self.executor.execute(&task).map_err(|error| match error.into_uncaught() {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => rejected_callback(),
            })
        }
    }
}

/// Original Settings.Config.setMonitorCallbackAsUser, with real Bundle/RemoteCallback fields.
/// Its shared Config holder retains the original stable provider; only RemoteException is caught.
pub fn set_monitor_callback(resolver: &ContentResolverClient, executor: Arc<SingleThreadExecutor>,
    callback: Arc<dyn MonitorCallback>) -> Result<(), CallbackFailure> {
    let result = (|| {
        let user = resolver.context_user_id()?;
        let mut args = ContentArguments::default();
        args.0.insert("_user".to_owned(), ContentValue::Integer(i64::from(user)));
        let callback = crate::native_remote_callback::new_original(Arc::new(Listener { executor, callback }))
            .map_err(|error| ContentError::Original(native_binder_death::failure::status_to_callback_failure(error.into())))?;
        args.0.insert("_monitor_callback_key".to_owned(), ContentValue::RemoteCallback(callback.as_binder()));
        let provider = super::name_value_cache::provider(resolver, 3, user)?;
        provider.call(&resolver.attribution(), &ContentCall {
            authority: "settings".to_owned(), method: "REGISTER_MONITOR_CALLBACK_config".to_owned(),
            argument: None, extras: Some(args),
        })?;
        Ok::<_, ContentError>(())
    })();
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let original = error.into_callback_failure();
            if !native_binder_death::is_remote_callback_failure(&original) { return Err(original); }
            let readout = native_throwable_sdk::borrowed_readout(&original)
                .expect("checked RemoteException producer has its original readout");
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                &"Settings".to_utf16_vec(),
                &"Can't set config monitor callback".to_utf16_vec(), readout) }
                .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
        }
    }
}
