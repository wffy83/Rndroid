// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManagerService.mBootPhase: one field owned by this AMS, shared with its Lifecycle.
use std::sync::{atomic::{AtomicBool, AtomicI32, Ordering}, Arc};

/// Original AMS phase state, initially Java's default integer zero. This does not represent
/// successful completion of every phase callback: Lifecycle writes it before invoking them.
#[derive(Clone, Default)]
pub struct ActivityManagerBootPhase(Arc<AtomicI32>);
impl ActivityManagerBootPhase {
    /// Original Lifecycle.onBootPhase assignment, without adding the AMS global monitor.
    pub fn record(&self, phase: i32) { self.0.store(phase, Ordering::Relaxed); }
    /// Reads the original owner field for Native integration, not an acceptance predicate.
    pub fn get(&self) -> i32 { self.0.load(Ordering::Relaxed) }
}

/// AMS's two original volatile fields, shared by systemReady/ensureBootCompleted and the
/// already-published ActivityManagerInternal LocalService. This is not a readiness proxy.
#[derive(Clone, Default)]
pub struct ActivityManagerBootFlags(Arc<BootFlags>);

#[derive(Default)]
struct BootFlags {
    system_ready: AtomicBool,
    booting: AtomicBool,
    booted: AtomicBool,
}

impl ActivityManagerBootFlags {
    /// Original LocalService.isSystemReady reads mSystemReady, not a phase outcome.
    pub fn is_system_ready(&self) -> bool { self.0.system_ready.load(Ordering::SeqCst) }
    /// Assigned after controllersReady under the original AMS monitor; tail failure does not
    /// roll back this write.
    pub fn set_system_ready(&self, value: bool) { self.0.system_ready.store(value, Ordering::SeqCst); }
    /// Original `mBooting` volatile read.
    pub fn is_booting(&self) -> bool { self.0.booting.load(Ordering::SeqCst) }
    /// Original `mBooted` volatile read.
    pub fn is_booted(&self) -> bool { self.0.booted.load(Ordering::SeqCst) }
    /// Original `mBooting` volatile write at its AMS control-flow point.
    pub fn set_booting(&self, value: bool) { self.0.booting.store(value, Ordering::SeqCst); }
    /// Original `mBooted` volatile write at its AMS control-flow point.
    pub fn set_booted(&self, value: bool) { self.0.booted.store(value, Ordering::SeqCst); }
}
