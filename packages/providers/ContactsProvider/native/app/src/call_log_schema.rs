// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CallLogDatabaseHelper.OpenHelper's original schema and upgrade sequence.
//! The real shared SQLite helper owns opening, version transactions and recovery.
use native_sqlite_runtime_client::{Database, DatabaseError};

fn execute(database: &Database, sql: &str) -> Result<(), DatabaseError> {
    database.exec_sql(&sql.encode_utf16().collect::<Vec<_>>(), &[])
}

// Keep the v8 rebuild schema separate from onCreate: later additions must not
// silently change the old schema that the original migration copies into.
const COMMON_CALL_COLUMNS: &[(&str, &str)] = &[
    ("_id", " INTEGER PRIMARY KEY AUTOINCREMENT"),
    ("number", " TEXT"),
    ("presentation", " INTEGER NOT NULL DEFAULT 1"),
    ("post_dial_digits", " TEXT NOT NULL DEFAULT ''"),
    ("via_number", " TEXT NOT NULL DEFAULT ''"),
    ("date", " INTEGER"),
    ("duration", " INTEGER"),
    ("data_usage", " INTEGER"),
    ("type", " INTEGER"),
    ("features", " INTEGER NOT NULL DEFAULT 0"),
    ("subscription_component_name", " TEXT"),
    ("subscription_id", " TEXT"),
    ("phone_account_address", " TEXT"),
    ("phone_account_hidden", " INTEGER NOT NULL DEFAULT 0"),
    ("sub_id", " INTEGER DEFAULT -1"),
    ("new", " INTEGER"),
    ("name", " TEXT"),
    ("numbertype", " INTEGER"),
    ("numberlabel", " TEXT"),
    ("countryiso", " TEXT"),
    ("voicemail_uri", " TEXT"),
    ("is_read", " INTEGER"),
    ("geocoded_location", " TEXT"),
    ("lookup_uri", " TEXT"),
    ("matched_number", " TEXT"),
    ("normalized_number", " TEXT"),
    ("photo_id", " INTEGER NOT NULL DEFAULT 0"),
    ("photo_uri", " TEXT"),
    ("formatted_number", " TEXT"),
    ("add_for_all_users", " INTEGER NOT NULL DEFAULT 1"),
    ("last_modified", " INTEGER DEFAULT 0"),
    ("call_screening_component_name", " TEXT"),
    ("call_screening_app_name", " TEXT"),
    ("block_reason", " INTEGER NOT NULL DEFAULT 0"),
];
const NEW_CALL_COLUMNS: &[(&str, &str)] = &[
    ("missed_reason", " INTEGER NOT NULL DEFAULT 0"),
    ("priority", " INTEGER NOT NULL DEFAULT 0"),
    ("subject", " TEXT"),
    ("location", " TEXT"),
    ("composer_photo_uri", " TEXT"),
    (
        "is_call_log_phone_account_migration_pending",
        " INTEGER NOT NULL DEFAULT 0",
    ),
];
const VOICEMAIL_COLUMNS: &[(&str, &str)] = &[
    ("_data", " TEXT"),
    ("has_content", " INTEGER"),
    ("mime_type", " TEXT"),
    ("source_data", " TEXT"),
    ("source_package", " TEXT"),
    ("transcription", " TEXT"),
    ("transcription_state", " INTEGER NOT NULL DEFAULT 0"),
    ("state", " INTEGER"),
    ("dirty", " INTEGER NOT NULL DEFAULT 0"),
    ("deleted", " INTEGER NOT NULL DEFAULT 0"),
    ("backed_up", " INTEGER NOT NULL DEFAULT 0"),
    ("restored", " INTEGER NOT NULL DEFAULT 0"),
    ("archived", " INTEGER NOT NULL DEFAULT 0"),
    ("is_omtp_voicemail", " INTEGER NOT NULL DEFAULT 0"),
];

fn calls_schema(version_eight: bool) -> String {
    let columns = COMMON_CALL_COLUMNS
        .iter()
        .chain(if version_eight {
            [].iter()
        } else {
            NEW_CALL_COLUMNS.iter()
        })
        .chain(VOICEMAIL_COLUMNS.iter());
    let mut sql = String::from("CREATE TABLE calls (");
    let mut delimiter = "";
    for (name, declaration) in columns {
        sql.push_str(delimiter);
        sql.push_str(name);
        sql.push_str(declaration);
        delimiter = ",";
    }
    sql.push_str(");");
    sql
}

pub(crate) fn create(database: &Database) -> Result<(), DatabaseError> {
    super::property_utils::create_properties_table(database)?;
    execute(database, &calls_schema(false))?;
    execute(
        database,
        concat!(
            "CREATE TABLE voicemail_status (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "source_package TEXT NOT NULL,",
            "phone_account_component_name TEXT,",
            "phone_account_id TEXT,",
            "settings_uri TEXT,",
            "voicemail_access_uri TEXT,",
            "configuration_state INTEGER,",
            "data_channel_state INTEGER,",
            "notification_channel_state INTEGER,",
            "quota_occupied INTEGER DEFAULT -1,",
            "quota_total INTEGER DEFAULT -1,",
            "source_type TEXT);"
        ),
    )
}

/// The v11 closure is the SAME helper's original migration utility: mark all
/// telephony handles pending, then migrateIccIdToSubId, in that order.
pub(crate) fn upgrade(
    database: &Database,
    old_version: i32,
    migrate_version_eleven: impl FnOnce(&Database) -> Result<(), DatabaseError>,
) -> Result<(), DatabaseError> {
    if old_version < 2 {
        execute(
            database,
            "ALTER TABLE calls ADD via_number TEXT NOT NULL DEFAULT ''",
        )?;
    }
    if old_version < 3 {
        execute(
            database,
            "ALTER TABLE voicemail_status ADD source_type TEXT",
        )?;
    }
    if old_version < 4 {
        for sql in [
            "ALTER TABLE calls ADD backed_up INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE calls ADD restored INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE calls ADD archived INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE calls ADD is_omtp_voicemail INTEGER NOT NULL DEFAULT 0",
        ] {
            execute(database, sql)?;
        }
    }
    if old_version < 5 {
        execute(
            database,
            "ALTER TABLE calls ADD transcription_state INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if old_version < 6 {
        execute(
            database,
            "ALTER TABLE calls ADD call_screening_component_name TEXT",
        )?;
        execute(
            database,
            "ALTER TABLE calls ADD call_screening_app_name TEXT",
        )?;
        execute(
            database,
            "ALTER TABLE calls ADD block_reason INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if old_version < 7 {
        for sql in [
            "ALTER TABLE calls ADD call_id_package_name TEXT NULL",
            "ALTER TABLE calls ADD call_id_app_name TEXT NULL",
            "ALTER TABLE calls ADD call_id_name TEXT NULL",
            "ALTER TABLE calls ADD call_id_description TEXT NULL",
            "ALTER TABLE calls ADD call_id_details TEXT NULL",
            "ALTER TABLE calls ADD call_id_nuisance_confidence INTEGER NULL",
        ] {
            execute(database, sql)?;
        }
    }
    if old_version < 8 {
        database.begin_transaction()?;
        let copied = (|| {
            execute(database, "ALTER TABLE calls RENAME TO calls_old")?;
            execute(database, &calls_schema(true))?;
            let columns = COMMON_CALL_COLUMNS
                .iter()
                .chain(VOICEMAIL_COLUMNS.iter())
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join(", ");
            execute(
                database,
                &format!("INSERT INTO calls ({columns}) SELECT {columns} FROM calls_old"),
            )?;
            execute(database, "DROP TABLE calls_old")?;
            database.set_transaction_successful()
        })();
        // Explicit Java finally: endTransaction's failure supersedes the body.
        database.end_transaction()?;
        copied?;
    }
    if old_version < 9 {
        execute(
            database,
            "ALTER TABLE calls ADD missed_reason INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if old_version < 10 {
        execute(
            database,
            "ALTER TABLE calls ADD priority INTEGER NOT NULL DEFAULT 0",
        )?;
        execute(database, "ALTER TABLE calls ADD subject TEXT")?;
        execute(database, "ALTER TABLE calls ADD location TEXT")?;
        execute(database, "ALTER TABLE calls ADD composer_photo_uri TEXT")?;
    }
    if old_version < 11 {
        execute(database, "ALTER TABLE calls ADD is_call_log_phone_account_migration_pending INTEGER NOT NULL DEFAULT 0")?;
        migrate_version_eleven(database)?;
    }
    Ok(())
}
