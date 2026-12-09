// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatusBarManagerService's selected constructor, LocalService and biometric/session receiver.
//! Independent StatusBar UI registration is not supplied or replaced by a synthetic bar.
pub mod internal;
#[cfg(target_os = "android")]
pub mod service;
#[cfg(target_os = "android")]
pub mod session_monitor;
#[cfg(target_os = "android")]
pub mod tile_request_tracker;
