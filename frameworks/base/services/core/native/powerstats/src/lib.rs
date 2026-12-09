// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerStatsHALWrapper, its AIDL/HIDL factory and the original shared VintfHalCache.
//!
//! Queries use the reference product's existing AIDL HAL. PowerStatsService lifecycle and its
//! LocalService live in the sibling service crate; this module neither publishes a substitute
//! service nor owns BatteryService's broadcast producer.
#![allow(missing_docs)]

mod hidl;
mod wrapper;
pub use hidl::PowerStatsHal10Wrapper;
pub use wrapper::{get_power_stats_hal_impl, PowerStatsHal};

use binder::Strong;
use native_framework::native_binder_death::{is_remote_aidl_exception_status, BinderDeathRecipient};
use std::sync::{Arc, Mutex, MutexGuard};

use android_hardware_power_stats::aidl::android::hardware::power::stats::IPowerStats::IPowerStats;
pub use android_hardware_power_stats::aidl::android::hardware::power::stats::{
    Channel::Channel, EnergyConsumer::EnergyConsumer, EnergyConsumerResult::EnergyConsumerResult,
    EnergyConsumerAttribution::EnergyConsumerAttribution,
    EnergyMeasurement::EnergyMeasurement, State::State, StateResidency::StateResidency,
    StateResidencyResult::StateResidencyResult,
};

/// In-process HAL adapter result. Original HIDL JNI conversion can leave states null when
/// state metadata is absent or fails; a generated nonnullable Vec must not turn it into empty.
/// This projection changes neither the hardware AIDL schema nor its authority.
#[derive(Debug)]
pub struct PowerEntity {
    pub id: i32,
    pub name: String,
    pub states: Option<Vec<State>>,
}

const HAL_NAME: &str = "android.hardware.power.stats.IPowerStats/default";
const TAG: &str = "PowerStatsHALWrapper";

// Preserve shared Binder death errors as their original typed/raw cause, too. Converting an
// unrecognized status through the NDK StatusCode enum would erase it before callers can act.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

// Original class-static supplier, shared by every HAL20 wrapper in this owner image. There is
// no separate Binder/service cache in BatteryStats, the logger or the StatsManager callback.
static VINTF_POWER_STATS: Mutex<Option<Arc<VintfHalCache>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct VintfHalCache {
    instance: Mutex<Option<Strong<dyn IPowerStats>>>,
    recipient: BinderDeathRecipient,
}

impl VintfHalCache {
    fn new() -> Arc<Self> {
        Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let weak = weak.clone();
            Self {
                instance: Mutex::new(None),
                recipient: BinderDeathRecipient::new(move |_| {
                    if let Some(cache) = weak.upgrade() {
                        let mut instance = lock(&cache.instance);
                        native_framework::native_log_output::warning(
                            native_framework::native_log_output::SYSTEM,
                            TAG,
                            "PowerStats HAL died",
                        );
                        *instance = None;
                    }
                    Ok(())
                }),
            }
        })
    }

    fn get(&self) -> Result<Option<Strong<dyn IPowerStats>>> {
        // Original synchronized get covers the lookup, assignment and linkToDeath. A death
        // callback cannot clear a freshly assigned proxy before that interval ends.
        let mut instance = lock(&self.instance);
        if instance.is_none() {
            // waitForDeclaredService checks the real manifest and waits for a declared HAL;
            // it is not a getService probe followed by an owner-local empty-data fallback.
            if !native_framework::native_framework_service_manager::is_declared(HAL_NAME)? {
                return Ok(None);
            }
            if let Some(binder) = binder::wait_for_service(HAL_NAME) {
                let service = binder.clone().into_interface::<dyn IPowerStats>()?;
                *instance = Some(service);
                if let Err(error) = self.recipient.link(&binder) {
                    if error.is_remote_failure() {
                        // The original code retains mInstance even if death registration fails.
                        native_framework::native_log_output::error(
                            native_framework::native_log_output::SYSTEM,
                            TAG,
                            "Unable to register DeathRecipient for PowerStats HAL",
                        );
                    } else {
                        // Preserve the local error instead of converting it to a remote catch.
                        return Err(error.into());
                    }
                }
            }
        }
        Ok(instance.clone())
    }
}

/// Original AIDL HAL20 wrapper, not the getPowerStatsHalImpl AIDL/HIDL selection factory.
pub struct PowerStatsHal20Wrapper;

impl PowerStatsHal20Wrapper {
    pub fn new() -> Result<Self> {
        let cache = VintfHalCache::new();
        *lock(&VINTF_POWER_STATS) = None;
        if cache.get()?.is_some() {
            *lock(&VINTF_POWER_STATS) = Some(cache);
        }
        Ok(Self)
    }

    pub fn is_initialized(&self) -> bool {
        lock(&VINTF_POWER_STATS).is_some()
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&dyn IPowerStats) -> binder::Result<T>,
        warning: &str,
    ) -> Result<Option<T>> {
        let Some(cache) = lock(&VINTF_POWER_STATS).clone() else { return Ok(None); };
        let result: Result<T> = match cache.get() {
            Ok(Some(service)) => operation(&*service).map_err(Into::into),
            // A selected supplier returning null is dereferenced by AOSP; it is not another
            // supported empty-HAL branch and must not silently complete a caller's query.
            Ok(None) => Err(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PowerStats HAL supplier returned null"),
            )
            .into()),
            Err(error) => Err(error),
        };
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error)
                if error
                    .downcast_ref::<binder::Status>()
                    .map_or(false, is_remote_aidl_exception_status) =>
            {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM,
                    TAG,
                    &format!("{warning}: {error}"),
                );
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub fn get_power_entity_info(&self) -> Result<Option<Vec<PowerEntity>>> {
        self.call(
            |hal| hal.getPowerEntityInfo(),
            "Failed to get power entity info",
        )
        .map(|entities| {
            entities.map(|entities| {
                entities
                    .into_iter()
                    .map(|entity| PowerEntity {
                        id: entity.id,
                        name: entity.name,
                        states: Some(entity.states),
                    })
                    .collect()
            })
        })
    }
    pub fn get_state_residency(&self, ids: &[i32]) -> Result<Option<Vec<StateResidencyResult>>> {
        self.call(
            |hal| hal.getStateResidency(ids),
            "Failed to get state residency",
        )
    }
    pub fn get_energy_consumer_info(&self) -> Result<Option<Vec<EnergyConsumer>>> {
        self.call(
            |hal| hal.getEnergyConsumerInfo(),
            "Failed to get energy consumer info",
        )
    }
    pub fn get_energy_consumed(&self, ids: &[i32]) -> Result<Option<Vec<EnergyConsumerResult>>> {
        self.call(
            |hal| hal.getEnergyConsumed(ids),
            "Failed to get energy consumer results",
        )
    }
    pub fn get_energy_meter_info(&self) -> Result<Option<Vec<Channel>>> {
        self.call(
            |hal| hal.getEnergyMeterInfo(),
            "Failed to get energy meter info",
        )
    }
    pub fn read_energy_meter(&self, ids: &[i32]) -> Result<Option<Vec<EnergyMeasurement>>> {
        self.call(
            |hal| hal.readEnergyMeter(ids),
            "Failed to get energy measurements",
        )
    }
}
