// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/location/injector/Injector.java
// Copyright (C) 2020 The Android Open Source Project

//! Selected ActivityManagerService.Injector fields, retaining the original LocalServices owner.
use native_framework::native_network_management_client::NetworkManagementInternal;
use std::sync::Mutex;

/// The original AMS Injector's nullable mNmi. It is assigned by the first successful
/// ensureHasNetworkManagementInternal lookup and is never a copied network-rule cache.
#[derive(Default)]
pub struct ActivityManagerInjector {
    network_management: Mutex<Option<NetworkManagementInternal>>,
}

impl ActivityManagerInjector {
    /// Original synchronous query. Before NMS publishes its LocalService, Java returns false
    /// and repeats the lookup on the next call; after publication it reuses that same service.
    pub fn is_network_restricted_for_uid(&self, uid: i32) -> bool {
        let manager = {
            let mut field = self.network_management.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.is_none() { *field = NetworkManagementInternal::get(); }
            field.clone()
        };
        manager.map_or(false, |manager| manager.is_network_restricted_for_uid(uid))
    }
}
