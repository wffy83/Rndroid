// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! Original ShortcutInfo value API owner at the NativeSDK boundary.
//! Service, publisher state and package authority are not implemented or duplicated here.
mod getters;
mod builder;
pub mod object;
pub mod intent;
pub mod appsearch;
pub mod received;
