// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DevicePolicyManager.sDpmCaches, in its one Framework process-local owner.
//! This is only DPM's original Config group; cache entries and name disabling
//! remain in the existing shared PropertyInvalidatedCache owner.

#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
use crate::native_array_set::StringSet;
use native_monitor_client::Monitor;
use property_cache::{disable_local, PropertyInvalidatedCache};
use once_cell::sync::Lazy;
use std::sync::Mutex;

const NAME: &str = "DevicePolicyManagerCaches";
const PROPERTY: &str = "cache_key.system_server.device_policy_manager_caches";
const MAX_ENTRIES: usize = 8;

#[derive(Default)]
struct Fields {
    disabled: bool,
    children: Option<StringSet>,
}

struct Config {
    monitor: Monitor,
    fields: Mutex<Fields>,
}

// ContextImpl is folded only into Framework, not separately into system_server.
// Every Context-created DPM view and the DPMS constructor use this same Config.
static DPM_CACHES: Lazy<Config> = Lazy::new(|| Config {
    monitor: Monitor::new(),
    fields: Mutex::new(Fields::default()),
});

fn disable_name(name: &str) {
    // These are original DPM field-initializer names, never external input.
    // The existing PIC API is void; its Rust adapter can reject only a NUL in
    // the internal cache name. Do not invent a Binder/Throwable error here.
    disable_local(name).expect("original DPM cache names contain no NUL");
}

pub(super) fn disable_all_for_current_process() {
    let config = &*DPM_CACHES;
    let _monitor = config.monitor.enter();
    // Config commits mDisabled before disabling its own name or any child.
    super::lock_unpoisoned(&config.fields).disabled = true;
    disable_name(NAME);
    // Keep the original Config monitor, but end the extra storage loan before
    // entering PIC. StringSet retains original ArraySet signed-hash order.
    // The selected PIC entries contain bytes, with no callback during clear.
    let children = super::lock_unpoisoned(&config.fields).children.as_ref()
        .map(|children| children.iter().map(str::to_owned).collect::<Vec<_>>())
        .unwrap_or_default();
    for name in children {
        disable_name(&name);
    }
}

pub(super) fn child(name: &'static str) -> PropertyInvalidatedCache {
    {
        let config = &*DPM_CACHES;
        let _monitor = config.monitor.enter();
        let disabled = {
            let mut fields = super::lock_unpoisoned(&config.fields);
            fields.children.get_or_insert_with(StringSet::new).add(name.to_owned());
            fields.disabled
        };
        // Original Config.child registers (and, if necessary, disables) the
        // child's name before the IpcDataCache constructor can publish it.
        if disabled {
            disable_name(name);
        }
    }
    PropertyInvalidatedCache::new(PROPERTY, name, MAX_ENTRIES)
        .expect("original DPM cache property and names contain no NUL")
}
