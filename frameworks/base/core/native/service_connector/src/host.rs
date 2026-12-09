// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/infra/ServiceConnector.java
// Copyright (C) 2019 The Android Open Source Project

//! Host projection for the original ServiceConnector's public contract.

#[path = "../../android_future/src/main_handler.rs"]
mod native_android_future;
#[path = "lib.rs"]
pub mod native_service_connector;

#[cfg(test)]
mod tests;
