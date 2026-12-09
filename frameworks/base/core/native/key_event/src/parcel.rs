// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original KeyEvent Parcel v1 fields in their API-34 order.

use super::{Fields, InputEventState, KeyEvent, NativeFields};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::{failure::status_to_callback_failure, proxy};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, PoisonError};

const KEY_EVENT_TOKEN: i32 = 2;

impl KeyEvent {
    /// Original InputEvent creator has consumed PARCEL_TOKEN_KEY_EVENT.
    pub fn create_from_parcel_body(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let base = InputEventState::new();
        let id = proxy::read_int(parcel);
        let device_id = proxy::read_int(parcel);
        let source = proxy::read_int(parcel);
        let display_id = proxy::read_int(parcel);
        let hmac = proxy::create_byte_array(parcel)?;
        let action = proxy::read_int(parcel);
        let key_code = proxy::read_int(parcel);
        let repeat_count = proxy::read_int(parcel);
        let meta_state = proxy::read_int(parcel);
        let scan_code = proxy::read_int(parcel);
        let flags = proxy::read_int(parcel);
        let down_time = proxy::read_long(parcel);
        let event_time = proxy::read_long(parcel);
        let characters = proxy::read_string16_original(parcel)?;
        // The Java object retains the original nullable array. Only the native conversion
        // substitutes INVALID_HMAC for a null array or one with the wrong length.
        let native_hmac = hmac.as_deref().and_then(|bytes| bytes.try_into().ok()).unwrap_or([0; 32]);
        let native = NativeFields { id, device_id, source, display_id, hmac: native_hmac, action,
            flags, key_code, scan_code, meta_state, repeat_count, down_time, event_time };
        Ok(Arc::new(Self { base, fields: Mutex::new(Fields { native, hmac, characters }) }))
    }

    /// Original writeToParcel, including the subclass discriminator and nanosecond timestamps.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        let event = fields.native;
        let write = (|| -> binder::Result<()> {
            for value in [KEY_EVENT_TOKEN, event.id, event.device_id, event.source, event.display_id] {
                proxy::write_int(parcel, value)?;
            }
            proxy::write_byte_array(parcel, fields.hmac.as_deref())?;
            for value in [event.action, event.key_code, event.repeat_count, event.meta_state,
                event.scan_code, event.flags] {
                proxy::write_int(parcel, value)?;
            }
            proxy::write_long(parcel, event.down_time)?;
            proxy::write_long(parcel, event.event_time)?;
            proxy::write_string16(parcel, fields.characters.as_deref())
        })();
        write.map_err(status_to_callback_failure)
    }
}
