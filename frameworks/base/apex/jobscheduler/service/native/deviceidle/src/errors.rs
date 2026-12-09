// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Error transport for DeviceIdle's reached BatteryStats calls. No grant or lifecycle state.
use std::fmt;

/// Retains a Native failure and its original cause through the owner-local call chain.
pub type DeviceIdleError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// IBatteryStats' RemoteException catch is distinct from a failure inside the local service.
/// In particular, permission checking inside BatteryStats is not a remote BatteryStats call.
#[derive(Debug)]
pub enum BatteryStatsCallError {
    /// A RemoteException from the IBatteryStats client call.
    Remote(DeviceIdleError),
    /// Local service, permission or runtime failure; never caught by DeviceIdle as remote.
    Local(DeviceIdleError),
}
impl fmt::Display for BatteryStatsCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Remote(error) | Self::Local(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for BatteryStatsCallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Remote(error) | Self::Local(error) => Some(error.as_ref()),
        }
    }
}

/// Original empty catch(RemoteException): no added diagnostic, rollback or later effects on
/// a local failure. The caller has already applied the original mutations before this point.
pub(in crate::native_device_idle) fn ignore_remote_exception(
    result: Result<(), BatteryStatsCallError>,
) -> Result<(), DeviceIdleError> {
    match result {
        Ok(()) | Err(BatteryStatsCallError::Remote(_)) => Ok(()),
        Err(BatteryStatsCallError::Local(error)) => Err(error),
    }
}
