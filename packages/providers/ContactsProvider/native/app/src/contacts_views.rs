// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContactsDatabaseHelper view SQL, including the profile discriminator.
use native_sqlite_runtime_client::{Database, DatabaseError};
#[allow(dead_code)] // Retained first-create schema support, not a completed upgrade claim.
fn execute(database: &Database, sql: &str) -> Result<(), DatabaseError> {
    database.exec_sql(&sql.encode_utf16().collect::<Vec<_>>(), &[])
}

#[allow(dead_code)]
const DATA_COLUMNS: &str = concat!(
    "is_primary, is_super_primary, data_version, data.package_id,package AS res_package,",
    "data.mimetype_id,mimetype AS mimetype, is_read_only, ",
    "data1, data2, data3, data4, data5, data6, data7, data8, data9, data10, ",
    "data11, data12, data13, data14, data15, carrier_presence, ",
    "preferred_phone_account_component_name, preferred_phone_account_id, ",
    "data_sync1, data_sync2, data_sync3, data_sync4"
);
#[allow(dead_code)]
const SYNC_COLUMNS: &str = concat!(
    "raw_contacts.account_id,accounts.account_name AS account_name,",
    "accounts.account_type AS account_type,accounts.data_set AS data_set,",
    "(CASE WHEN accounts.data_set IS NULL THEN accounts.account_type",
    " ELSE accounts.account_type||'/'||accounts.data_set END) AS account_type_and_data_set,",
    "raw_contacts.sourceid AS sourceid,raw_contacts.backup_id AS backup_id,",
    "raw_contacts.version AS version,raw_contacts.dirty AS dirty,",
    "raw_contacts.sync1 AS sync1,raw_contacts.sync2 AS sync2,",
    "raw_contacts.sync3 AS sync3,raw_contacts.sync4 AS sync4"
);
#[allow(dead_code)]
const BASE_CONTACT_COLUMNS: &str = concat!(
    "has_phone_number, name_raw_contact_id, lookup, photo_id, photo_file_id, ",
    "CAST(EXISTS (SELECT _id FROM visible_contacts WHERE contacts._id=visible_contacts._id) AS INTEGER) AS in_visible_group, ",
    "CAST(EXISTS (SELECT _id FROM default_directory WHERE contacts._id=default_directory._id) AS INTEGER) AS in_default_directory, ",
    "status_update_id, contacts.contact_last_updated_timestamp");
#[allow(dead_code)]
const CONTACT_OPTION_COLUMNS: &str = concat!(
    "contacts.custom_ringtone AS custom_ringtone,contacts.send_to_voicemail AS send_to_voicemail,",
    "0 AS x_last_time_contacted,0 AS x_times_contacted,0 AS last_time_contacted,0 AS times_contacted,",
    "contacts.starred AS starred,contacts.pinned AS pinned");
#[allow(dead_code)]
const CONTACT_NAME_COLUMNS: &str = concat!(
    "name_raw_contact.display_name_source AS display_name_source, ",
    "name_raw_contact.display_name AS display_name, ",
    "name_raw_contact.display_name_alt AS display_name_alt, ",
    "name_raw_contact.phonetic_name AS phonetic_name, ",
    "name_raw_contact.phonetic_name_style AS phonetic_name_style, ",
    "name_raw_contact.sort_key AS sort_key, ",
    "name_raw_contact.phonebook_label AS phonebook_label, ",
    "name_raw_contact.phonebook_bucket AS phonebook_bucket, ",
    "name_raw_contact.sort_key_alt AS sort_key_alt, ",
    "name_raw_contact.phonebook_label_alt AS phonebook_label_alt, ",
    "name_raw_contact.phonebook_bucket_alt AS phonebook_bucket_alt"
);
#[allow(dead_code)]
const ACCOUNTS_JOIN: &str = " JOIN accounts ON (raw_contacts.account_id=accounts._id)";
#[allow(dead_code)]
const CONTACTS_JOIN: &str = " JOIN contacts ON (raw_contacts.contact_id=contacts._id)";
#[allow(dead_code)]
const NAME_CONTACT_JOIN: &str =
    " JOIN raw_contacts AS name_raw_contact ON(name_raw_contact_id=name_raw_contact._id)";
#[allow(dead_code)]
const DATA_PACKAGES_JOIN: &str = " LEFT OUTER JOIN packages ON (data.package_id=packages._id)";
#[allow(dead_code)]
const DATA_MIMETYPES_LEFT_JOIN: &str =
    " LEFT OUTER JOIN mimetypes ON (data.mimetype_id=mimetypes._id)";
#[allow(dead_code)]
const DATA_GROUPS_JOIN: &str = concat!(
    " LEFT OUTER JOIN groups ON (mimetypes.mimetype='vnd.android.cursor.item/group_membership'",
    " AND groups._id=data.data1)"
);

#[allow(dead_code)]
fn display_photo_alias(contact_id_column: &str, alias: &str) -> String {
    format!(
        concat!(
            "(CASE WHEN photo_file_id IS NULL THEN (CASE WHEN photo_id IS NULL OR photo_id=0",
            " THEN NULL ELSE 'content://com.android.contacts/contacts/'||{}|| '/photo'",
            " END) ELSE 'content://com.android.contacts/display_photo/'||photo_file_id END) AS {}"
        ),
        contact_id_column, alias
    )
}
#[allow(dead_code)]
fn thumbnail_photo_alias(contact_id_column: &str, alias: &str) -> String {
    format!(
        concat!(
            "(CASE WHEN photo_id IS NULL OR photo_id=0 THEN NULL",
            " ELSE 'content://com.android.contacts/contacts/'||{}|| '/photo' END) AS {}"
        ),
        contact_id_column, alias
    )
}

#[allow(dead_code)]
pub(crate) fn create_contacts_views(
    database: &Database,
    db_for_profile: i32,
) -> Result<(), DatabaseError> {
    for view in [
        "view_contacts",
        "view_data",
        "view_raw_contacts",
        "view_raw_entities",
        "view_entities",
        "view_data_usage_stat",
        "view_data_usage",
        "view_stream_items",
        "view_metadata_sync_state",
        "view_metadata_sync",
    ] {
        execute(database, &format!("DROP VIEW IF EXISTS {view};"))?;
    }
    let data_photo = display_photo_alias("raw_contacts.contact_id", "photo_uri");
    let data_thumbnail = thumbnail_photo_alias("raw_contacts.contact_id", "photo_thumb_uri");
    let data_select = format!(concat!(
        "SELECT data._id AS _id,hash_id, raw_contact_id, raw_contacts.contact_id AS contact_id, ",
        "{}, {}, {}, {}, {}, {}, {}, {} AS raw_contact_is_user_profile, groups.sourceid AS group_sourceid",
        " FROM data JOIN mimetypes ON (data.mimetype_id=mimetypes._id)",
        " JOIN raw_contacts ON (data.raw_contact_id=raw_contacts._id){}{}{}{}{}"),
        SYNC_COLUMNS, DATA_COLUMNS, CONTACT_OPTION_COLUMNS, CONTACT_NAME_COLUMNS,
        BASE_CONTACT_COLUMNS, data_photo, data_thumbnail, db_for_profile,
        ACCOUNTS_JOIN, CONTACTS_JOIN, NAME_CONTACT_JOIN, DATA_PACKAGES_JOIN, DATA_GROUPS_JOIN);
    execute(database, &format!("CREATE VIEW view_data AS {data_select}"))?;

    let raw_options = concat!(
        "custom_ringtone,send_to_voicemail,0 AS x_last_time_contacted,0 AS last_time_contacted,",
        "0 AS x_times_contacted,0 AS times_contacted,starred,pinned"
    );
    let raw_contacts = format!(concat!(
        "SELECT raw_contacts._id AS _id,contact_id, aggregation_mode, raw_contact_is_read_only, ",
        "deleted, raw_contacts.metadata_dirty, display_name_source, display_name, display_name_alt, ",
        "phonetic_name, phonetic_name_style, sort_key, phonebook_label, phonebook_bucket, ",
        "sort_key_alt, phonebook_label_alt, phonebook_bucket_alt, ",
        "{} AS raw_contact_is_user_profile, {}, {} FROM raw_contacts{}"),
        db_for_profile, raw_options, SYNC_COLUMNS, ACCOUNTS_JOIN);
    execute(
        database,
        &format!("CREATE VIEW view_raw_contacts AS {raw_contacts}"),
    )?;

    let contacts_columns = format!(
        concat!(
            "contacts.custom_ringtone AS custom_ringtone, {}, {}, ",
            "0 AS x_last_time_contacted, 0 AS last_time_contacted, ",
            "contacts.send_to_voicemail AS send_to_voicemail, contacts.starred AS starred, ",
            "contacts.pinned AS pinned, 0 AS x_times_contacted, 0 AS times_contacted"
        ),
        CONTACT_NAME_COLUMNS, BASE_CONTACT_COLUMNS
    );
    let contact_photo = display_photo_alias("contacts._id", "photo_uri");
    let contact_thumbnail = thumbnail_photo_alias("contacts._id", "photo_thumb_uri");
    let contacts_select = format!(
        "SELECT contacts._id AS _id,{}, {}, {}, {} AS is_user_profile FROM contacts{}",
        contacts_columns, contact_photo, contact_thumbnail, db_for_profile, NAME_CONTACT_JOIN
    );
    execute(
        database,
        &format!("CREATE VIEW view_contacts AS {contacts_select}"),
    )?;

    let raw_entities = format!(
        concat!(
        "SELECT contact_id, raw_contacts.deleted AS deleted,raw_contacts.metadata_dirty, {}, {}, ",
        "data_sync1, data_sync2, data_sync3, data_sync4, raw_contacts._id AS _id, ",
        "data._id AS data_id,raw_contacts.starred AS starred,{} AS raw_contact_is_user_profile,",
        "groups.sourceid AS group_sourceid FROM raw_contacts{}",
        " LEFT OUTER JOIN data ON (data.raw_contact_id=raw_contacts._id){}{}{}"),
        DATA_COLUMNS,
        SYNC_COLUMNS,
        db_for_profile,
        ACCOUNTS_JOIN,
        DATA_PACKAGES_JOIN,
        DATA_MIMETYPES_LEFT_JOIN,
        DATA_GROUPS_JOIN
    );
    execute(
        database,
        &format!("CREATE VIEW view_raw_entities AS {raw_entities}"),
    )?;

    let entities = format!(concat!(
        "SELECT raw_contacts.contact_id AS _id, raw_contacts.contact_id AS contact_id, ",
        "raw_contacts.deleted AS deleted,raw_contacts.metadata_dirty, {}, {}, {}, {}, {}, ",
        "{} AS is_user_profile, data_sync1, data_sync2, data_sync3, data_sync4, ",
        "raw_contacts._id AS raw_contact_id, data._id AS data_id,groups.sourceid AS group_sourceid",
        " FROM raw_contacts{}{}{} LEFT OUTER JOIN data ON (data.raw_contact_id=raw_contacts._id){}{}{}"),
        DATA_COLUMNS, SYNC_COLUMNS, contacts_columns, data_photo, data_thumbnail, db_for_profile,
        ACCOUNTS_JOIN, CONTACTS_JOIN, NAME_CONTACT_JOIN, DATA_PACKAGES_JOIN,
        DATA_MIMETYPES_LEFT_JOIN, DATA_GROUPS_JOIN);
    execute(
        database,
        &format!("CREATE VIEW view_entities AS {entities}"),
    )?;

    execute(
        database,
        concat!(
            "CREATE VIEW view_data_usage AS SELECT ",
            "stat_id, data_id, usage_type, 0 AS x_times_used, 0 AS x_last_time_used,",
            "0 AS times_used,0 AS last_time_used FROM data_usage_stat WHERE 0"
        ),
    )?;
    let stream_items = concat!(
        "SELECT stream_items._id, contacts._id AS contact_id, contacts.lookup AS contact_lookup, ",
        "accounts.account_name, accounts.account_type, accounts.data_set, ",
        "stream_items.raw_contact_id as raw_contact_id, raw_contacts.sourceid as raw_contact_source_id, ",
        "stream_items.res_package, stream_items.icon, stream_items.label, stream_items.text, ",
        "stream_items.timestamp, stream_items.comments, stream_items.stream_item_sync1, ",
        "stream_items.stream_item_sync2, stream_items.stream_item_sync3, stream_items.stream_item_sync4",
        " FROM stream_items JOIN raw_contacts ON (stream_items.raw_contact_id=raw_contacts._id)");
    execute(
        database,
        &format!("CREATE VIEW view_stream_items AS {stream_items}{ACCOUNTS_JOIN}{CONTACTS_JOIN}"),
    )
}

#[allow(dead_code)]
pub(crate) fn create_groups_view(database: &Database) -> Result<(), DatabaseError> {
    execute(database, "DROP VIEW IF EXISTS view_groups;")?;
    execute(
        database,
        concat!("CREATE VIEW view_groups AS SELECT groups._id AS _id,",
        "groups.account_id AS account_id,accounts.account_name AS account_name,",
        "accounts.account_type AS account_type,accounts.data_set AS data_set,",
        "(CASE WHEN accounts.data_set IS NULL THEN accounts.account_type",
        " ELSE accounts.account_type||'/'||accounts.data_set END) AS account_type_and_data_set,",
        "sourceid,version,dirty,title,title_res,notes,system_id,deleted,group_visible,",
        "groups.should_sync AS should_sync,auto_add,favorites,group_is_read_only,",
        "sync1,sync2,sync3,sync4,package AS res_package",
        " FROM groups JOIN accounts ON (groups.account_id=accounts._id)",
        " LEFT OUTER JOIN packages ON (groups.package_id=packages._id)"),
    )
}

/// Both arguments are DatabaseUtils.sqlEscapeString's nullable results for the
/// real resource-backed AccountWithDataSet.LOCAL, not a fixed local-account guess.
#[allow(dead_code)]
pub(crate) fn create_settings_view(
    database: &Database,
    local_account_name_sql: &str,
    local_account_type_sql: &str,
) -> Result<(), DatabaseError> {
    execute(database, "DROP TRIGGER IF EXISTS view_settings_update;")?;
    execute(
        database,
        "DROP TRIGGER IF EXISTS accounts_insert_local_account ",
    )?;
    execute(database, "DROP VIEW IF EXISTS view_settings;")?;
    execute(
        database,
        concat!(
            "CREATE VIEW view_settings AS SELECT ",
            "accounts._id AS account_id,accounts.account_name AS account_name,",
            "accounts.account_type AS account_type,accounts.data_set AS data_set,",
            "ungrouped_visible,should_sync FROM accounts"
        ),
    )?;
    execute(
        database,
        concat!(
            "CREATE TRIGGER view_settings_update ",
            "INSTEAD OF UPDATE ON view_settings BEGIN UPDATE accounts SET ",
            "ungrouped_visible = NEW.ungrouped_visible, should_sync = NEW.should_sync ",
            "WHERE _id = OLD.account_id; END;"
        ),
    )?;
    execute(
        database,
        &format!(
            concat!(
                "CREATE TRIGGER accounts_insert_local_account AFTER INSERT ON accounts ",
                "WHEN NEW.account_name IS {} AND NEW.account_type IS {} AND NEW.data_set IS NULL ",
                "BEGIN UPDATE accounts SET ungrouped_visible = 1, should_sync = 0 ",
                "WHERE _id = NEW._id; END;"
            ),
            local_account_name_sql, local_account_type_sql
        ),
    )
}
