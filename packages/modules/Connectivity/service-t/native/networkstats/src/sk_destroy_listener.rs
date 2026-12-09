// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService's Java-side SkDestroyListener alternative to the native BPF listener.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, Handler};
use native_netlink_monitor::{NetlinkMessage, NetlinkMessageHandler, NetlinkMonitor,
    ReaderError, SharedLog};
use native_framework::ErrnoException;
use std::{error::Error, fmt, sync::Arc};

const NETLINK_INET_DIAG: i32 = 4;
const DESTROY_GROUPS: u32 = 0b1111;
const SOCK_RCV_BUF_SIZE: i32 = 512 * 1024;

/// The same nullable NetworkStatsService.mCookieTagMap object, not another BPF open/cache.
/// A non-null closure must retain that map owner directly, never the NetworkStatsService.
pub type CookieTagDelete = Arc<dyn Fn(u64) -> Result<(), CookieDeleteError> + Send + Sync>;

/// Original deleteEntry ErrnoException catch versus an uncaught runtime/dependency failure.
#[derive(Debug)]
pub enum CookieDeleteError {
    /// Kernel/BPF errno caught and logged by SkDestroyListener itself.
    Errno(ErrnoException),
    /// Other producer failure propagates to NetlinkMonitor's per-message exception catch.
    Runtime(CallbackFailure),
}
impl fmt::Display for CookieDeleteError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Errno(original) => fmt::Display::fmt(original, out),
            Self::Runtime(error) => error.fmt(out),
        }
    }
}
impl Error for CookieDeleteError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::Runtime(error) => Some(error), Self::Errno(original) => Some(original) }
    }
}

// Capture at the original nullable IBpfMap invocation, not later in the logging consumer.
fn missing_cookie_tag_map() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(
        Some(&"SkDestroyListener.mCookieTagMap is null".to_utf16_vec()))
}

struct Processor {
    cookie_tag_map: Option<CookieTagDelete>,
    log: SharedLog,
}
impl NetlinkMessageHandler for Processor {
    fn process_netlink_message(&self, message: NetlinkMessage, _when_ms: i64)
        -> Result<(), Box<dyn Error + Send + Sync>> {
        let cookie = match message {
            NetlinkMessage::Other => {
                self.log.error("Received non InetDiagMessage", None)?;
                return Ok(());
            },
            NetlinkMessage::InetDiag { cookie } => cookie,
        };
        let map = self.cookie_tag_map.as_ref().ok_or_else(missing_cookie_tag_map)?;
        match map(cookie) {
            Ok(()) => Ok(()),
            Err(CookieDeleteError::Errno(original)) => {
                // This AOSP call uses SharedLog.e(String), not e(String, Throwable).
                self.log.error(&format!(
                    "Failed to delete CookieTagMap entry for {}: {original}", cookie as i64), None)
            },
            // Preserve the actual thrown object's classification/readout, not a Rust wrapper.
            Err(CookieDeleteError::Runtime(error)) => Err(Box::new(error)),
        }
    }
}

/// The one original listener retained in NetworkStatsService after construction.
pub struct SkDestroyListener { monitor: NetlinkMonitor }
impl SkDestroyListener {
    /// Constructs without opening a socket; NetworkStatsService posts start on this Handler.
    pub fn new(cookie_tag_map: Option<CookieTagDelete>, handler: Handler,
        log: SharedLog) -> Self {
        let processor = Arc::new(Processor { cookie_tag_map,
            log: log.for_sub_component("SkDestroyListener") });
        let monitor = NetlinkMonitor::new(handler, log, "SkDestroyListener", NETLINK_INET_DIAG,
            DESTROY_GROUPS, SOCK_RCV_BUF_SIZE, processor);
        Self { monitor }
    }

    /// Original FdEventsReader.start boolean, called only on mHandler's Looper.
    pub fn start(&self) -> Result<bool, ReaderError> { self.monitor.start() }
    /// Original same-Looper stop/remove/close operation.
    pub fn stop(&self) -> Result<(), ReaderError> { self.monitor.stop() }
    /// Original successful read counter.
    pub fn num_packets_received(&self) -> i64 { self.monitor.num_packets_received() }
}
