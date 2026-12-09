// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android's accessibility service owners, sharing the AccessibilityManagerService monitor.
mod security_policy;
#[allow(dead_code, reason = "Window queries and actions also serve the pending accessibility service connection")]
mod window_manager;
#[allow(dead_code, reason = "Service-side connection and UiAutomation consumers are being paired")]
pub(crate) mod manager_service;
mod lifecycle;
pub(crate) use lifecycle::{Dependencies, Lifecycle};
