// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Native `com.android.i18n.system.AppSpecializationHooks` owner.

const HIDE_PROP_ICUBINARY_DATA_PATH: i64 = 171_979_766;
const PROP_ICUBINARY_DATA_PATH: &[u8; 35] = b"android.icu.impl.ICUBinary.dataPath";

pub(crate) fn handle_compat_changes_before_binding_application(
    is_change_enabled: fn(i64) -> bool,
) -> Result<(), i32> {
    if is_change_enabled(HIDE_PROP_ICUBINARY_DATA_PATH) {
        let key = PROP_ICUBINARY_DATA_PATH.map(u16::from);
        crate::native_system_property_object::clear_property(&key)?;
    }
    Ok(())
}
