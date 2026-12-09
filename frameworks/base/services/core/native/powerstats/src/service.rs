// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerStatsService owner state, LocalService queries and its SystemService lifecycle.
#![allow(missing_docs)]
pub mod proto;
pub mod storage;
pub mod logger;
pub mod timer;
pub mod pull;
pub mod battery;
pub mod lifecycle;
pub(crate) mod queries;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_handler_runtime::{Handler, HandlerThread};
use self::queries::ServiceState;
use self::queries::{Channel, PowerStatsInternal, Query, Result};
use std::{
    ffi::CStr,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

const TAG: &str = "PowerStatsService";
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Construction does not acquire the HAL or start a HandlerThread.
pub struct PowerStatsService {
    state: Arc<ServiceState>,
    local: Mutex<Option<Arc<PowerStatsInternal>>>,
    data_storage_path: Mutex<Option<PathBuf>>,
    logger: Mutex<Option<(HandlerThread, Arc<logger::PowerStatsLogger>)>>,
    battery: Mutex<Option<battery::BatteryTrigger>>,
    timer: Mutex<Option<timer::TimerTrigger>>,
    puller: Mutex<Option<Arc<pull::StatsPullAtomCallback>>>,
}
impl Default for PowerStatsService {
    fn default() -> Self {
        Self::new()
    }
}
impl PowerStatsService {
    pub fn new() -> Self {
        Self {
            state: Arc::new(ServiceState::default()),
            local: Mutex::new(None),
            data_storage_path: Mutex::new(None),
            logger: Mutex::new(None),
            battery: Mutex::new(None),
            timer: Mutex::new(None),
            puller: Mutex::new(None),
        }
    }
    /// Only onStart's LocalService construction/assignment. `lifecycle` publishes this exact
    /// retained value only when the HAL reports initialized; the Binder is published separately
    /// even when this returns `None`.
    pub fn prepare_local_service(&self) -> Result<Option<Arc<PowerStatsInternal>>> {
        let Some(local) = PowerStatsInternal::new(&self.state)? else { return Ok(None); };
        *lock(&self.local) = Some(local);
        Ok(lock(&self.local).clone())
    }
    /// Complete original onSystemServicesReady body, invoked by `lifecycle` at phase 500.
    pub fn prepare_stats_puller(&self, context: native_framework::native_context_impl::NativeApplicationContext) -> Result<()> {
        let local = lock(&self.local).clone();
        let puller = pull::StatsPullAtomCallback::new(context, local)?;
        // Original assignment occurs only after the constructor and both registrations return.
        *lock(&self.puller) = Some(puller);
        Ok(())
    }
    /// Original onBootCompleted's Logger construction/assignment, before BatteryTrigger and
    /// TimerTrigger. The caller supplies Environment's actual user-0 system-DE directory.
    fn prepare_logger(&self, system_de_directory: &Path)
        -> Result<Option<Arc<logger::PowerStatsLogger>>> {
        let hal = self.state.get_hal()?;
        if !hal.is_initialized() {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                "Failed to start PowerStatsService loggers");
            return Ok(None);
        }
        let path = system_de_directory.join("powerstats");
        // Preserve mDataStoragePath assignment before logger construction. A constructor failure
        // leaves this path and any earlier owner fields intact, exactly as the Java assignment.
        *lock(&self.data_storage_path) = Some(path);
        let path = lock(&self.data_storage_path)
            .as_ref()
            .expect("PowerStats mDataStoragePath assigned before logger construction")
            .clone();
        let (thread, handler) = self.state.create_handler()?;
        let logger = Arc::new(logger::PowerStatsLogger::new(handler, &path,
            ("log.powerstats.meter.0", "meterCache"),
            ("log.powerstats.model.0", "modelCache"),
            ("log.powerstats.residency.0", "residencyCache"), hal)?);
        *lock(&self.logger) = Some((thread, logger.clone()));
        Ok(Some(logger))
    }
    /// The last construction/assignment of onBootCompleted. Call only after successful
    /// BatteryTrigger construction, with the Logger returned above and Context's existing
    /// main Handler.
    fn prepare_timer_trigger(&self, main_handler: &Handler,
        logger: Arc<logger::PowerStatsLogger>) -> Result<()> {
        let trigger = timer::TimerTrigger::new(main_handler, logger, true)?;
        *lock(&self.timer) = Some(trigger);
        Ok(())
    }

    /// Original phase-1000 order: Logger, BatteryTrigger, then TimerTrigger.  The ActivityThread
    /// is the actual system Context receiver route; it is deliberately not replaced by a host
    /// callback or a synthesized battery level.
    pub(in crate::power_stats_service) fn prepare_boot_completed(
        &self,
        system_de_directory: &Path,
        activity_thread: &NativeSystemActivityThread,
        main_handler: &Handler,
    ) -> Result<()> {
        let Some(logger) = self.prepare_logger(system_de_directory)? else {
            return Ok(());
        };
        self.prepare_battery_trigger(activity_thread, logger.clone())?;
        self.prepare_timer_trigger(main_handler, logger)
    }

    fn prepare_battery_trigger(
        &self,
        activity_thread: &NativeSystemActivityThread,
        logger: Arc<logger::PowerStatsLogger>,
    ) -> Result<()> {
        let trigger = battery::BatteryTrigger::new(activity_thread, logger, true)?;
        let previous = lock(&self.battery).replace(trigger);
        // A repeated phase is not part of the normal SystemService sequence, but do not hold the
        // owner mutex while an old NativeRegisteredReceiver performs its real unregister path.
        drop(previous);
        Ok(())
    }

    /// Releases the one registered BatteryTrigger receiver if the system-service owner is torn
    /// down. This does not stop Logger/Timer work during normal system_server lifetime.
    pub(in crate::power_stats_service) fn release(&self) -> Result<()> {
        let trigger = lock(&self.battery).take();
        if let Some(mut trigger) = trigger {
            trigger.release()?;
        }
        Ok(())
    }

    /// BinderService.dump after `DumpUtils.checkDumpPermission`.  The service is intentionally
    /// still published before a HAL exists; a pre-phase1000 dump only emits the original error.
    pub(in crate::power_stats_service) fn dump(&self, file: &File, args: &[&CStr]) -> Result<()> {
        let logger = lock(&self.logger)
            .as_ref()
            .map(|(_, logger)| Arc::clone(logger));
        let Some(logger) = logger else {
            native_framework::native_log_output::error(
                native_framework::native_log_output::SYSTEM,
                TAG,
                "PowerStats HAL is not initialized.  No data available.",
            );
            return Ok(());
        };

        if args.first().map_or(false, |argument| argument.to_bytes() == b"--proto") {
            if args.len() < 2 {
                // Java indexes args[1] here and throws. Returning a failed Binder dump keeps the
                // malformed invocation visible instead of treating it as an empty-data request.
                return Err(Box::new(MissingProtoDumpKind));
            }
            let mut output = file;
            match args[1].to_bytes() {
                b"model" => logger.write_model_data_to_writer(&mut output),
                b"meter" => logger.write_meter_data_to_writer(&mut output),
                b"residency" => logger.write_residency_data_to_writer(&mut output),
                _ => Ok(()),
            }
        } else if args.is_empty() {
            self.dump_available_metadata(file)
        } else {
            Ok(())
        }
    }

    fn dump_available_metadata(&self, file: &File) -> Result<()> {
        let mut output = file;
        writeln!(output, "PowerStatsService dumpsys: available PowerEntities")?;
        if let Some(entities) = self.state.get_hal()?.get_power_entity_info()? {
            for entity in entities {
                writeln!(
                    output,
                    "PowerEntityId: {}, PowerEntityName: {}",
                    entity.id, entity.name
                )?;
                if let Some(states) = entity.states {
                    for state in states {
                        writeln!(output, "  StateId: {}, StateName: {}", state.id, state.name)?;
                    }
                }
            }
        }

        writeln!(output, "PowerStatsService dumpsys: available Channels")?;
        if let Some(channels) = self.state.get_hal()?.get_energy_meter_info()? {
            for channel in channels {
                writeln!(
                    output,
                    "ChannelId: {}, ChannelName: {}, ChannelSubsystem: {}",
                    channel.id, channel.name, channel.subsystem
                )?;
            }
        }

        writeln!(output, "PowerStatsService dumpsys: available EnergyConsumers")?;
        if let Some(consumers) = self.state.get_hal()?.get_energy_consumer_info()? {
            for consumer in consumers {
                writeln!(
                    output,
                    "EnergyConsumerId: {}, Ordinal: {}, Type: {}, Name: {}",
                    consumer.id, consumer.ordinal, consumer.r#type.0, consumer.name
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
struct MissingProtoDumpKind;

impl std::fmt::Display for MissingProtoDumpKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PowerStats --proto requires model, meter, or residency")
    }
}

impl std::error::Error for MissingProtoDumpKind {}
