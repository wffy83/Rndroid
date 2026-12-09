// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseIconCache.IconDB schema and cache helper, not a model database.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::util::sqlite_cache_helper::{SQLiteCacheHelper, CacheQueryFailure};
use native_application_client::InwardApplicationContext;
use native_database_cursor_client::Cursor;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};

pub const COLUMNS_LOW_RES: [&str; 4] = ["componentName", "label", "icon_color", "flags"];
pub const COLUMNS_HIGH_RES: [&str; 6] = ["componentName", "label", "icon_color", "flags", "icon", "mono_icon"];
pub const INDEX_TITLE: i32 = 1;
pub const INDEX_COLOR: i32 = 2;
pub const INDEX_FLAGS: i32 = 3;
pub const INDEX_ICON: i32 = 4;
pub const INDEX_MONO_ICON: i32 = 5;

pub struct IconDb(SQLiteCacheHelper);
impl IconDb {
    pub fn new(context: InwardApplicationContext, name: Option<&[u16]>, icon_pixel_size: i32)
        -> Result<Self, CallbackFailure> {
        Ok(Self(SQLiteCacheHelper::new(context, name,
            (34_i32 << 16).wrapping_add(icon_pixel_size), "icons", on_create_table)?))
    }
    pub fn query(&self, columns: &[Option<&[u16]>], selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>]) -> Result<Cursor, CacheQueryFailure> {
        self.0.query(columns, selection, arguments)
    }
    pub fn delete(&self, selection: Option<&[u16]>, arguments: &[Option<&[u16]>])
        -> Result<(), CallbackFailure> { self.0.delete(selection, arguments) }
    pub fn insert_or_replace(&self, values: &native_content_values_client::ContentValues)
        -> Result<(), CallbackFailure> { self.0.insert_or_replace(values) }
    pub fn clear(&self) -> Result<(), CallbackFailure> { self.0.clear() }
    pub fn close(&self) -> Result<(), CallbackFailure> { self.0.close() }
}
fn on_create_table(database: &Database) -> Result<(), DatabaseError> {
    database.exec_sql(&concat!("CREATE TABLE IF NOT EXISTS icons (",
        "componentName TEXT NOT NULL, profileId INTEGER NOT NULL, ",
        "lastUpdated INTEGER NOT NULL DEFAULT 0, version INTEGER NOT NULL DEFAULT 0, ",
        "icon BLOB, mono_icon BLOB, icon_color INTEGER NOT NULL DEFAULT 0, ",
        "flags INTEGER NOT NULL DEFAULT 0, label TEXT, system_state TEXT, keywords TEXT, ",
        "PRIMARY KEY (componentName, profileId) );").to_utf16_vec(), &[])
}
