// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

//! Original shared SystemConfig inputs for PackageManagerHelper/IdmapManager.
use crate::native_package_service::PackageOverlaySystemConfigSource;

/// Stateless adapter; the original process SystemConfig owns all actor/signature data.
pub struct SystemConfigOverlaySource;

impl PackageOverlaySystemConfigSource for SystemConfigOverlaySource {
    fn overlay_config_signature_package(&self) -> Result<Option<String>, String> {
        Ok(crate::native_system_config::android_system_config().map_err(|e| e.to_string())?
            .overlay_config_signature_package().map(str::to_owned))
    }
    fn named_actor_package(&self, namespace: &str, actor_name: &str)
        -> Result<Option<String>, String> {
        Ok(crate::native_system_config::android_system_config().map_err(|e| e.to_string())?
            .named_actor_package(namespace, actor_name).map(str::to_owned))
    }
}
