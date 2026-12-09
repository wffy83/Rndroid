// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppSearchManagerService, FrameworkAppSearchConfig, per-user
//! instances/executors and storage/statistics classes in service-appsearch.jar.
//! This is not another daemon, process registry or shared Framework owner.
mod config;
/// Original ContactsIndexer AppSearch client classes, shared inside service-appsearch.jar.
/// Module/Contacts startup has a diagnostic-only asynchronous prefix; CP2 and
/// background persistence/indexing remain explicitly unfinished, not successful.
pub mod contacts_indexer;
mod denylist;
mod environment;
mod executors;
mod helper;
mod lifecycle_events;
mod manager_service;
mod module;
mod platform_logger;
mod stats_collector;
mod storage_augmenter;
mod user_instance;
mod user_storage;

pub use config::FrameworkAppSearchConfig;
pub use denylist::Denylist;
pub use executors::{shared_executor, ExecutorManager, ExecutorService};
pub use helper::ServiceImplHelper;
pub use lifecycle_events::StorageStatsLookup;
pub use manager_service::AppSearchManagerService;
pub use module::AppSearchModuleLifecycle;
pub use platform_logger::{ApiCallRecord, CallStats, PlatformLogger};
pub use user_instance::{
    AppSearchUserInstance, AppSearchUserInstanceManager, VisibilityCheckerImpl,
};
pub use user_storage::UserStorageInfo;
