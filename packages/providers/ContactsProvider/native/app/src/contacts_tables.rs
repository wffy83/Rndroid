// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsDatabaseHelper's original persistent tables and their creation order.
//! SQLite connections, collations and version transactions remain shared owners.
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};

#[allow(dead_code)] // Retained first-create schema support; current recovered DB is v1604.
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
#[allow(dead_code)]
fn execute(database: &Database, sql: &str) -> Result<(), DatabaseError> {
    database.exec_sql(&units(sql), &[])
}

#[allow(dead_code)]
pub(crate) fn create_core_tables(database: &Database) -> Result<(), DatabaseError> {
    execute(
        database,
        concat!(
            "CREATE TABLE accounts (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "account_name TEXT, account_type TEXT, data_set TEXT, ",
            "sim_slot_index INTEGER, sim_ef_type INTEGER, ",
            "ungrouped_visible INTEGER NOT NULL DEFAULT 0,",
            "should_sync INTEGER NOT NULL DEFAULT 1,",
            "x_is_default INTEGER NOT NULL DEFAULT 0);"
        ),
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE contacts (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "name_raw_contact_id INTEGER REFERENCES raw_contacts(_id),",
            "photo_id INTEGER REFERENCES data(_id),",
            "photo_file_id INTEGER REFERENCES photo_files(_id),",
            "custom_ringtone TEXT,send_to_voicemail INTEGER NOT NULL DEFAULT 0,",
            "x_times_contacted INTEGER NOT NULL DEFAULT 0,x_last_time_contacted INTEGER,",
            "times_contacted INTEGER NOT NULL DEFAULT 0,last_time_contacted INTEGER,",
            "starred INTEGER NOT NULL DEFAULT 0,pinned INTEGER NOT NULL DEFAULT 0,",
            "has_phone_number INTEGER NOT NULL DEFAULT 0,lookup TEXT,",
            "status_update_id INTEGER REFERENCES data(_id),",
            "contact_last_updated_timestamp INTEGER);"
        ),
    )?;
    create_contacts_indexes(database)?;
    create_deleted_contacts(database)?;
    execute(database, concat!("CREATE TABLE raw_contacts (",
        "_id INTEGER PRIMARY KEY AUTOINCREMENT,",
        "account_id INTEGER REFERENCES accounts(_id),",
        "sourceid TEXT,backup_id TEXT,",
        "raw_contact_is_read_only INTEGER NOT NULL DEFAULT 0,",
        "version INTEGER NOT NULL DEFAULT 1,dirty INTEGER NOT NULL DEFAULT 0,",
        "deleted INTEGER NOT NULL DEFAULT 0,metadata_dirty INTEGER NOT NULL DEFAULT 0,",
        "contact_id INTEGER REFERENCES contacts(_id),",
        "aggregation_mode INTEGER NOT NULL DEFAULT 0,aggregation_needed INTEGER NOT NULL DEFAULT 1,",
        "custom_ringtone TEXT,send_to_voicemail INTEGER NOT NULL DEFAULT 0,",
        "x_times_contacted INTEGER NOT NULL DEFAULT 0,x_last_time_contacted INTEGER,",
        "times_contacted INTEGER NOT NULL DEFAULT 0,last_time_contacted INTEGER,",
        "starred INTEGER NOT NULL DEFAULT 0,pinned INTEGER NOT NULL DEFAULT 0,",
        "display_name TEXT,display_name_alt TEXT,display_name_source INTEGER NOT NULL DEFAULT 0,",
        "phonetic_name TEXT,phonetic_name_style TEXT,sort_key TEXT COLLATE PHONEBOOK,",
        "phonebook_label TEXT,phonebook_bucket INTEGER,sort_key_alt TEXT COLLATE PHONEBOOK,",
        "phonebook_label_alt TEXT,phonebook_bucket_alt INTEGER,name_verified INTEGER NOT NULL DEFAULT 0,",
        "sync1 TEXT, sync2 TEXT, sync3 TEXT, sync4 TEXT );"))?;
    execute(
        database,
        "CREATE INDEX raw_contacts_contact_id_index ON raw_contacts (contact_id);",
    )?;
    execute(database, "CREATE INDEX raw_contacts_source_id_account_id_index ON raw_contacts (sourceid, account_id);")?;
    execute(database, "CREATE UNIQUE INDEX IF NOT EXISTS raw_contacts_backup_id_account_id_index ON raw_contacts (backup_id, account_id);")?;
    execute(
        database,
        concat!(
            "CREATE TABLE stream_items (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT, raw_contact_id INTEGER NOT NULL, ",
            "res_package TEXT, icon TEXT, label TEXT, text TEXT, timestamp INTEGER NOT NULL, ",
            "comments TEXT, stream_item_sync1 TEXT, stream_item_sync2 TEXT, stream_item_sync3 TEXT, stream_item_sync4 TEXT, ",
            "FOREIGN KEY(raw_contact_id) REFERENCES raw_contacts(_id));"
        ),
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE stream_item_photos (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT, stream_item_id INTEGER NOT NULL, ",
            "sort_index INTEGER, photo_file_id INTEGER NOT NULL, ",
            "stream_item_photo_sync1 TEXT, stream_item_photo_sync2 TEXT, stream_item_photo_sync3 TEXT, stream_item_photo_sync4 TEXT, ",
            "FOREIGN KEY(stream_item_id) REFERENCES stream_items(_id));"
        ),
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE photo_files (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT, height INTEGER NOT NULL, ",
            "width INTEGER NOT NULL, filesize INTEGER NOT NULL);"
        ),
    )?;
    execute(
        database,
        "CREATE TABLE packages (_id INTEGER PRIMARY KEY AUTOINCREMENT,package TEXT NOT NULL);",
    )?;
    execute(
        database,
        "CREATE TABLE mimetypes (_id INTEGER PRIMARY KEY AUTOINCREMENT,mimetype TEXT NOT NULL);",
    )?;
    execute(
        database,
        "CREATE UNIQUE INDEX mime_type ON mimetypes (mimetype);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE data (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "package_id INTEGER REFERENCES package(_id),",
            "mimetype_id INTEGER REFERENCES mimetype(_id) NOT NULL,",
            "raw_contact_id INTEGER REFERENCES raw_contacts(_id) NOT NULL,hash_id TEXT,",
            "is_read_only INTEGER NOT NULL DEFAULT 0,is_primary INTEGER NOT NULL DEFAULT 0,",
            "is_super_primary INTEGER NOT NULL DEFAULT 0,data_version INTEGER NOT NULL DEFAULT 0,",
            "data1 TEXT,data2 TEXT,data3 TEXT,data4 TEXT,data5 TEXT,",
            "data6 TEXT,data7 TEXT,data8 TEXT,data9 TEXT,data10 TEXT,",
            "data11 TEXT,data12 TEXT,data13 TEXT,data14 TEXT,data15 TEXT,",
            "data_sync1 TEXT, data_sync2 TEXT, data_sync3 TEXT, data_sync4 TEXT, ",
            "carrier_presence INTEGER NOT NULL DEFAULT 0, ",
            "is_preferred_phone_account_migration_pending INTEGER NOT NULL DEFAULT 0, ",
            "preferred_phone_account_component_name TEXT, preferred_phone_account_id TEXT );"
        ),
    )?;
    execute(
        database,
        "CREATE INDEX data_raw_contact_id ON data (raw_contact_id);",
    )?;
    execute(
        database,
        "CREATE INDEX data_mimetype_data1_index ON data (mimetype_id,data1);",
    )?;
    execute(
        database,
        "CREATE INDEX IF NOT EXISTS data_hash_id_index ON data (hash_id);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE phone_lookup (",
            "data_id INTEGER REFERENCES data(_id) NOT NULL,",
            "raw_contact_id INTEGER REFERENCES raw_contacts(_id) NOT NULL,",
            "normalized_number TEXT NOT NULL,min_match TEXT NOT NULL);"
        ),
    )?;
    execute(database, "CREATE INDEX phone_lookup_index ON phone_lookup (normalized_number,raw_contact_id,data_id);")?;
    execute(database, "CREATE INDEX phone_lookup_min_match_index ON phone_lookup (min_match,raw_contact_id,data_id);")?;
    execute(
        database,
        "CREATE INDEX phone_lookup_data_id_min_match_index ON phone_lookup (data_id, min_match);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE name_lookup (",
            "data_id INTEGER REFERENCES data(_id) NOT NULL,",
            "raw_contact_id INTEGER REFERENCES raw_contacts(_id) NOT NULL,",
            "normalized_name TEXT NOT NULL,name_type INTEGER NOT NULL,",
            "PRIMARY KEY (data_id, normalized_name, name_type));"
        ),
    )?;
    execute(
        database,
        "CREATE INDEX name_lookup_raw_contact_id_index ON name_lookup (raw_contact_id);",
    )?;
    execute(
        database,
        "CREATE TABLE nickname_lookup (name TEXT,cluster TEXT);",
    )?;
    execute(
        database,
        "CREATE UNIQUE INDEX nickname_lookup_index ON nickname_lookup (name, cluster);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE groups (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT,package_id INTEGER REFERENCES package(_id),",
            "account_id INTEGER REFERENCES accounts(_id),sourceid TEXT,",
            "version INTEGER NOT NULL DEFAULT 1,dirty INTEGER NOT NULL DEFAULT 0,",
            "title TEXT,title_res INTEGER,notes TEXT,system_id TEXT,",
            "deleted INTEGER NOT NULL DEFAULT 0,group_visible INTEGER NOT NULL DEFAULT 0,",
            "should_sync INTEGER NOT NULL DEFAULT 1,auto_add INTEGER NOT NULL DEFAULT 0,",
            "favorites INTEGER NOT NULL DEFAULT 0,group_is_read_only INTEGER NOT NULL DEFAULT 0,",
            "sync1 TEXT, sync2 TEXT, sync3 TEXT, sync4 TEXT );"
        ),
    )?;
    execute(
        database,
        "CREATE INDEX groups_source_id_account_id_index ON groups (sourceid, account_id);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE IF NOT EXISTS agg_exceptions (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT,type INTEGER NOT NULL, ",
            "raw_contact_id1 INTEGER REFERENCES raw_contacts(_id), ",
            "raw_contact_id2 INTEGER REFERENCES raw_contacts(_id));"
        ),
    )?;
    execute(database, "CREATE UNIQUE INDEX IF NOT EXISTS aggregation_exception_index1 ON agg_exceptions (raw_contact_id1, raw_contact_id2);")?;
    execute(database, "CREATE UNIQUE INDEX IF NOT EXISTS aggregation_exception_index2 ON agg_exceptions (raw_contact_id2, raw_contact_id1);")?;
    execute(
        database,
        "CREATE TABLE visible_contacts (_id INTEGER PRIMARY KEY);",
    )?;
    execute(
        database,
        "CREATE TABLE default_directory (_id INTEGER PRIMARY KEY);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE status_updates (",
            "status_update_data_id INTEGER PRIMARY KEY REFERENCES data(_id),",
            "status TEXT,status_ts INTEGER,status_res_package TEXT, ",
            "status_label INTEGER, status_icon INTEGER);"
        ),
    )
}

#[allow(dead_code)]
pub(crate) fn create_contacts_indexes(database: &Database) -> Result<(), DatabaseError> {
    execute(
        database,
        "CREATE INDEX contacts_has_phone_index ON contacts (has_phone_number);",
    )?;
    execute(
        database,
        "CREATE INDEX contacts_name_raw_contact_id_index ON contacts (name_raw_contact_id);",
    )?;
    execute(database, "CREATE INDEX contacts_contact_last_updated_timestamp_index ON contacts(contact_last_updated_timestamp)")
}

#[allow(dead_code)]
pub(crate) fn create_deleted_contacts(database: &Database) -> Result<(), DatabaseError> {
    execute(
        database,
        concat!(
            "CREATE TABLE deleted_contacts (",
            "contact_id INTEGER PRIMARY KEY,contact_deleted_timestamp INTEGER NOT NULL default 0);"
        ),
    )?;
    execute(database, "CREATE INDEX deleted_contacts_contact_deleted_timestamp_index ON deleted_contacts(contact_deleted_timestamp)")
}

#[allow(dead_code)]
pub(crate) fn create_directories(database: &Database) -> Result<(), CallbackFailure> {
    execute(database, concat!("CREATE TABLE directories(",
        "_id INTEGER PRIMARY KEY AUTOINCREMENT,packageName TEXT NOT NULL,authority TEXT NOT NULL,",
        "typeResourceId INTEGER,typeResourceName TEXT,accountType TEXT,accountName TEXT,displayName TEXT, ",
        "exportSupport INTEGER NOT NULL DEFAULT 0,shortcutSupport INTEGER NOT NULL DEFAULT 0,",
        "photoSupport INTEGER NOT NULL DEFAULT 0);"))
        .map_err(DatabaseError::into_callback_failure)?;
    // Original side effect at the END of createDirectoriesTable, before FTS.
    super::property_utils::set_property(
        database,
        Some(&units("directoryScanComplete")),
        Some(&units("0")),
    )
}

#[allow(dead_code)]
pub(crate) fn create_usage_and_preauthorized(database: &Database) -> Result<(), DatabaseError> {
    execute(
        database,
        concat!("CREATE TABLE data_usage_stat(",
        "stat_id INTEGER PRIMARY KEY AUTOINCREMENT, data_id INTEGER NOT NULL, ",
        "usage_type INTEGER NOT NULL DEFAULT 0, ",
        "x_times_used INTEGER NOT NULL DEFAULT 0, x_last_time_used INTEGER NOT NULL DEFAULT 0, ",
        "times_used INTEGER NOT NULL DEFAULT 0, last_time_used INTEGER NOT NULL DEFAULT 0, ",
        "FOREIGN KEY(data_id) REFERENCES data(_id));"),
    )?;
    execute(
        database,
        "CREATE UNIQUE INDEX data_usage_stat_index ON data_usage_stat (data_id, usage_type);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE pre_authorized_uris (",
            "_id INTEGER PRIMARY KEY AUTOINCREMENT, uri STRING NOT NULL, ",
            "expiration INTEGER NOT NULL DEFAULT 0);"
        ),
    )
}
