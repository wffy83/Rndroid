// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherSettings.Favorites schema and model IDs.
//! The APP owns its schema; SQLiteDatabase and its engine remain in Framework.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_sqlite_runtime_client::{Database, DatabaseError};

pub const TABLE: &str = "favorites";
pub const HYBRID_HOTSEAT_BACKUP_TABLE: &str = "hotseat_restore_backup";
pub const CONTAINER_DESKTOP: i32 = -100;
pub const CONTAINER_HOTSEAT: i32 = -101;
pub const CONTAINER_ALL_APPS: i32 = -104;
pub const CONTAINER_UNKNOWN: i32 = -1;
pub const ITEM_TYPE_APPLICATION: i32 = 0;
pub const ITEM_TYPE_SHORTCUT: i32 = 1;
pub const ITEM_TYPE_FOLDER: i32 = 2;
pub const ITEM_TYPE_APPWIDGET: i32 = 4;
pub const ITEM_TYPE_CUSTOM_APPWIDGET: i32 = 5;
pub const ITEM_TYPE_DEEP_SHORTCUT: i32 = 6;
pub const ITEM_TYPE_TASK:i32=7;
pub const ITEM_TYPE_APP_PAIR: i32 = 10;
pub const SCHEMA_VERSION: i32 = 32;

/// Original addTableToDb. The caller supplies the real UserCache serial and
/// actual table name; neither user 0 nor a guessed serial is substituted.
pub fn add_table_to_db(db: &Database, profile: i64, optional: bool,
    table: &str) -> Result<(), DatabaseError> {
    let if_not_exists = if optional { " IF NOT EXISTS " } else { "" };
    let sql = format!("CREATE TABLE {if_not_exists}{table} (\
_id INTEGER PRIMARY KEY,\
title TEXT,\
intent TEXT,\
container INTEGER,\
screen INTEGER,\
cellX INTEGER,\
cellY INTEGER,\
spanX INTEGER,\
spanY INTEGER,\
itemType INTEGER,\
appWidgetId INTEGER NOT NULL DEFAULT -1,\
icon BLOB,\
appWidgetProvider TEXT,\
modified INTEGER NOT NULL DEFAULT 0,\
restored INTEGER NOT NULL DEFAULT 0,\
profileId INTEGER DEFAULT {profile},\
rank INTEGER NOT NULL DEFAULT 0,\
options INTEGER NOT NULL DEFAULT 0,\
appWidgetSource INTEGER NOT NULL DEFAULT {CONTAINER_UNKNOWN});");
    db.exec_sql(&sql.to_utf16_vec(), &[])
}
