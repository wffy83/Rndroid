// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DataLoaderManager owner.
//!
//! Package owns service resolution and D03 ActiveServices owns component binding. This crate
//! retains DataLoaderManager's ID arbitration, HandlerThread ordering, scoped session endpoint,
//! Binder death/status routing, and the narrow application DataLoaderService Binder endpoint.

#![allow(missing_docs)]

mod binder_service;
mod runtime;
mod system_server;

pub use system_server::{
    compose_native_data_loader_manager, DataLoaderComponentName, DataLoaderDiagnostics,
    DataLoaderPackageCaller, DataLoaderPackageResolver, DataLoaderServiceBindRequest,
    DataLoaderServiceBindingCallbacks, DataLoaderServiceBindingEffects,
    NativeDataLoaderManagerSystemServerDependencies,
};

/// `Context.DATA_LOADER_MANAGER_SERVICE`; no Native-only second authority is published.
pub const DATA_LOADER_MANAGER_SERVICE_NAME: &str = "dataloader_manager";
