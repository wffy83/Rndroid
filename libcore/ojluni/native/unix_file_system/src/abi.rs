// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Required directory initialization outcome shared by the File and stream SDKs.

/// Required directory configuration failure, not a Java File.fs class-init outcome.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InitializationError {
    /// Same StaticProperty result code. Zero means no failure.
    pub code: u32,
    /// Original StaticProperty index.
    pub index: u32,
}
