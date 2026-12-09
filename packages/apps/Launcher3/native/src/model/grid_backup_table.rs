// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GridBackupTable's custom backup restore inside the caller's transaction.
use super::model_db_controller::ModelDbController;
use crate::launcher_settings::{HYBRID_HOTSEAT_BACKUP_TABLE, TABLE, add_table_to_db};
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};
use native_utf16::EncodeUtf16 as _;

pub(crate) fn restore_hotseat_backup(
    database: &Database,
    controller: &ModelDbController,
) -> Result<(), CallbackFailure> {
    let serial = controller.serial_number_for_user(native_process_priority_client::my_user_handle())?;
    database.exec_sql(&format!("DROP TABLE IF EXISTS {TABLE}").to_utf16_vec(), &[])
        .map_err(DatabaseError::into_callback_failure)?;
    add_table_to_db(database, serial, false, TABLE)
        .map_err(DatabaseError::into_callback_failure)?;
    database.exec_sql(
        &format!("INSERT INTO {TABLE} SELECT * FROM {HYBRID_HOTSEAT_BACKUP_TABLE}").to_utf16_vec(),
        &[],
    ).map_err(DatabaseError::into_callback_failure)?;
    database.exec_sql(
        &format!("DROP TABLE IF EXISTS {HYBRID_HOTSEAT_BACKUP_TABLE}").to_utf16_vec(),
        &[],
    ).map_err(DatabaseError::into_callback_failure)
}
