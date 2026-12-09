// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 BpfNetMaps.ensureInitialized: original Java map setup followed by mature C++
//! TrafficController.native_init(false). The C++ singleton retains opened maps on failure so
//! a later constructor retry observes the same partial initialization boundary.
use binder::SpIBinder;
use native_context_sdk::{Context as NativeApplicationContext};
use std::fmt;
use std::io;

extern "C" {
    fn native_connectivity_bpf_net_maps_init(
        start_sk_destroy_listener: bool,
        stage: *mut i32,
    ) -> i32;
    fn native_connectivity_bpf_change_uid_metered(uid: i32, allowlist: bool, add: bool) -> i32;
    fn native_connectivity_bpf_set_uid_rule(chain: i32, uid: i32, rule: i32) -> i32;
    fn native_connectivity_bpf_set_child_chain(chain: i32, enable: bool) -> i32;
    fn native_connectivity_bpf_replace_uid_chain(
        chain: i32,
        uids: *const i32,
        length: usize,
        context: *mut std::ffi::c_void,
        report_missing: unsafe extern "C" fn(*mut std::ffi::c_void) -> bool,
    ) -> i32;
    fn native_connectivity_bpf_swap_active_stats_map(stage: *mut i32) -> i32;
    fn native_connectivity_bpf_is_sk_destroy_listener_running() -> bool;
    fn native_connectivity_bpf_set_net_perm_for_uids(
        permission: i32, uids: *const i32, length: usize, context: *mut std::ffi::c_void,
        report_failure: unsafe extern "C" fn(*mut std::ffi::c_void, i32, i32),
    );
    fn native_connectivity_bpf_map_info_counts(
        cookie: *mut i32, owner: *mut i32, permission: *mut i32,
    ) -> i32;
}

/// Original ServiceSpecificException errno from the one pinned BPF map owner.
#[derive(Debug)]
pub struct BpfRuleError(i32);
impl fmt::Display for BpfRuleError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "{}", io::Error::from_raw_os_error(self.0))
    }
}
impl std::error::Error for BpfRuleError {}

/// replaceUidChain catches map failures, but not a failure of the nested Log.wtf operation.
#[derive(Debug)]
pub enum BpfReplaceError {
    /// Original caught map operation failure.
    Map(BpfRuleError),
    /// Original shared Log/RuntimeInit failure; must escape the map-error catch.
    Logging(Box<native_log_wtf::LogPrintFailure>),
}
impl fmt::Display for BpfReplaceError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Map(error) => error.fmt(output), Self::Logging(error) => error.fmt(output) }
    }
}
impl std::error::Error for BpfReplaceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Map(error) => Some(error), Self::Logging(error) => Some(error) }
    }
}

/// Original ServiceSpecificException from the Java-map active-stats selector or its RCU sync.
#[derive(Debug)]
pub struct BpfStatsMapError {
    stage: i32,
    errno: i32,
}
impl BpfStatsMapError {
    /// The errno carried by the original ServiceSpecificException.
    pub fn errno(&self) -> i32 {
        self.errno
    }
    /// Whether failure occurred reading, writing, or synchronizing the selector.
    pub fn stage(&self) -> i32 {
        self.stage
    }
}
impl fmt::Display for BpfStatsMapError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let operation = if self.stage == 3 {
            "synchronizeKernelRCU failed"
        } else {
            "Failed to swap active stats map"
        };
        write!(
            output,
            "{operation}: {}",
            io::Error::from_raw_os_error(self.errno)
        )
    }
}
impl std::error::Error for BpfStatsMapError {}

fn result(status: i32) -> Result<(), BpfRuleError> {
    if status == 0 {
        Ok(())
    } else {
        Err(BpfRuleError(-status))
    }
}

/// Preserves both the original failing operation and its underlying errno cause.
#[derive(Debug)]
pub struct BpfInitializationError {
    stage: i32,
    cause: io::Error,
}

impl BpfInitializationError {
    /// Java setup operation that failed before `native_init` reached success.
    pub fn stage(&self) -> i32 {
        self.stage
    }
}

impl fmt::Display for BpfInitializationError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let operation = match self.stage {
            1 => "open configuration map",
            2 => "initialize uid rules configuration",
            3 => "initialize current stats configuration",
            4 => "open uid owner map",
            5 => "initialize uid owner map",
            6 => "open uid permission map",
            7 => "open cookie tag map",
            8 => "TrafficController.native_init",
            _ => "BpfNetMaps.ensureInitialized",
        };
        write!(output, "{operation}: {}", self.cause)
    }
}

impl std::error::Error for BpfInitializationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

/// On API 34, `SdkLevel.isAtLeastU()` makes sEnableJavaBpfMap true; the original call is
/// `native_init(false)` after the four pinned maps and two configuration entries are ready.
pub fn ensure_initialized_api_34() -> Result<(), BpfInitializationError> {
    let mut stage = 0;
    let status = unsafe { native_connectivity_bpf_net_maps_init(false, &mut stage) };
    if status == 0 {
        Ok(())
    } else {
        Err(BpfInitializationError {
            stage,
            cause: io::Error::from_raw_os_error(-status),
        })
    }
}

/// The original BpfNetMaps instance passed to ConnectivityService and PermissionMonitor.
/// Pinned maps and TrafficController remain in the one mature native bridge, not copied here.
#[allow(dead_code)] // Consumers are wired during the ConnectivityService constructor batch.
pub struct BpfNetMaps {
    context: NativeApplicationContext,
    netd: Option<SpIBinder>,
}

impl BpfNetMaps {
    /// API 34 constructor calls static synchronized ensureInitialized before storing mNetd.
    pub fn new(
        context: NativeApplicationContext,
        netd: Option<SpIBinder>,
    ) -> Result<Self, BpfInitializationError> {
        ensure_initialized_api_34()?;
        Ok(Self { context, netd })
    }

    /// Original `addNiceApp`/`removeNiceApp` and naughty-list operations against sUidOwnerMap.
    pub fn change_uid_metered(
        &self,
        uid: i32,
        allowlist: bool,
        add: bool,
    ) -> Result<(), BpfRuleError> {
        result(unsafe { native_connectivity_bpf_change_uid_metered(uid, allowlist, add) })
    }
    /// Original `setUidRule`, with UID-owner-map mutation under its existing shared lock.
    pub fn set_uid_rule(&self, chain: i32, uid: i32, rule: i32) -> Result<(), BpfRuleError> {
        result(unsafe { native_connectivity_bpf_set_uid_rule(chain, uid, rule) })
    }
    /// Original `setChildChain`, independent of the UID-owner-map monitor.
    pub fn set_child_chain(&self, chain: i32, enabled: bool) -> Result<(), BpfRuleError> {
        result(unsafe { native_connectivity_bpf_set_child_chain(chain, enabled) })
    }
    /// Original `replaceUidChain` map iteration and membership mutation. The Java caller logs
    /// and swallows a map I/O failure after validating the chain, so this retains that result.
    pub fn replace_uid_chain(&self, chain: i32, uids: &[i32]) -> Result<(), BpfReplaceError> {
        unsafe extern "C" fn report_missing(context: *mut std::ffi::c_void) -> bool {
            match native_log_wtf::wtf_message(native_log_wtf::MAIN, "BpfNetMaps",
                "sUidOwnerMap entry was deleted while holding a lock") {
                Ok(_) => true,
                Err(error) => {
                    *context.cast::<Option<native_log_wtf::LogPrintFailure>>() = Some(error);
                    false
                },
            }
        }
        let mut failure: Option<native_log_wtf::LogPrintFailure> = None;
        let status = unsafe { native_connectivity_bpf_replace_uid_chain(chain, uids.as_ptr(),
            uids.len(), (&mut failure as *mut Option<native_log_wtf::LogPrintFailure>).cast(),
            report_missing) };
        if let Some(error) = failure { return Err(BpfReplaceError::Logging(Box::new(error))); }
        result(status).map_err(BpfReplaceError::Map)
    }

    /// API-34 Java-map branch of swapActiveStatsMap: selector read/write under its own
    /// monitor, then RCU synchronization outside it. A write remains applied on RCU failure.
    pub fn swap_active_stats_map(&self) -> Result<(), BpfStatsMapError> {
        let mut stage = 0;
        let status = unsafe { native_connectivity_bpf_swap_active_stats_map(&mut stage) };
        if status == 0 {
            Ok(())
        } else {
            Err(BpfStatsMapError {
                stage,
                errno: -status,
            })
        }
    }

    /// Original `!sEnableJavaBpfMap` from this same initialized BpfNetMaps owner.
    pub fn is_sk_destroy_listener_running(&self) -> bool {
        unsafe { native_connectivity_bpf_is_sk_destroy_listener_running() }
    }

    /// API-34 Java-map branch: retain each caught map errno's Log.e and continue with the
    /// remaining UIDs. INTERNET and UNINSTALLED remove entries; all other masks write U8.
    pub fn set_net_perm_for_uids(&self, permission: i32, uids: &[i32]) {
        unsafe extern "C" fn report_failure(context: *mut std::ffi::c_void, uid: i32, errno: i32) {
            let permission = *context.cast::<i32>();
            let reason = io::Error::from_raw_os_error(errno);
            let message = if permission == -1 || permission == 4 {
                format!("Failed to remove uid {uid} from permission map: {reason}")
            } else {
                format!("Failed to set permission {permission} to uid {uid}: {reason}")
            };
            native_log_output::error(native_log_output::MAIN, "BpfNetMaps", &message);
        }
        unsafe {
            native_connectivity_bpf_set_net_perm_for_uids(permission, uids.as_ptr(), uids.len(),
                (&permission as *const i32).cast_mut().cast(), report_failure);
        }
    }

    /// Original statsd getMapSize order: cookie-tag, UID-owner, UID-permission. The C++ owner
    /// deduplicates keys against iteration restarts on concurrent deletion.
    pub fn map_info_counts(&self) -> Result<(i32, i32, i32), BpfRuleError> {
        let (mut cookie, mut owner, mut permission) = (0, 0, 0);
        result(unsafe { native_connectivity_bpf_map_info_counts(
            &mut cookie, &mut owner, &mut permission) })?;
        Ok((cookie, owner, permission))
    }
}
