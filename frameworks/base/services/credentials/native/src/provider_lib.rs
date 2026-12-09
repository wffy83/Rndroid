// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native CredentialProviderService main-Looper adapter.

#![allow(missing_docs)]

pub mod provider_service;
mod scheduler;

pub use scheduler::CredentialScheduler;
