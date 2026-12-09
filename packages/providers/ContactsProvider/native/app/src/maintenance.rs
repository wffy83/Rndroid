// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsProvider2's reached dangling-contact and deleted-log maintenance.
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};

pub(crate) fn cleanup_dangling_contacts(database: &Database) -> Result<(), CallbackFailure> {
    let count = database
        .delete(
            &"contacts".encode_utf16().collect::<Vec<_>>(),
            Some(
                &concat!("_id NOT IN (SELECT contact_id FROM raw_contacts WHERE deleted = 0)")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ),
            &[],
        )
        .map_err(DatabaseError::into_callback_failure)?;
    // Original LogFields.Builder only sets taskType/resultCount here. Its other
    // fields really are Java defaults (including startNanos/uid zero), not a
    // substitute for a caller field or a newly sampled start timestamp.
    let mut event = native_stats_event_sdk::Builder::new();
    event
        .set_atom_id(301)
        .write_int(0) // apiType
        .write_int(0) // uriType
        .write_int(2) // callerIsSyncAdapter=false
        .write_int(1) // exception=null: SUCCESS
        .write_int(count);
    event
        .write_long(native_system_clock_client::elapsed_realtime_nanos() / 1000)
        .write_int(1) // DANGLING_CONTACTS_CLEANUP_TASK
        .write_int(0) // reserved original field
        .write_int(0) // uid defaults to zero on this builder
        .use_pooled_buffer();
    native_stats_event_sdk::write(event.build());
    native_log_output::verbose_nullable(
        native_log_output::MAIN,
        Some(&"ContactsProvider".encode_utf16().collect::<Vec<_>>()),
        Some(
            &format!("{count} Dangling Contacts have been cleaned up.")
                .encode_utf16()
                .collect::<Vec<_>>(),
        ),
    )?;
    Ok(())
}

pub(crate) fn delete_old_logs(database: &Database) -> Result<(), DatabaseError> {
    super::deleted_contacts::delete_old_logs(database)?;
    Ok(())
}
