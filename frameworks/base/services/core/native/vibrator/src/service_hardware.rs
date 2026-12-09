// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VibratorManagerService's original mCapabilities/mVibratorIds/mVibrators fields and their
//! construction/reset/retry loops. This is only a Rust grouping of fields in the SAME service
//! owner, not a HAL cache, service, readiness state or alternate manager.
use crate::vibrator_controller::{Result, VibratorController};
use crate::native_vibrator_controller_wrapper::Listener;
use crate::native_vibrator_manager_wrapper::NativeWrapper;
use native_framework::native_vibrator_info::VibratorInfo;
use std::{collections::BTreeMap, sync::Arc};

/// Constructed at the original position AFTER VibrationThread.start; the enclosing service
/// retains these fields. No boot entry, Binder publication or thread is supplied by this slice.
pub struct HardwareFields {
    capabilities: i64,
    vibrator_ids: Vec<i32>,
    vibrators: BTreeMap<i32, Arc<VibratorController>>,
}
impl HardwareFields {
    /// Reads the original manager once, then constructs every controller in raw HAL ID order.
    /// The enclosing service must assign the result BEFORE reset, preserving partial service
    /// state if a later reset/registration fails. This is not a substitute service constructor.
    ///
    /// # Safety
    /// manager is the service's actual initialized NativeWrapper. Each retain_listener call
    /// transfers a new owned reference to the SAME original VibrationCompleteListener, with
    /// the NativeWrapper callback/thread/release contracts; it must not manufacture a callback
    /// success stub. The Service constructor supplies that same listener; real boot/HAL
    /// callback verification and complete playback hooks remain pending.
    pub unsafe fn load<F>(manager: &NativeWrapper, mut retain_listener: F) -> Self
    where F: FnMut() -> Listener {
        let capabilities = manager.capabilities();
        // Only this original Java null branch normalizes an unsuccessful HAL ID read to [].
        // The NativeWrapper itself still preserves its nullable result and original HAL logs.
        let vibrator_ids = manager.vibrator_ids().unwrap_or_default();
        let mut vibrators = BTreeMap::new();
        for &id in &vibrator_ids {
            let controller = Arc::new(VibratorController::new(manager, id, retain_listener()));
            // Original SparseArray.put replaces equal keys, but mVibratorIds is NOT deduplicated.
            // Each supplied ID still runs the full original controller constructor.
            vibrators.insert(id, controller);
        }
        Self { capabilities, vibrator_ids, vibrators }
    }

    /// Original constructor reset AFTER storing the above fields: manager first, then the
    /// SparseArray's ascending signed-key order (not HAL ID order). Errors stop the same loop;
    /// this method never drops/replaces the service's already-constructed fields on failure.
    pub fn reset(&self, manager: &NativeWrapper) -> Result<()> {
        manager.cancel_synced();
        for controller in self.vibrators.values() { controller.reset()?; }
        Ok(())
    }

    /// Only systemReady's original first loop. Settings/Input/listener registration and the
    /// original service-ready finally remain with the real service, not this collection.
    pub fn reload_info_if_needed(&self) {
        for controller in self.vibrators.values() { controller.reload_info_if_needed(); }
    }

    /// Original immutable per-service manager capability result.
    pub fn capabilities(&self) -> i64 { self.capabilities }
    /// Original getVibratorIds returns a COPY, preserving raw HAL order and duplicate IDs.
    pub fn vibrator_ids(&self) -> Vec<i32> { self.vibrator_ids.clone() }
    /// Original getVibratorInfo snapshots the controller's info BEFORE entering the service
    /// monitor. read_service_ready must read the enclosing service's actual mServiceReady under
    /// its existing mLock; no separate readiness field/lock is introduced here. It is not called
    /// for an unknown ID. A failed pre-ready read returns null; post-ready retains partial info.
    pub fn vibrator_info<F>(&self, id: i32, read_service_ready: F) -> Option<Arc<VibratorInfo>>
    where F: FnOnce() -> bool {
        let controller = self.vibrators.get(&id)?;
        let info = controller.vibrator_info();
        if read_service_ready() { return Some(info); }
        controller.info_load_successful().then_some(info)
    }
    /// Original nullable SparseArray lookup; Binder permission checks belong to the service.
    pub fn controller(&self, id: i32) -> Option<&Arc<VibratorController>> { self.vibrators.get(&id) }
}
