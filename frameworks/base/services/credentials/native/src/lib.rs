// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 CredentialManager owner state and Native Binder transport.

#![allow(missing_docs)]

mod authority;
mod binder_service;
mod scheduler;
mod system_server;

pub use authority::*;
pub use binder_service::{CredentialUiConsumer, ProviderConnectCallback, ProviderEndpointResolver};
pub use scheduler::CredentialScheduler;
pub use system_server::{
    CredentialLifecycleRegistration, CredentialPackageLifecycleObserver,
    CredentialPackageLifecycleSource, CredentialSettingsLifecycleObserver,
    CredentialSettingsLifecycleSource, CredentialUserLifecycleObserver,
    CredentialUserLifecycleSource, NativeCredentialPackageLifecycleAdapter,
    NativeCredentialSettingsLifecycleAdapter, NativeCredentialSystemServerComposition,
    NativeCredentialSystemServerDependencies, NativeCredentialUnpublishedBinders,
    NativeCredentialUserLifecycleAdapter,
};

pub const CREDENTIAL_SERVICE_NAME: &str = "credential";
