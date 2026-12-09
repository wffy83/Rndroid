// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! References generated from the same built framework-res and ContactsProvider
//! R sources, not APP-side copies of resource values or default configuration.
pub(crate) mod framework {
    include!(concat!(
        env!("OUT_DIR"),
        "/native_contacts_framework_resource_ids.rs"
    ));
}
pub(crate) mod app {
    include!(concat!(
        env!("OUT_DIR"),
        "/native_contacts_app_resource_ids.rs"
    ));
}
