// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless declarations for the original shared Framework SQLite owners.

#[cfg(not(native_framework_libcore))]
extern crate self as native_sqlite_runtime_client;
#[cfg(not(native_framework_libcore))]
extern crate native_sqlite_query_builder_abi;

/// Original process SQLiteGlobal release through the public Database API.
pub fn release_memory()->i32{
    extern "C"{fn native_sqlite_database_release_memory()->i32;}
    unsafe{native_sqlite_database_release_memory()}
}
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::bind_abi;
#[cfg(not(native_framework_libcore))]
mod bind_abi;
mod bind_client;
pub use bind_client::BindValue;
mod connection_client;
pub use connection_client::{PrimaryConnection, WalMode};
mod pool_client;
pub use pool_client::{ConnectionPool, ConnectionLease};
mod window_client;
pub use window_client::CursorWindow;
#[cfg(native_framework_libcore)]
use crate::native_sqlite_runtime::database_abi;
#[cfg(not(native_framework_libcore))]
mod database_abi;
mod database_client;
mod transaction_client;
pub use transaction_client::{TransactionCallbacks, TransactionListener};
mod statement_client;
pub use statement_client::Statement;
mod configuration_client;
pub use database_client::{Database, Cursor, InsertValue};
pub use native_sqlite_error_class::DatabaseExceptionClass;
mod error_client;
pub use error_client::DatabaseError;
#[cfg(not(native_framework_libcore))]
mod helper_abi;
mod helper_client;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
mod query_builder_client;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub use query_builder_client::QueryBuilder;
pub use helper_client::{OpenHelper, OpenHelperCallbacks, OpenParams, OpenParamsBuilder};
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
mod insert_helper_client;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub use insert_helper_client::InsertHelper;
