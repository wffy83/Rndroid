// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FirstScreenBroadcast's same active-session map, not a session
//! authority or an APP substitute for PackageInstaller's verified bulk read.
use super::data::item_info_ref::ItemInfoRef;
use crate::pm::install_session_helper::SessionMap;
use native_handler_runtime::CallbackFailure;
use std::{collections::{HashMap, HashSet}, sync::Arc};

pub struct FirstScreenBroadcast {
    sessions: Arc<SessionMap>,
}
impl FirstScreenBroadcast {
    pub fn new(sessions: Arc<SessionMap>) -> Self { Self { sessions } }
    pub fn send_broadcasts(&self, _items: &[ItemInfoRef]) -> Result<(), CallbackFailure> {
        // This read is unconditional, even for the actual empty verified map.
        let user = native_process_priority_client::my_user_handle();
        let mut groups: HashMap<Vec<u16>, HashSet<Option<Vec<u16>>>> = HashMap::new();
        for info in self.sessions.values() {
            if user != info.user() { continue; }
            let installer = info.installer_package_name()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let packages = groups.entry(installer).or_default();
            packages.insert(info.app_package_name()?);
        }
        // No installer entries is the original empty forEach, reached only
        // after the real bulk/verification and this original grouping loop.
        if groups.is_empty() { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "FirstScreenBroadcast nonempty installer/PendingIntent path is not paired")))
    }
}
