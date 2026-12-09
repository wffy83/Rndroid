// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/IncidentManager.java
//   Copyright (C) 2016 The Android Open Source Project

//! Framework IIncidentManager.systemRunning over the original incidentd Binder wire.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;

/// Original oneway notification. The caller retains its ambient Binder identity; there is no
/// service/value cache, descriptor-query transaction, reply read or additional worker here.
pub fn system_running(service: &SpIBinder) -> binder::Result<()> {
    // IIncidentManager.aidl: sixth declared method; oneway Proxy ignores transact's bool.
    native_binder_death::proxy::transact_with_descriptor(service,
        &"android.os.IIncidentManager".to_utf16_vec(),
        binder::binder_impl::FIRST_CALL_TRANSACTION + 5,
        binder::binder_impl::FLAG_ONEWAY, false, |_| Ok(()))?;
    Ok(())
}
