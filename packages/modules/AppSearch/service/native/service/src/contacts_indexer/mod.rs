// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContactsIndexer AppSearch clients and the same single executor/session.
//! Manager/Module startup and the asynchronous diagnostic prefix keep the same
//! owner. Background persistence/CP2/indexing are explicitly still unfinished.
mod appsearch_helper;
mod config;
mod executor;
mod manager;
mod schemas;
pub(crate) mod startup;
mod update_stats;
pub use appsearch_helper::AppSearchHelper;
pub use config::ContactsIndexerConfig;
pub use executor::SingleThreadExecutor;
pub use manager::{
    ContactsIndexerLocalService, ContactsIndexerManagerService, ContactsLocalRegister,
};
pub use update_stats::ContactsUpdateStats;
