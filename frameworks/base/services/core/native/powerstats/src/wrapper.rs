// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original getPowerStatsHalImpl selection and IPowerStatsHALWrapper dispatch.
use super::{
    Channel, EnergyConsumer, EnergyConsumerResult, EnergyMeasurement, PowerEntity,
    PowerStatsHal10Wrapper, PowerStatsHal20Wrapper, Result, StateResidencyResult,
};

pub enum PowerStatsHal {
    Aidl(PowerStatsHal20Wrapper),
    Hidl(PowerStatsHal10Wrapper),
}

pub fn get_power_stats_hal_impl() -> Result<PowerStatsHal> {
    // Constructor exceptions propagate; only a normally uninitialized AIDL wrapper selects
    // HIDL. A HAL10 wrapper is returned even when its own nativeInit returns false.
    let aidl = PowerStatsHal20Wrapper::new()?;
    Ok(if aidl.is_initialized() {
        PowerStatsHal::Aidl(aidl)
    } else {
        PowerStatsHal::Hidl(PowerStatsHal10Wrapper::new())
    })
}

impl PowerStatsHal {
    pub fn is_initialized(&self) -> bool {
        match self {
            Self::Aidl(hal) => hal.is_initialized(),
            Self::Hidl(hal) => hal.is_initialized(),
        }
    }
    pub fn get_power_entity_info(&self) -> Result<Option<Vec<PowerEntity>>> {
        match self {
            Self::Aidl(hal) => hal.get_power_entity_info(),
            Self::Hidl(hal) => Ok(hal.get_power_entity_info()),
        }
    }
    pub fn get_state_residency(&self, ids: &[i32]) -> Result<Option<Vec<StateResidencyResult>>> {
        match self {
            Self::Aidl(hal) => hal.get_state_residency(ids),
            Self::Hidl(hal) => Ok(hal.get_state_residency(ids)),
        }
    }
    pub fn get_energy_consumer_info(&self) -> Result<Option<Vec<EnergyConsumer>>> {
        match self {
            Self::Aidl(hal) => hal.get_energy_consumer_info(),
            // The original HAL10 interface does not support modeled energy consumers.
            Self::Hidl(_) => Ok(Some(Vec::new())),
        }
    }
    pub fn get_energy_consumed(&self, ids: &[i32]) -> Result<Option<Vec<EnergyConsumerResult>>> {
        match self {
            Self::Aidl(hal) => hal.get_energy_consumed(ids),
            Self::Hidl(_) => Ok(Some(Vec::new())),
        }
    }
    pub fn get_energy_meter_info(&self) -> Result<Option<Vec<Channel>>> {
        match self {
            Self::Aidl(hal) => hal.get_energy_meter_info(),
            Self::Hidl(hal) => Ok(hal.get_energy_meter_info()),
        }
    }
    pub fn read_energy_meter(&self, ids: &[i32]) -> Result<Option<Vec<EnergyMeasurement>>> {
        match self {
            Self::Aidl(hal) => hal.read_energy_meter(ids),
            Self::Hidl(hal) => Ok(hal.read_energy_meter(ids)),
        }
    }
}
