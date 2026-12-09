// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Real database-reference collection and PhotoStore cleanup on each selected
//! Contacts/Profile mode. Neither an empty recovered DB nor file set is assumed.
use super::contacts_provider::{required, ContactsProvider2};
use native_database_cursor_client::CursorError;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::DatabaseError;
use std::collections::HashMap;
use std::sync::Arc;

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
pub(crate) fn cleanup(provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    let database = provider
        .current_helper()?
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    // Original independently gets the ThreadLocal helper for this MIME lookup.
    let mime = provider
        .current_helper()?
        .mime_type_id(Some(&units("vnd.android.cursor.item/photo")))?;
    let cursor = database
        .query_cursor(
            &units("view_data"),
            &[Some(&units("_id")), Some(&units("data14"))],
            Some(&units(&format!(
                "mimetype_id={mime} AND data14 IS NOT NULL"
            ))),
            &[],
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let mut used = Vec::new();
    let mut photo_to_data = HashMap::new();
    let body: Result<(), CallbackFailure> = (|| {
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            let data = cursor.long(0).map_err(CursorError::into_callback_failure)?;
            let photo = cursor.long(1).map_err(CursorError::into_callback_failure)?;
            if !used.contains(&photo) {
                used.push(photo);
            }
            photo_to_data.insert(photo, data);
        }
        Ok(())
    })();
    cursor.close().map_err(CursorError::into_callback_failure)?;
    body?;
    let cursor = database
        .query_cursor(
            &units("stream_item_photos JOIN stream_items ON stream_item_id=stream_items._id"),
            &[
                Some(&units("stream_item_photos._id")),
                Some(&units("stream_item_photos.stream_item_id")),
                Some(&units("photo_file_id")),
            ],
            None,
            &[],
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let mut photo_to_stream_photo = HashMap::new();
    let mut stream_photo_to_stream = HashMap::new();
    let body: Result<(), CallbackFailure> = (|| {
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            let photo_row = cursor.long(0).map_err(CursorError::into_callback_failure)?;
            let stream = cursor.long(1).map_err(CursorError::into_callback_failure)?;
            let photo = cursor.long(2).map_err(CursorError::into_callback_failure)?;
            if !used.contains(&photo) {
                used.push(photo);
            }
            photo_to_stream_photo.insert(photo, photo_row);
            stream_photo_to_stream.insert(photo_row, stream);
        }
        Ok(())
    })();
    cursor.close().map_err(CursorError::into_callback_failure)?;
    body?;
    let missing = required(provider.photo_store.get()?)?.cleanup(&used)?;
    if !missing.is_empty() {
        // This is the original positive updateData/transaction-listener branch,
        // not a fake successful cleanup.460 counted data, not stream_item_photos:
        // the second query above is always real and can select this unresolved
        // branch. Do not infer its result from the recovered data-row count.
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Contacts missing-photo reference mutation is not paired",
        )));
    }
    Ok(())
}
