// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AIDL fingerprint Provider's concrete session and monitor package.
pub mod hal;
pub mod hal_properties;
pub mod sensor;
pub mod session;
pub mod user_clients;
pub mod cleanup_clients;
pub mod invalidation_client;
pub mod provider;
mod hal_callback;
