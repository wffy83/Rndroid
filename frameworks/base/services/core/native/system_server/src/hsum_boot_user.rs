// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HsumBootUserInitializer factory position, after 480 and before 500.
//! The normal phone branch constructs no initializer, observer, or Handler.
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use crate::system_server_resource_ids as ids;

pub(crate) fn create_and_init(context: &NativeApplicationContext) -> Result<(), String> {
    // Java evaluates the Resources argument before entering createInstance's UserManager gate.
    let always_main = context.system_context_boolean(ids::CONFIG_ISMAINUSERPERMANENTADMIN)?;
    let headless = native_framework::native_user_manager::is_headless_system_user_mode()
        .map_err(|error| format!("UserManager actual system-user mode: {error:?}"))?;
    if headless {
        return Err(format!("HsumBootUserInitializer headless constructor/init unfinished (alwaysMain={always_main})"));
    }
    Ok(())
}
