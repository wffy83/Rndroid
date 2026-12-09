// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayResolutionTracker: one Global listener, no initial enumeration.
use crate::native_display_info::DisplayInfo;
use crate::native_display_manager_client::DisplayListener;
use crate::native_display_manager_global::GlobalReference;
use native_handler_runtime::{CallbackFailure, Handler};
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

pub(in crate::native_interaction_jank_monitor) struct DisplayResolutionTracker {
    manager: Option<GlobalReference>,
    resolutions: Mutex<BTreeMap<i32, i32>>,
}
struct Listener(Arc<DisplayResolutionTracker>);
impl DisplayListener for Listener {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.0.update_display(id)
    }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.0.update_display(id)
    }
    fn on_display_removed(&self, _: i32) -> Result<(), CallbackFailure> {
        // This listener is registered only for ADDED | CHANGED, exactly as the original.
        Ok(())
    }
}
impl DisplayResolutionTracker {
    pub(in crate::native_interaction_jank_monitor) fn new(handler: Option<&Handler>) -> Result<Arc<Self>, CallbackFailure> {
        // getDefault(handler) evaluates the shared Global before the second constructor.
        let manager = crate::native_display_manager_global::global_instance()?;
        let tracker = Arc::new(Self { manager, resolutions: Mutex::new(BTreeMap::new()) });
        let listener = Arc::new(Listener(tracker.clone()));
        tracker.manager.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .register_display_listener(listener, handler, 1 | 4)?;
        // Registration retains the actual listener. There is no RAII unregister or initial
        // display-info query; the original static Global retains this cache for process life.
        Ok(tracker)
    }
    fn update_display(&self, id: i32) -> Result<(), CallbackFailure> {
        // A delivered event re-queries the SAME Global; its earlier callback snapshot is not
        // substituted for the original updateDisplay/getDisplayInfo evaluation point.
        let info = self.manager.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .get_display_info(id)?;
        let Some(info) = info else { return Ok(()); };
        let resolution = resolution(&info);
        self.resolutions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, resolution);
        Ok(())
    }
    #[allow(dead_code)] // Original jank-metrics completion reader is not yet paired.
    pub(in crate::native_interaction_jank_monitor) fn get_resolution(&self, id: i32) -> i32 {
        // Only the Native field borrow is synchronized here; no service or virtual call is
        // made under it. UNKNOWN is the original SparseArray.get(id, UNKNOWN) fallback.
        *self.resolutions.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id).unwrap_or(&0)
    }
}
fn resolution(info: &DisplayInfo) -> i32 {
    let smaller = info.logical_width.min(info.logical_height);
    let larger = info.logical_width.max(info.logical_height);
    if smaller < 720 || larger < 1280 { 1 }
    else if smaller < 1080 || larger < 1920 { 2 }
    else if smaller < 1440 || larger < 2560 { 3 }
    else { 4 }
}
