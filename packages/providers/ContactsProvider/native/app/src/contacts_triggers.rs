// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsDatabaseHelper's original trigger/index and presence-table bodies.
//! They operate on the same supplied database, never a second schema or cache.
use native_sqlite_runtime_client::{Database, DatabaseError};
#[allow(dead_code)] // Retained first-create schema support; not called by current onOpen.
fn execute(database: &Database, sql: &str) -> Result<(), DatabaseError> {
    database.exec_sql(&sql.encode_utf16().collect::<Vec<_>>(), &[])
}

#[allow(dead_code)]
pub(crate) fn create_contacts_triggers(database: &Database) -> Result<(), DatabaseError> {
    execute(database, "DROP TRIGGER IF EXISTS raw_contacts_deleted;")?;
    execute(database, concat!("CREATE TRIGGER raw_contacts_deleted    BEFORE DELETE ON raw_contacts BEGIN ",
        "   DELETE FROM data     WHERE raw_contact_id=OLD._id;",
        "   DELETE FROM agg_exceptions     WHERE raw_contact_id1=OLD._id        OR raw_contact_id2=OLD._id;",
        "   DELETE FROM visible_contacts     WHERE _id=OLD.contact_id",
        "       AND (SELECT COUNT(*) FROM raw_contacts            WHERE contact_id=OLD.contact_id           )=1;",
        "   DELETE FROM default_directory     WHERE _id=OLD.contact_id",
        "       AND (SELECT COUNT(*) FROM raw_contacts            WHERE contact_id=OLD.contact_id           )=1;",
        "   DELETE FROM contacts     WHERE _id=OLD.contact_id",
        "       AND (SELECT COUNT(*) FROM raw_contacts            WHERE contact_id=OLD.contact_id           )=1;",
        " END"))?;
    execute(database, "DROP TRIGGER IF EXISTS contacts_times_contacted;")?;
    execute(
        database,
        "DROP TRIGGER IF EXISTS raw_contacts_times_contacted;",
    )?;
    execute(
        database,
        "DROP TRIGGER IF EXISTS raw_contacts_marked_deleted;",
    )?;
    execute(
        database,
        concat!(
            "CREATE TRIGGER raw_contacts_marked_deleted    AFTER UPDATE ON raw_contacts BEGIN ",
            "   UPDATE raw_contacts     SET version=OLD.version+1      WHERE _id=OLD._id",
            "       AND NEW.deleted!= OLD.deleted; END"
        ),
    )?;
    execute(database, "DROP TRIGGER IF EXISTS data_updated;")?;
    execute(
        database,
        concat!("CREATE TRIGGER data_updated AFTER UPDATE ON data BEGIN ",
        "   UPDATE data     SET data_version=OLD.data_version+1      WHERE _id=OLD._id;",
        "   UPDATE raw_contacts     SET version=version+1      WHERE _id=OLD.raw_contact_id; END"),
    )?;
    execute(database, "DROP TRIGGER IF EXISTS data_deleted;")?;
    execute(
        database,
        concat!(
            "CREATE TRIGGER data_deleted BEFORE DELETE ON data BEGIN ",
            "   UPDATE raw_contacts     SET version=version+1      WHERE _id=OLD.raw_contact_id;",
            "   DELETE FROM phone_lookup     WHERE data_id=OLD._id;",
            "   DELETE FROM status_updates     WHERE status_update_data_id=OLD._id;",
            "   DELETE FROM name_lookup     WHERE data_id=OLD._id; END"
        ),
    )?;
    execute(database, "DROP TRIGGER IF EXISTS groups_updated1;")?;
    execute(
        database,
        concat!(
            "CREATE TRIGGER groups_updated1    AFTER UPDATE ON groups BEGIN ",
            "   UPDATE groups     SET version=OLD.version+1     WHERE _id=OLD._id; END"
        ),
    )?;
    let insert_no_default_group = concat!(
        " INSERT OR IGNORE INTO default_directory     SELECT contact_id         FROM raw_contacts",
        "     WHERE NOT EXISTS         (SELECT _id             FROM groups",
        "             WHERE raw_contacts.account_id = groups.account_id             AND auto_add != 0);");
    let insert_default_group = concat!(
        " INSERT OR IGNORE INTO default_directory     SELECT contact_id         FROM raw_contacts",
        "     JOIN data           ON (raw_contacts._id=raw_contact_id)",
        "     WHERE mimetype_id=(SELECT _id FROM mimetypes WHERE mimetype='vnd.android.cursor.item/group_membership')",
        "     AND EXISTS         (SELECT _id             FROM groups",
        "                 WHERE raw_contacts.account_id = groups.account_id                 AND auto_add != 0);");
    execute(database, "DROP TRIGGER IF EXISTS groups_auto_add_updated1;")?;
    execute(
        database,
        &format!(
            concat!(
        "CREATE TRIGGER groups_auto_add_updated1    AFTER UPDATE OF auto_add ON groups BEGIN ",
        "   DELETE FROM default_directory;{}{} END"),
            insert_no_default_group, insert_default_group
        ),
    )
}

#[allow(dead_code)]
pub(crate) fn create_contacts_indexes(database: &Database) -> Result<(), DatabaseError> {
    execute(database, "DROP INDEX IF EXISTS name_lookup_index")?;
    execute(database, "CREATE INDEX name_lookup_index ON name_lookup (normalized_name,name_type, raw_contact_id, data_id);")?;
    execute(database, "DROP INDEX IF EXISTS raw_contact_sort_key1_index")?;
    execute(
        database,
        "CREATE INDEX raw_contact_sort_key1_index ON raw_contacts (sort_key);",
    )?;
    execute(database, "DROP INDEX IF EXISTS raw_contact_sort_key2_index")?;
    execute(
        database,
        "CREATE INDEX raw_contact_sort_key2_index ON raw_contacts (sort_key_alt);",
    )
}

#[allow(dead_code)]
pub(crate) fn create_presence_tables(database: &Database) -> Result<(), DatabaseError> {
    execute(
        database,
        concat!(
            "CREATE TABLE IF NOT EXISTS presence (",
            "presence_data_id INTEGER PRIMARY KEY REFERENCES data(_id),protocol INTEGER NOT NULL,",
            "custom_protocol TEXT,im_handle TEXT,im_account TEXT,",
            "presence_contact_id INTEGER REFERENCES contacts(_id),",
            "presence_raw_contact_id INTEGER REFERENCES raw_contacts(_id),",
            "mode INTEGER,chat_capability INTEGER NOT NULL DEFAULT 0,",
            "UNIQUE(protocol, custom_protocol, im_handle, im_account));"
        ),
    )?;
    execute(
        database,
        "CREATE INDEX IF NOT EXISTS presenceIndex ON presence (presence_raw_contact_id);",
    )?;
    execute(
        database,
        "CREATE INDEX IF NOT EXISTS presenceIndex2 ON presence (presence_contact_id);",
    )?;
    execute(
        database,
        concat!(
            "CREATE TABLE IF NOT EXISTS agg_presence (",
            "presence_contact_id INTEGER PRIMARY KEY REFERENCES contacts(_id),",
            "mode INTEGER,chat_capability INTEGER NOT NULL DEFAULT 0);"
        ),
    )?;
    execute(database, concat!("CREATE TRIGGER IF NOT EXISTS presence_deleted BEFORE DELETE ON presence BEGIN ",
        "   DELETE FROM agg_presence     WHERE presence_contact_id = ",
        "(SELECT presence_contact_id FROM presence WHERE presence_raw_contact_id=OLD.presence_raw_contact_id",
        " AND NOT EXISTS(SELECT presence_raw_contact_id FROM presence",
        " WHERE presence_contact_id=OLD.presence_contact_id",
        " AND presence_raw_contact_id!=OLD.presence_raw_contact_id)); END"))?;
    let replace_aggregate = concat!(
        "INSERT OR REPLACE INTO agg_presence(presence_contact_id, mode, chat_capability)",
        " SELECT presence_contact_id,mode,chat_capability FROM presence WHERE ",
        " (ifnull(mode,0)  * 10 + ifnull(chat_capability, 0))",
        " = (SELECT MAX (ifnull(mode,0)  * 10 + ifnull(chat_capability, 0))",
        " FROM presence WHERE presence_contact_id=NEW.presence_contact_id)",
        " AND presence_contact_id=NEW.presence_contact_id;"
    );
    execute(
        database,
        &format!(
            concat!(
        "CREATE TRIGGER IF NOT EXISTS presence_inserted AFTER INSERT ON presence BEGIN {} END"),
            replace_aggregate
        ),
    )?;
    execute(
        database,
        &format!(
            concat!(
        "CREATE TRIGGER IF NOT EXISTS presence_updated AFTER UPDATE ON presence BEGIN {} END"),
            replace_aggregate
        ),
    )
}
