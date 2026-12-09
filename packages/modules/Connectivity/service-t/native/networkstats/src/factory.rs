// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsFactory's persistent BPF accounting snapshots, under its original monitor.
use crate::bpf_reader;
use native_connectivity_bpf_client::{BpfInitializationError, BpfNetMaps};
use native_context_sdk::{Context as NativeApplicationContext};
use native_monitor_client::Monitor;
use native_framework::native_network_stats::value::NetworkStats;
use std::{convert::Infallible, fmt, io, sync::Mutex};

/// Original VPN information snapshot. The current startup array is genuinely empty, not
/// substituted for an active VPN supplied later by NetworkStatsService.noteNetworkStatus.
#[derive(Clone)]
pub struct UnderlyingNetworkInfo {
    /// Original VPN owner.
    pub owner_uid: i32,
    /// Original TUN interface.
    pub interface: Vec<u16>,
    /// Original underlying interface names.
    pub underlying_interfaces: Vec<Vec<u16>>,
}

/// Preserve original I/O errors separately from a Native path not implemented yet.
#[derive(Debug)]
pub enum ReadError {
    /// Original native parser failure or IOException(ServiceSpecificException).
    Io(io::Error),
    /// A real nonempty VPN array requires NetworkStats.migrateTun; never report empty data.
    VpnAccountingUnimplemented,
}
impl fmt::Display for ReadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(out),
            Self::VpnAccountingUnimplemented => out.write_str(
                "NetworkStatsFactory nonempty VPN migrateTun is not implemented"),
        }
    }
}
impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Io(error) => Some(error), _ => None }
    }
}
impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}

struct PersistentData {
    snapshot: NetworkStats,
    adjusted: NetworkStats,
}

/// The original factory instance; maps and active-map authority stay in shared BpfNetMaps.
pub struct NetworkStatsFactory {
    _context: NativeApplicationContext,
    maps: BpfNetMaps,
    monitor: Monitor,
    data: Mutex<PersistentData>,
    underlying: Mutex<Vec<UnderlyingNetworkInfo>>,
}

impl NetworkStatsFactory {
    /// Original API34 constructor initializes BpfNetMaps before the two elapsed-time samples.
    pub fn new(context: NativeApplicationContext) -> Result<Self, BpfInitializationError> {
        let monitor = Monitor::new();
        let maps = BpfNetMaps::new(context.clone(), None)?;
        let data = {
            let _guard = monitor.enter();
            PersistentData {
                snapshot: NetworkStats::new(native_framework::native_system_clock_client::elapsed_realtime()),
                adjusted: NetworkStats::new(native_framework::native_system_clock_client::elapsed_realtime()),
            }
        };
        Ok(Self { _context: context, maps, monitor, data: Mutex::new(data),
            underlying: Mutex::new(Vec::new()) })
    }

    /// Original volatile-array replacement, independent of mPersistentDataLock.
    pub fn update_underlying_network_infos(&self, infos: &[UnderlyingNetworkInfo]) {
        *self.underlying.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = infos.to_vec();
    }

    /// Original interface-level summary read does not acquire the persistent UID-data lock.
    pub fn read_summary_xt(&self) -> io::Result<NetworkStats> {
        bpf_reader::read_summary_xt()
    }

    /// Original readNetworkStatsDetail: swap → inactive-map read/clean → persistent fold →
    /// delta/464xlat/VPN → adjusted fold → defensive copy → caller filter.
    pub fn read_detail(&self, uid: i32, interfaces: Option<&[Option<Vec<u16>>]>, tag: i32)
        -> Result<NetworkStats, ReadError> {
        let _guard = self.monitor.enter();
        let vpn = self.underlying.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let previous = self.data.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).snapshot.clone();
        // Do not hold an extra Rust field lock across the shared map operation. The original
        // persistent monitor remains held, including on I/O failure and partial BPF cleaning.
        self.maps.swap_active_stats_map().map_err(|error|
            io::Error::new(io::ErrorKind::Other, error))?;
        let stats = bpf_reader::read_detail()?;
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        data.snapshot.set_elapsed_realtime(stats.elapsed_realtime());
        data.snapshot.combine_all_values(&stats);
        let mut delta = match data.snapshot.subtract(&previous, |_, _, _, _| Ok::<(), Infallible>(())) {
            Ok(delta) => delta,
            Err(never) => match never {},
        };
        delta.apply_464xlat_adjustments();
        if !vpn.is_empty() {
            return Err(ReadError::VpnAccountingUnimplemented);
        }
        data.adjusted.combine_all_values(&delta);
        let elapsed = data.snapshot.elapsed_realtime();
        data.adjusted.set_elapsed_realtime(elapsed);
        let mut result = data.adjusted.clone();
        result.filter(uid, interfaces, tag);
        Ok(result)
    }

    /// Original UID removal applies to both cumulative snapshots under the same monitor.
    pub fn remove_uids(&self, uids: &[i32]) {
        let _guard = self.monitor.enter();
        let mut data = self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        data.snapshot.remove_uids(uids);
        data.adjusted.remove_uids(uids);
    }
}
