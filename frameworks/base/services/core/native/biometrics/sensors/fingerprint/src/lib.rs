// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.server.biometrics.sensors.fingerprint service components.
//! Concrete providers and HAL sessions remain owned by their original modality.

pub mod authenticator;
pub mod registry;
pub mod aidl;
pub mod utils;
pub mod service;
pub mod service_provider;
mod gesture_availability;
mod user_state;
