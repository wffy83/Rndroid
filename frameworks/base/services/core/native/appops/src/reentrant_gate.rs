// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Existing AppOps synchronization regression against the shared Runtime Monitor.

#[cfg(test)]
mod tests {
    use native_monitor_client::Monitor;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn same_thread_reenters_and_other_thread_waits() {
        let gate = Arc::new(Monitor::new());
        let outer = gate.enter();
        let inner = gate.enter();
        let entered = Arc::new(AtomicBool::new(false));
        let thread_gate = gate.clone();
        let thread_entered = entered.clone();
        let waiter = std::thread::spawn(move || {
            let _guard = thread_gate.enter();
            thread_entered.store(true, Ordering::SeqCst);
        });
        std::thread::yield_now();
        assert!(!entered.load(Ordering::SeqCst));
        drop(inner);
        assert!(!entered.load(Ordering::SeqCst));
        drop(outer);
        waiter.join().unwrap();
        assert!(entered.load(Ordering::SeqCst));
    }
}
