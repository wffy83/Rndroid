// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityThread mNetworkPolicyLock and mNetworkBlockSeq, not H event state.
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::atomic::{AtomicI64, Ordering};

pub(super) struct NetworkPolicyState {
    monitor: Monitor,
    sequence: AtomicI64,
}

pub(super) enum WaitFailure {
    #[allow(dead_code)] // Real AMS network-wait failure; the positive wait callee remains unpaired.
    Original(binder::Status),
    Unpaired(CallbackFailure),
}

impl NetworkPolicyState {
    pub(super) fn new() -> Self {
        Self { monitor: Monitor::new(), sequence: AtomicI64::new(-1) }
    }

    // Original ApplicationThread.setNetworkBlockSeq runs on its Binder caller, not H.
    pub(super) fn set(&self, sequence: i64) {
        let _monitor = self.monitor.enter();
        self.sequence.store(sequence, Ordering::Relaxed);
    }

    pub(super) fn check_and_block(&self,
        wait: impl FnOnce(i64) -> Result<(), WaitFailure>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let sequence = self.sequence.load(Ordering::Relaxed);
        if sequence == -1 { return Ok(()); }
        match wait(sequence) {
            Ok(()) => {
                self.sequence.store(-1, Ordering::Relaxed);
                Ok(())
            }
            // Java catches only RemoteException; it does not reset the sequence then.
            Err(WaitFailure::Original(status))
                if native_binder_death::is_remote_aidl_exception_status(&status) => Ok(()),
            Err(WaitFailure::Original(status)) =>
                Err(native_binder_death::failure::status_to_callback_failure(status)),
            Err(WaitFailure::Unpaired(failure)) => Err(failure),
        }
    }
}
