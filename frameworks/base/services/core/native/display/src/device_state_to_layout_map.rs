// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original device-state layout owner. Current product path is the verified absent-config
//! branch; a present XML is unfinished and is never treated as a successful empty parse.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{display_device_config::Result, layout::Layout};
use native_framework::native_environment_root::{partition_path, Partition};
use native_file_path_client::{FilePath, OperationError};
use std::{collections::BTreeMap, sync::{Arc, Mutex}};
pub struct DeviceStateToLayoutMap { layouts: BTreeMap<i32, Arc<Mutex<Layout>>> }
impl DeviceStateToLayoutMap {
    pub fn new() -> Result<Self> {
        let vendor = FilePath::new(Some(partition_path(Partition::Vendor)?)).map_err(OperationError::from)?;
        let file = vendor.child(Some(&"etc/displayconfig/display_layout_configuration.xml".to_utf16_vec()))
            .map_err(OperationError::from)?;
        if file.exists().map_err(OperationError::from)? {
            return Err(std::io::Error::new(std::io::ErrorKind::Other,
                "DeviceStateToLayoutMap XML loading is unfinished; existing config cannot use absent-file layout").into());
        }
        let mut layouts = BTreeMap::new();
        layouts.insert(-1, Arc::new(Mutex::new(Layout::new())));
        Ok(Self { layouts })
    }
    pub fn get(&self, state: i32) -> Arc<Mutex<Layout>> {
        self.layouts.get(&state).unwrap_or_else(|| self.layouts.get(&-1).expect("original default layout")).clone()
    }
    pub fn size(&self) -> usize { self.layouts.len() }
}
