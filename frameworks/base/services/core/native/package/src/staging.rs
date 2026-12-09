// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow staged-APEX query values consumed by PackageManagerNative.
//!
//! The session graph and `install_sessions.xml` parser belong exclusively to PackageInstaller.
//! Package receives a fresh projection from the live owner for every query and never restores,
//! caches, replaces, or precomputes PackageInstaller state.

/// The apexd query parameters projected by PackageInstaller for one ready staged root.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApexSessionQuery {
    /// Root PackageInstaller session ID.
    pub session_id: i32,
    /// Immediate APEX child IDs for a multi-package session.
    pub child_session_ids: Vec<i32>,
}
