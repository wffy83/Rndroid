// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original framework-bluetooth classes within Framework's Native product.
/// Original BluetoothFrameworkInitializer per-process manager field.
#[path = "initializer.rs"]
pub mod native_bluetooth_framework_initializer;
/// Original BluetoothAdapter default-adapter field and query.
#[path = "adapter.rs"]
pub mod native_bluetooth_adapter;
