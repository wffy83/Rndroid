// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's two original RequestInfoPerUidCounter instances. The first default
//! NRI and each later listener choose one through the same Context permission check.

use binder::Status;
use native_context_sdk::{Context as NativeApplicationContext};
use native_monitor_client::Monitor;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";
const TOO_MANY_REQUESTS: i32 = 1;

/// Original synchronized PerUidCounter with a fixed maximum and no hidden UID exemption.
pub struct RequestInfoPerUidCounter {
    maximum: i32,
    monitor: Monitor,
    counts: Mutex<HashMap<i32, i32>>,
}

impl RequestInfoPerUidCounter {
    fn new(maximum: i32) -> Self {
        assert!(maximum > 0, "Maximum counter value must be positive");
        Self {
            maximum,
            monitor: Monitor::new(),
            counts: Mutex::new(HashMap::new()),
        }
    }

    /// The original subclass converts overflow into ServiceSpecificException(TOO_MANY_REQUESTS).
    pub fn increment_count_or_throw(&self, uid: i32) -> binder::Result<()> {
        let _monitor = self.monitor.enter();
        let mut counts = self
            .counts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let next = i64::from(*counts.get(&uid).unwrap_or(&0)) + 1;
        if next > i64::from(self.maximum) {
            return Err(Status::new_service_specific_error_str(
                TOO_MANY_REQUESTS,
                Some(&format!("Uid {uid} exceeded its allotted requests limit")),
            ));
        }
        counts.insert(uid, next as i32);
        Ok(())
    }

    /// Decrements or reports underflow; a failure during the original WTF escapes unchanged.
    pub fn decrement_count(&self, uid: i32) -> Result<(), native_log_wtf::LogPrintFailure> {
        let _monitor = self.monitor.enter();
        let mut counts = self
            .counts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let next = counts.get(&uid).copied().unwrap_or(0) - 1;
        match next.cmp(&0) {
            std::cmp::Ordering::Less => {
                drop(counts);
                native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "ConnectivityService",
                    &format!("Exception when decrement per uid request count: BUG: too small count {next} for UID {uid}"))?;
            },
            std::cmp::Ordering::Equal => { counts.remove(&uid); },
            std::cmp::Ordering::Greater => { counts.insert(uid, next); },
        }
        Ok(())
    }
}

/// `mNetworkRequestCounter` max 99 and `mSystemNetworkRequestCounter` max 249, preserving
/// the constructor's original `MAX_* - 1` workaround.
pub struct RequestCounterPair {
    normal: Arc<RequestInfoPerUidCounter>,
    system: Arc<RequestInfoPerUidCounter>,
}

impl Default for RequestCounterPair {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestCounterPair {
    /// Creates the two separate counters before constructing the first default request.
    pub fn new() -> Self {
        Self {
            normal: Arc::new(RequestInfoPerUidCounter::new(99)),
            system: Arc::new(RequestInfoPerUidCounter::new(249)),
        }
    }

    /// QosCallbackTracker receives the same ordinary counter object, not a new counter or
    /// `getRequestCounter` permission-selected system counter.
    pub fn ordinary_counter(&self) -> Arc<RequestInfoPerUidCounter> {
        self.normal.clone()
    }

    /// Original `getRequestCounter(nri)`: explicit PID/UID permission, not a hard-coded
    /// `uid < FIRST_APPLICATION_UID` branch. No Binder identity clear occurs here.
    pub fn for_caller(
        &self,
        context: &NativeApplicationContext,
        pid: i32,
        uid: i32,
    ) -> binder::Result<Arc<RequestInfoPerUidCounter>> {
        if context.check_permission(Some(MAINLINE_NETWORK_STACK), pid, uid)
            .map_err(native_context_sdk::Error::into_status)? == 0 {
            Ok(self.system.clone())
        } else {
            Ok(self.normal.clone())
        }
    }
}
