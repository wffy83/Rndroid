// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The six BpfMap fields opened by NetworkStatsService.Dependencies, in constructor order.
//! Every handle enters the original shared BpfMap cache; this owner has no FD cache of its own.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sk_destroy_listener::{CookieTagDelete, CookieDeleteError};
use native_bpf_map_client::BpfMap;
use native_framework::ErrnoException;
use native_log_wtf::LogPrintFailure;
use native_throwable_print_abi::{BorrowedException, Cause};
use std::{error::Error, fmt, sync::Arc};

const TAG: &str = "NetworkStats";
const INTERFACE_MAP_MESSAGE: &str = "Failed to open interface stats map";

/// Original IllegalStateException(message, ErrnoException) from getIfaceStatsMap().
pub struct InterfaceMapFailure {
    cause: ErrnoException,
    throwable: native_handler_runtime::CallbackFailure,
}
// Shared Throwable's immutable cause/trace lease supports concurrent readout and final release.
unsafe impl Send for InterfaceMapFailure {}
unsafe impl Sync for InterfaceMapFailure {}
impl InterfaceMapFailure {
    fn new(cause: ErrnoException) -> Self {
        let message: Vec<u16> = INTERFACE_MAP_MESSAGE.to_utf16_vec();
        let throwable = native_throwable_sdk::illegal_state_message_cause(
            Some(&message), cause.retained_cause());
        Self { cause, throwable }
    }
    /// Borrows the same original exception and errno cause at its actual throw site.
    pub fn with_readout<R>(&self, read: impl FnOnce(BorrowedException) -> R) -> R {
        read(native_throwable_sdk::borrowed_readout(&self.throwable)
            .unwrap_or(BorrowedException::UNAVAILABLE))
    }
    /// Retains the original root before dropping this wrapper's separate errno lease.
    pub fn into_cause(self) -> Cause {
        native_throwable_sdk::retained_cause(&self.throwable)
            .expect("specific constructor retains its original Throwable")
    }
}
impl fmt::Display for InterfaceMapFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "java.lang.IllegalStateException: {INTERFACE_MAP_MESSAGE}")
    }
}
impl fmt::Debug for InterfaceMapFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl Error for InterfaceMapFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> { Some(&self.cause) }
}


/// A caught errno may itself fail while logging; that is not the interface-map exception.
#[derive(Debug)]
pub enum MapOpenError {
    /// The original Log.wtf failed, retaining its complete printing result.
    Logging(Box<LogPrintFailure>),
    /// Original fatal sixth-map failure, with its retained errno cause.
    Interface(Box<InterfaceMapFailure>),
}
impl fmt::Display for MapOpenError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Logging(error) => error.fmt(out), Self::Interface(error) => error.fmt(out) }
    }
}
impl Error for MapOpenError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::Logging(error) => Some(error), Self::Interface(error) => Some(error) }
    }
}

fn nullable_map(path: &str, key_size: usize, value_size: usize, failure: &str)
    -> Result<Option<BpfMap>, MapOpenError> {
    match BpfMap::open(path, 0, key_size, value_size) {
        Ok(map) => Ok(Some(map)),
        Err(error) => {
            // Original overload is Log.wtf(TAG, prefix + e), not wtf(TAG, prefix, e).
            native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG,
                &format!("{failure}: {}", error.into_exception()))
                .map_err(|error| MapOpenError::Logging(Box::new(error)))?;
            Ok(None)
        }
    }
}

/// Original constructor fields, retained by the service and shared with its SkDestroyListener.
pub struct StatsMaps {
    /// S32 UID to U8 counter set; null after the original logged open failure.
    pub uid_counter_set: Option<BpfMap>,
    /// S64 cookie to (S32 UID, U32 tag); this exact instance is captured by the listener.
    pub cookie_tag: Option<Arc<BpfMap>>,
    /// Original 16-byte StatsMapKey to four 64-bit counters, map A.
    pub stats_a: Option<BpfMap>,
    /// Original 16-byte StatsMapKey to four 64-bit counters, map B.
    pub stats_b: Option<BpfMap>,
    /// S32 UID to four 64-bit counters.
    pub app_uid_stats: Option<BpfMap>,
    /// S32 interface index to four 64-bit counters; its open failure aborts construction.
    pub iface_stats: BpfMap,
}
impl StatsMaps {
    /// Call at the original constructor position, after InterfaceMapUpdater.start().
    /// Opening is ordered and partial failures preserve the original process-wide FD cache.
    pub fn open() -> Result<Self, MapOpenError> {
        let uid_counter_set = nullable_map("/sys/fs/bpf/netd_shared/map_netd_uid_counterset_map",
            4, 1, "Cannot open uid counter set map")?;
        let cookie_tag = nullable_map("/sys/fs/bpf/netd_shared/map_netd_cookie_tag_map",
            8, 8, "Cannot open cookie tag map")?.map(Arc::new);
        let stats_a = nullable_map("/sys/fs/bpf/netd_shared/map_netd_stats_map_A",
            16, 32, "Cannot open stats map A")?;
        let stats_b = nullable_map("/sys/fs/bpf/netd_shared/map_netd_stats_map_B",
            16, 32, "Cannot open stats map B")?;
        let app_uid_stats = nullable_map("/sys/fs/bpf/netd_shared/map_netd_app_uid_stats_map",
            4, 32, "Cannot open app uid stats map")?;
        let iface_stats = BpfMap::open("/sys/fs/bpf/netd_shared/map_netd_iface_stats_map", 0, 4, 32)
            .map_err(|error| MapOpenError::Interface(Box::new(
                InterfaceMapFailure::new(error.into_exception()))))?;
        Ok(Self { uid_counter_set, cookie_tag, stats_a, stats_b, app_uid_stats, iface_stats })
    }

    /// Supplies the listener with this nullable map, retaining it without retaining the service.
    pub fn cookie_tag_delete(&self) -> Option<CookieTagDelete> {
        self.cookie_tag.as_ref().map(|map| {
            let map = Arc::clone(map);
            Arc::new(move |cookie: u64| {
                map.delete_entry(&cookie.to_ne_bytes()).map(|_deleted| ())
                    .map_err(|error| CookieDeleteError::Errno(error.into_exception()))
            }) as CookieTagDelete
        })
    }
}
