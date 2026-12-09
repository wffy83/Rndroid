// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayTransformManager constructor/LocalService and matrix reads. Applying
//! transforms and its SurfaceFlinger transactions remain pending, not moved into DPC.
use super::{Result, lock};
use native_monitor_client::Monitor;
use once_cell::sync::OnceCell;
use native_framework::native_local_services::{self, DuplicateService};
use std::{collections::BTreeMap, sync::{Arc, Mutex}};
static FLINGER: OnceCell<Option<binder::SpIBinder>> = OnceCell::new();
#[allow(dead_code)]
struct DisplayTransformManager {
    color_monitor: Monitor, matrices: Mutex<BTreeMap<i32, [f32; 16]>>,
    temporary: Mutex<[[f32; 16]; 2]>, daltonizer_monitor: Monitor, daltonizer: Mutex<i32>,
}
impl DisplayTransformManager {
    #[allow(dead_code)]
    fn get_matrix(&self, key: i32) -> Option<[f32; 16]> {
        let _guard = self.color_monitor.enter();
        lock(&self.matrices).get(&key).copied()
    }
}

pub(super) fn publish() -> Result<()> {
    // Original static sFlinger is one shared reference, including a null result. Its service
    // lookup is Android behavior; no Java class-loader/init machinery is carried along.
    FLINGER.get_or_try_init(|| native_framework::native_framework_service_manager::get_service("SurfaceFlinger"))?;
    let owner = Arc::new(DisplayTransformManager { color_monitor: Monitor::new(), matrices: Mutex::new(BTreeMap::new()),
        temporary: Mutex::new([[0.0; 16]; 2]), daltonizer_monitor: Monitor::new(), daltonizer: Mutex::new(-1) });
    if native_local_services::add_typed_service("com.android.server.display.color.DisplayTransformManager", owner) != 0 {
        return Err(DuplicateService.into());
    }
    Ok(())
}
