// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputBindResult's received, immutable Parcel fields.
//! Session values retain their original Binder handles; session invocation is
//! supplied by each original session owner, not by this transport value class.
use binder::{binder_impl::BorrowedParcel, SpIBinder, Strong};
use crate::native_input_method_session::IInputMethodSession;
use native_binder_death::proxy;
use std::sync::Arc;
/// Original static error objects. Local direct calls retain each exact shared
/// object; a remote Parcel naturally constructs its distinct received object.
pub fn error_result(result: i32) -> Arc<InputBindResult> {
    macro_rules! shared { () => {{
        static VALUE: std::sync::OnceLock<Arc<InputBindResult>> = std::sync::OnceLock::new();
        VALUE.get_or_init(|| InputBindResult::new_unbound(result, None, -1)).clone()
    }}; }
    match result {
        3 => shared!(), 5 => shared!(), 6 => shared!(), 7 => shared!(), 9 => shared!(),
        10 => shared!(), 11 => shared!(), 12 => shared!(), 13 => shared!(),
        14 => shared!(), 15 => shared!(),
        _ => panic!("not an original InputBindResult static error"),
    }
}

/// One actual InputBindResult, with null accessibilitySessions distinct from
/// an allocated empty SparseArray, and an uninitialized-but-present channel
/// distinct from a missing InputChannel field.
pub struct InputBindResult {
    identity: native_handler_runtime::ObjectToken,
    /// Original result code, not an availability or readiness substitute.
    pub result: i32,
    /// Same original typed session, captured by CREATOR's original asInterface call.
    pub method: Option<Strong<dyn IInputMethodSession>>,
    /// SparseArray key order/last duplicate value and nullable Binder values.
    pub accessibility_sessions: Option<Vec<(i32, Option<SpIBinder>)>>,
    /// Same newly received InputChannel object, including its null endpoint.
    pub channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>,
    /// Original nullable String units, including unpaired UTF-16 units.
    pub id: Option<Vec<u16>>,
    /// Original binding sequence, independent of any channel/session presence.
    pub sequence: i32,
    virtual_display_to_screen_matrix_values: Option<Vec<f32>>,
    /// Original suppressesSpellChecker flag.
    pub is_input_method_suppressing_spell_checker: bool,
}
impl InputBindResult {
    /// Same original constructor's ordinary null session/channel/matrix form.
    pub fn new_unbound(result: i32, id: Option<Vec<u16>>, sequence: i32) -> Arc<Self> {
        Arc::new(Self { identity: native_handler_runtime::ObjectToken::new(), result,
            method: None, accessibility_sessions: None, channel: None,
            id, sequence, virtual_display_to_screen_matrix_values: None,
            is_input_method_suppressing_spell_checker: false })
    }
    /// Same original constructor used by IMMS after actual session attachment.
    /// The nullable matrix values are copied from the caller's actual Matrix at
    /// its original constructor call point, never inferred from display state.
    #[allow(clippy::too_many_arguments)] // Original immutable eight-argument constructor.
    pub fn new(result: i32, method: Option<Strong<dyn IInputMethodSession>>,
        accessibility_sessions: Option<Vec<(i32, Option<SpIBinder>)>>,
        channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>,
        id: Option<Vec<u16>>, sequence: i32, matrix_values: Option<Vec<f32>>,
        is_input_method_suppressing_spell_checker: bool) -> Arc<Self> {
        Arc::new(Self { identity: native_handler_runtime::ObjectToken::new(), result, method,
            accessibility_sessions, channel, id, sequence,
            virtual_display_to_screen_matrix_values: matrix_values,
            is_input_method_suppressing_spell_checker })
    }
    /// Original object identity, shared by every same-allocation Message.mObj projection.
    pub fn object_token(&self) -> native_handler_runtime::ObjectToken { self.identity }
    /// Original InputBindResult.writeToParcel, including channel RETURN_VALUE.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = (|| {
            proxy::write_int(parcel, self.result)?;
            let method = self.method.as_ref().map(|method| method.as_binder());
            proxy::write_strong_binder(parcel, method.as_ref())?;
            if let Some(sessions) = &self.accessibility_sessions {
                proxy::write_int(parcel, sessions.len() as i32)?;
                for (key, binder) in sessions {
                    proxy::write_int(parcel, *key)?; proxy::write_strong_binder(parcel, binder.as_ref())?;
                }
            } else { proxy::write_int(parcel, -1)?; }
            if let Some(channel) = &self.channel {
                proxy::write_int(parcel, 1)?; channel.write_to_parcel(parcel, flags & 1 != 0);
            } else { proxy::write_int(parcel, 0)?; }
            proxy::write_string16(parcel, self.id.as_deref())?;
            proxy::write_int(parcel, self.sequence)?;
            if let Some(values) = &self.virtual_display_to_screen_matrix_values {
                proxy::write_int(parcel, values.len() as i32)?;
                for value in values { proxy::write_float(parcel, *value)?; }
            } else { proxy::write_int(parcel, -1)?; }
            proxy::write_int(parcel, i32::from(self.is_input_method_suppressing_spell_checker))
        })();
        result.map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// InputBindResult(Parcel) field order. Primitive/Binder values use the
    /// existing unchecked Framework Parcel producer, exactly like Java reads.
    pub fn read_from_parcel(parcel: &mut BorrowedParcel<'_>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        unsafe { Self::read_from_borrowed_parcel(parcel) }
    }
    /// Original CREATOR on Binder's borrowed data Parcel, including typed asInterface.
    /// # Safety
    /// The synchronous caller exclusively owns the actual Parcel position and FD
    /// transfer through this read; no concurrent reader/writer accesses it.
    pub unsafe fn read_from_borrowed_parcel(parcel: &BorrowedParcel<'_>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let identity = native_handler_runtime::ObjectToken::new();
        let result = proxy::read_int(parcel);
        let method = proxy::read_strong_binder(parcel).map(crate::native_input_method_session::from_binder)
            .transpose().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let count = proxy::read_int(parcel);
        let accessibility_sessions = if count < 0 { None } else {
            let mut sessions = Vec::new();
            for _ in 0..count {
                let key = proxy::read_int(parcel);
                let session = proxy::read_strong_binder(parcel);
                // SparseArray.append falls back to put for nonascending keys,
                // preserving sorted order and replacing an existing key.
                match sessions.binary_search_by_key(&key, |(key, _)| *key) {
                    Ok(index) => sessions[index].1 = session,
                    Err(index) => sessions.insert(index, (key, session)),
                }
            }
            Some(sessions)
        };
        let channel = if proxy::read_int(parcel) != 0 {
            Some(Arc::new(crate::native_framework_input_channel::InputChannel::read_from_borrowed_parcel(parcel)))
        } else { None };
        let id = proxy::read_string16(parcel);
        let sequence = proxy::read_int(parcel);
        let virtual_display_to_screen_matrix_values = read_float_array(parcel);
        let is_input_method_suppressing_spell_checker = proxy::read_int(parcel) != 0;
        Ok(Self { identity, result, method, accessibility_sessions, channel, id, sequence,
            virtual_display_to_screen_matrix_values, is_input_method_suppressing_spell_checker })
    }

    /// A null original matrix remains null. Matrix construction/setValues is
    /// performed only at the original H consumer's actual getter call point.
    pub fn matrix_values(&self) -> Option<&[f32]> {
        self.virtual_display_to_screen_matrix_values.as_deref()
    }
}

fn read_float_array(parcel: &BorrowedParcel<'_>) -> Option<Vec<f32>> {
    let count = proxy::read_int(parcel);
    let available = parcel.get_data_size() - parcel.get_data_position();
    if count < 0 || count > (available >> 2) { return None; }
    Some((0..count).map(|_| proxy::read_float(parcel)).collect())
}
