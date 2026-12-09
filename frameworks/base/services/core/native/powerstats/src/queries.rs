// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerStatsService's original LocalService, handler queries and shared HAL state.
#![allow(missing_docs)]

#[cfg(native_services_image)]
use crate::native_power_stats_hal;
#[cfg(not(native_services_image))]
#[path = "lib.rs"]
mod native_power_stats_hal;

pub use self::native_power_stats_hal::{
    Channel, EnergyConsumer, EnergyConsumerAttribution, EnergyConsumerResult, EnergyMeasurement,
    PowerEntity, Result, StateResidencyResult,
};
use self::native_power_stats_hal::{get_power_stats_hal_impl, PowerStatsHal};
use native_framework::{
    native_handler_runtime::{
        CallbackFailure, Handler, HandlerError, HandlerThread, MessageOptions, TypedEventDispatcher,
        TypedHandler, THREAD_PRIORITY_DEFAULT,
    },
    native_local_services::{add_typed_service, get_typed_service, DuplicateService},
    CompletableFuture,
};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "PowerStatsService";
const INTERNAL_SERVICE: &str = "android.power.PowerStatsInternal";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub type Query<T> = CompletableFuture<Option<Vec<T>>>;

struct Injector {
    monitor: Monitor,
    hal: Mutex<Option<Arc<PowerStatsHal>>>,
}
impl Injector {
    fn get_hal(&self) -> Result<Arc<PowerStatsHal>> {
        let _guard = self.monitor.enter();
        if let Some(hal) = lock(&self.hal).clone() {
            return Ok(hal);
        }
        let hal = Arc::new(get_power_stats_hal_impl()?);
        *lock(&self.hal) = Some(hal.clone());
        Ok(hal)
    }
}
// LocalService retains its enclosing query state. This state does not hold LocalService,
// avoiding a native Arc cycle without shortening the lifetime of the original enclosing owner.
pub struct ServiceState {
    injector: Injector,
    monitor: Monitor,
    energy_consumers: Mutex<Option<Arc<Vec<EnergyConsumer>>>>,
}
impl Default for ServiceState {
    fn default() -> Self {
        Self {
            injector: Injector { monitor: Monitor::new(), hal: Mutex::new(None) },
            monitor: Monitor::new(),
            energy_consumers: Mutex::new(None),
        }
    }
}

impl ServiceState {
    pub fn get_hal(&self) -> Result<Arc<PowerStatsHal>> {
        self.injector.get_hal()
    }

    pub fn create_handler(&self) -> Result<(HandlerThread, Handler)> {
        let _guard = self.monitor.enter();
        // Original getLooper never assigns mLooper in this tree. The later logger must call
        // this again to get its own original HandlerThread, not borrow LocalService's queue.
        let thread = HandlerThread::start(TAG, THREAD_PRIORITY_DEFAULT)?;
        let queue = thread.looper_queue().ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PowerStatsService getLooper returned null"),
            )
        })?;
        let handler = queue.create_handler(false, false);
        Ok((thread, handler))
    }
    fn get_energy_consumer_info(&self) -> Result<Option<Arc<Vec<EnergyConsumer>>>> {
        let _guard = self.monitor.enter();
        if let Some(value) = lock(&self.energy_consumers).clone() {
            return Ok(Some(value));
        }
        let value = self
            .injector
            .get_hal()?
            .get_energy_consumer_info()?
            .map(Arc::new);
        *lock(&self.energy_consumers) = value.clone();
        Ok(value)
    }
    fn get_energy_consumed(
        &self,
        future: Query<EnergyConsumerResult>,
        ids: Arc<[i32]>,
    ) -> Result<()> {
        let results = self.injector.get_hal()?.get_energy_consumed(&ids)?;
        if let Some(consumers) = self.get_energy_consumer_info()? {
            let expected = if ids.is_empty() {
                consumers.len()
            } else {
                ids.len()
            };
            if results
                .as_ref()
                .map_or(true, |results| results.len() != expected)
            {
                let mut report = String::from("Requested ids:");
                if ids.is_empty() {
                    report.push_str("ALL");
                }
                append_ids(&mut report, ids.iter().copied(), &consumers)?;
                report.push_str(", Received result ids:");
                match &results {
                    None => report.push_str("null"),
                    Some(results) => {
                        append_ids(&mut report, results.iter().map(|r| r.id), &consumers)?
                    }
                }
                native_framework::native_log_wtf::wtf(
                    native_framework::native_log_wtf::SYSTEM,
                    TAG,
                    &format!("Missing result from getEnergyConsumedAsync call. {report}"),
                    None,
                );
            }
        }
        future.complete(results);
        Ok(())
    }
}

#[derive(Debug)]
struct DiagnosticIndexError {
    index: i32,
    length: usize,
}
impl std::fmt::Display for DiagnosticIndexError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "Index {} out of bounds for length {}",
            self.index, self.length
        )
    }
}
impl std::error::Error for DiagnosticIndexError {}
fn append_ids(
    report: &mut String,
    ids: impl Iterator<Item = i32>,
    consumers: &[EnergyConsumer],
) -> Result<()> {
    use std::fmt::Write;
    report.push('[');
    for (i, id) in ids.enumerate() {
        if i != 0 {
            report.push_str(", ");
        }
        // AOSP uses an array index here, not an ID lookup. An invalid index escapes dispatch
        // before future.complete, rather than being converted to an empty result or panic.
        let consumer = consumers.get(id as usize).ok_or(DiagnosticIndexError {
            index: id,
            length: consumers.len(),
        })?;
        write!(
            report,
            "{id}(type:{},ord:{},name:{})",
            consumer.r#type.0, consumer.ordinal, consumer.name
        )
        .expect("writing into String");
    }
    report.push(']');
    Ok(())
}

enum Event {
    Energy(Query<EnergyConsumerResult>, Arc<[i32]>),
    Residency(Query<StateResidencyResult>, Arc<[i32]>),
    Meter(Query<EnergyMeasurement>, Arc<[i32]>),
}
struct Dispatcher(Arc<ServiceState>);
impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, _event: Event) {
        unreachable!("PowerStats uses fallible Handler dispatch");
    }
    fn try_dispatch(&self, event: Event) -> std::result::Result<(), CallbackFailure> {
        let execute = || -> Result<()> {
            match event {
                Event::Energy(future, ids) => self.0.get_energy_consumed(future, ids)?,
                Event::Residency(future, ids) => {
                    future.complete(self.0.injector.get_hal()?.get_state_residency(&ids)?);
                }
                Event::Meter(future, ids) => {
                    future.complete(self.0.injector.get_hal()?.read_energy_meter(&ids)?);
                }
            }
            Ok(())
        };
        execute().map_err(CallbackFailure::from_boxed)
    }
}

/// Original PowerStatsInternal LocalService, not another HAL cache or a Binder service.
pub struct PowerStatsInternal {
    state: Arc<ServiceState>,
    _thread: HandlerThread,
    events: TypedHandler<Event>,
}
impl PowerStatsInternal {
    pub fn new(state: &Arc<ServiceState>) -> Result<Option<Arc<Self>>> {
        if !state.get_hal()?.is_initialized() {
            return Ok(None);
        }
        let (thread, handler) = state.create_handler()?;
        Ok(Some(Arc::new(Self {
            state: state.clone(),
            _thread: thread,
            events: handler.typed(Arc::new(Dispatcher(state.clone()))),
        })))
    }

    pub fn publish(self: Arc<Self>) -> Result<()> {
        match add_typed_service(INTERNAL_SERVICE, self) {
            0 => Ok(()),
            _ => Err(DuplicateService.into()),
        }
    }

    pub fn local_service() -> Option<Arc<Self>> {
        get_typed_service(INTERNAL_SERVICE)
            .map(|owner| owner.downcast().expect("PowerStatsInternal registration"))
    }

    pub fn get_energy_consumer_info(&self) -> Result<Option<Vec<EnergyConsumer>>> {
        self.state.injector.get_hal()?.get_energy_consumer_info()
    }
    pub fn get_power_entity_info(&self) -> Result<Option<Vec<PowerEntity>>> {
        self.state.injector.get_hal()?.get_power_entity_info()
    }
    pub fn get_energy_meter_info(&self) -> Result<Option<Vec<Channel>>> {
        self.state.injector.get_hal()?.get_energy_meter_info()
    }
    fn post(&self, event: Event) {
        match self.events.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => (), // AOSP ignores sendMessage(false).
            // TypedHandler.send uses schedule=1. shared_abi/callbacks.rs only dispatches
            // callbacks (and can return -7) for schedule=3; queue insertion only rejects quit.
            // This is an internal ABI invariant, NOT a catch/conversion of a HAL callback error.
            Err(_) => unreachable!("queued Handler send cannot execute a callback"),
        }
    }
    pub fn get_energy_consumed_async(
        &self,
        ids: Arc<[i32]>,
    ) -> Query<EnergyConsumerResult> {
        let future = Query::new();
        self.post(Event::Energy(future.clone(), ids));
        future
    }
    pub fn get_state_residency_async(
        &self,
        ids: Arc<[i32]>,
    ) -> Query<StateResidencyResult> {
        let future = Query::new();
        self.post(Event::Residency(future.clone(), ids));
        future
    }
    pub fn read_energy_meter_async(&self, ids: Arc<[i32]>) -> Query<EnergyMeasurement> {
        let future = Query::new();
        self.post(Event::Meter(future.clone(), ids));
        future
    }
}
