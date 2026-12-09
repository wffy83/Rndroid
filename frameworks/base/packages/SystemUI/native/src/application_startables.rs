// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SystemUIApplication's original service-array/start gate and boot delivery.
//! The actual component supplies its original providers; this does not build a
//! placeholder Application, choose empty startables, or fabricate a started graph.
use crate::{boot_complete_cache::BootCompleteCacheImpl,
    core_startable::{NamedProvider, Provider, Startable}, dump_manager::DumpManager,
    init_controller::InitController};
use native_handler_runtime::CallbackFailure;
use native_timings_trace_log_client::TimingsTraceLog;
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "SystemUIService";
const TRACE_TAG_APP: u64 = 1 << 12;

/// The original ConfigurationController callback facet, implemented by the
/// component's actual controller. It is not a success/default controller.
pub trait ConfigurationController: Send + Sync {
    fn class_simple_name(&self) -> &'static str;
    fn on_configuration_changed(&self, configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure>;
}

struct Fields {
    // Original mServices is null until entering the private start method. Its
    // individual slots stay null if provider/start fails before the assignment.
    services: Option<Arc<Mutex<Vec<Option<Startable>>>>>,
    services_started: bool,
    boot_cache: Option<Arc<BootCompleteCacheImpl>>,
}

/// These fields belong to the same SystemUIApplication, not a process/global
/// registry. Short field guards never span Android calls, callbacks or releases.
pub struct ApplicationStartables {
    fields: Mutex<Fields>,
}
impl Default for ApplicationStartables {
    fn default() -> Self { Self::new() }
}
impl ApplicationStartables {
    pub fn new() -> Self {
        Self { fields: Mutex::new(Fields { services: None, services_started: false,
            boot_cache: None }) }
    }
    /// Original onCreate assignment to mBootCompleteCache. Reentrant onCreate
    /// does not recreate/reset the original service-array or started flag.
    pub fn set_boot_cache(&self, cache: Arc<BootCompleteCacheImpl>) {
        let retired = lock(&self.fields).boot_cache.replace(cache);
        drop(retired);
    }
    /// Fresh read of that same nullable Application field at each Java expression.
    pub fn boot_cache(&self) -> Result<Arc<BootCompleteCacheImpl>, CallbackFailure> {
        lock(&self.fields).boot_cache.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Called only after the public SystemUIApplication method has performed its
    /// original resource getter and map assembly, including per-user overrides.
    /// Diagnostic selection stays in that one explicit product gate; a deferred
    /// CoreStartable is not represented here by a success/no-op provider.
    pub fn start_services_if_needed(&self, startables: &[NamedProvider],
        metrics_prefix: &str, vendor: Option<(&str, &Provider)>, user_id: i32,
        get_dump_manager: impl FnOnce() -> Result<Arc<DumpManager>, CallbackFailure>,
        get_init_controller: impl FnOnce() -> Result<Arc<InitController>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if lock(&self.fields).services_started { return Ok(()); }
        let retired = lock(&self.fields).services.replace(Arc::new(Mutex::new(
            vec![None; startables.len() + usize::from(vendor.is_some())])));
        drop(retired);

        if !self.boot_cache()?.is_boot_complete()
            && native_system_properties_read_sdk::get("sys.boot_completed")? == "1" {
            self.boot_cache()?.set_boot_complete()?;
        }

        // Original component getters remain at their actual evaluation points:
        // do not dereference lazy providers while constructing the Application.
        let dump_manager = get_dump_manager()?;
        verbose(&format!("Starting SystemUI services for user {user_id}."))?;
        let timing = TimingsTraceLog::new(Some(&"SystemUIBootTiming".encode_utf16().collect::<Vec<_>>()), TRACE_TAG_APP)?;
        timing.trace_begin(Some(&metrics_prefix.encode_utf16().collect::<Vec<_>>()))?;
        for (index, (class_name, provider)) in startables.iter().enumerate() {
            self.time_initialization(class_name, metrics_prefix, &timing, || {
                // Java evaluates the LHS array reference/index before the RHS.
                // A reentrant start may replace mServices, but this assignment
                // still targets the original captured array, not its replacement.
                let array = self.service_array();
                let started = Self::start_startable(class_name, provider)?;
                Self::assign(array, index, started)
            })?;
        }
        if let Some((class_name, provider)) = vendor {
            self.time_initialization(class_name, metrics_prefix, &timing, || {
                let array = self.service_array();
                let index = self.service_count()?.checked_sub(1)
                    .ok_or_else(|| index_error(0, 0))?;
                // The concrete allocating-class provider replaces reflection's
                // pure class-loading mechanism. Its constructor/body is still real.
                let started = Self::start_additional_startable(class_name, provider)?;
                Self::assign(array, index, started)
            })?;
        }

        // Original loop rereads the current mServices array and boot-cache flag;
        // callbacks can change live state. No snapshot is substituted for it.
        let mut index = 0;
        while index < self.service_count()? {
            if self.boot_cache()?.is_boot_complete() {
                Self::notify_boot_completed(&self.service(index)?)?;
            }
            let service = self.service(index)?;
            dump_manager.register_dumpable(service.object.class_identity().name,
                service.dumpable.clone())?;
            index += 1;
        }
        get_init_controller()?.execute_post_init_tasks()?;
        timing.trace_end()?;
        // Not a finally. An escaping provider/start/boot/dump/postInit/trace failure
        // retains the original partial array/registrations and leaves this false.
        lock(&self.fields).services_started = true;
        Ok(())
    }

    /// Original ACTION_LOCKED_BOOT_COMPLETED receiver body. The actual receiver
    /// supplies its own same-object unregister call; we do not invent a lease.
    pub fn on_locked_boot_completed(&self, unregister_this_receiver:
        impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        if self.boot_cache()?.is_boot_complete() { return Ok(()); }
        unregister_this_receiver()?;
        self.boot_cache()?.set_boot_complete()?;
        if lock(&self.fields).services_started {
            let count = self.service_count()?;
            for index in 0..count {
                Self::notify_boot_completed(&self.service(index)?)?;
            }
        }
        Ok(())
    }

    pub fn services_started(&self) -> bool { lock(&self.fields).services_started }

    /// Original Application override has no super call here. The component
    /// lookup is evaluated only when mServicesStarted is true, and precedes
    /// reading the live service-array length.
    pub fn on_configuration_changed(&self,
        configuration: &native_configuration_client::Configuration,
        configuration_controller: impl FnOnce() -> Result<Arc<dyn ConfigurationController>,
            CallbackFailure>) -> Result<(), CallbackFailure> {
        if !self.services_started() { return Ok(()); }
        let controller = configuration_controller()?;
        if native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
            native_trace_client::trace_begin(TRACE_TAG_APP, Some(&format!(
                "{}.onConfigurationChanged()", controller.class_simple_name())));
        }
        controller.on_configuration_changed(configuration)?;
        native_trace_client::trace_end(TRACE_TAG_APP);
        let count = self.service_count()?;
        for index in 0..count {
            // The original loop is not a snapshot: a callback can replace the
            // Application's array. Preserve the separate null, class and call reads.
            if self.nullable_service(index)?.is_some() {
                if native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
                    let service = self.service(index)?;
                    native_trace_client::trace_begin(TRACE_TAG_APP, Some(&format!(
                        "{}.onConfigurationChanged()", service.object.class_identity().simple_name)));
                }
                self.service(index)?.object.on_configuration_changed(configuration)?;
                native_trace_client::trace_end(TRACE_TAG_APP);
            }
        }
        Ok(())
    }

    /// Original getServices returns the same nullable array, not copied
    /// startable values. Its elements remain the original live fields.
    pub fn services(&self) -> Option<Arc<Mutex<Vec<Option<Startable>>>>> {
        self.service_array()
    }

    fn time_initialization(&self, class_name: &str, metrics_prefix: &str,
        timing: &TimingsTraceLog, init: impl FnOnce() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let started = native_system_time_client::current_time_millis();
        timing.trace_begin(Some(&format!("{metrics_prefix} {class_name}").encode_utf16().collect::<Vec<_>>()))?;
        init()?;
        timing.trace_end()?;
        let elapsed = native_system_time_client::current_time_millis().wrapping_sub(started);
        if elapsed > 1000 {
            warn(&format!("Initialization of {class_name} took {elapsed} ms"))?;
        }
        Ok(())
    }

    fn start_startable(class_name: &str, provider: &Provider)
        -> Result<Startable, CallbackFailure> {
        if native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
            native_trace_client::trace_begin(TRACE_TAG_APP, Some(&format!(
                "Provider<{class_name}>.get()")));
        }
        let startable = provider()?;
        native_trace_client::trace_end(TRACE_TAG_APP);
        Self::start_actual(startable)
    }

    fn start_additional_startable(class_name: &str, provider: &Provider)
        -> Result<Startable, CallbackFailure> {
        if native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
            native_trace_client::trace_begin(TRACE_TAG_APP,
                Some(&format!("{class_name}.newInstance()")));
        }
        let constructed = provider();
        // The original reflection wrapper's finally runs even if construction
        // fails; native class factories do not classify arbitrary CF by strings.
        native_trace_client::trace_end(TRACE_TAG_APP);
        Self::start_actual(constructed?)
    }

    fn start_actual(startable: Startable) -> Result<Startable, CallbackFailure> {
        if native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
            native_trace_client::trace_begin(TRACE_TAG_APP, Some(&format!("{}.start()",
                startable.object.class_identity().simple_name)));
        }
        startable.object.start()?;
        native_trace_client::trace_end(TRACE_TAG_APP);
        Ok(startable)
    }

    fn notify_boot_completed(startable: &Startable) -> Result<(), CallbackFailure> {
        if native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
            native_trace_client::trace_begin(TRACE_TAG_APP, Some(&format!(
                "{}.onBootCompleted()", startable.object.class_identity().simple_name)));
        }
        startable.object.on_boot_completed()?;
        native_trace_client::trace_end(TRACE_TAG_APP);
        Ok(())
    }

    fn service_count(&self) -> Result<usize, CallbackFailure> {
        let array = self.service_array()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = lock(&array).len();
        Ok(count)
    }
    fn service(&self, index: usize) -> Result<Startable, CallbackFailure> {
        self.nullable_service(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn nullable_service(&self, index: usize) -> Result<Option<Startable>, CallbackFailure> {
        let array = self.service_array()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (count, value) = {
            let values = lock(&array);
            (values.len(), values.get(index).cloned())
        };
        value.ok_or_else(|| index_error(index, count))
    }
    fn service_array(&self) -> Option<Arc<Mutex<Vec<Option<Startable>>>>> {
        lock(&self.fields).services.clone()
    }
    fn assign(array: Option<Arc<Mutex<Vec<Option<Startable>>>>>, index: usize,
        service: Startable) -> Result<(), CallbackFailure> {
        // Null/bounds checks occur after the RHS, as for the original Java
        // simple array assignment. The source root also covers rejected values.
        let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let retired = {
            let mut values = lock(&array);
            let count = values.len();
            if let Some(slot) = values.get_mut(index) {
                Ok(slot.replace(service))
            } else { Err(count) }
        };
        match retired {
            Ok(retired) => { drop(retired); Ok(()) },
            Err(count) => Err(index_error(index, count)),
        }
    }
}
fn index_error(index: usize, length: usize) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!(
        "length={length}; index={index}").encode_utf16().collect::<Vec<_>>()))
}
fn verbose(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::verbose_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
fn warn(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::warning_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
