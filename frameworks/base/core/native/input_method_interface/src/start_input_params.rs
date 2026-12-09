// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethod.StartInputParams structured Parcelable.
//! References retain their original owners; this object starts no IME/session.
use binder::{binder_impl::BorrowedParcel, SpIBinder};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Same generated field defaults and original nullable nested objects.
#[derive(Default)]
pub struct StartInputParams {
    /// The actual IMMS-created per-start token, not the IME window token.
    pub start_input_token: Option<SpIBinder>,
    /// Same nullable remote application InputConnection Binder.
    pub remote_input_connection: Option<SpIBinder>,
    /// Same original current EditorInfo passed by the sender.
    pub editor_info: Option<Arc<crate::native_editor_info::EditorInfo>>,
    /// Original restarting value, independent of session presence.
    pub restarting: bool,
    /// Original navigation-button flags.
    pub navigation_bar_flags: i32,
    /// Same receiving IMM dispatcher's Parcelable projection.
    pub ime_dispatcher: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>,
}
impl StartInputParams {
    pub(super) fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        use native_binder_death::proxy::{write_int, write_strong_binder};
        use native_binder_failure_sdk::status_to_callback_failure;
        let start = parcel.get_data_position();
        write_int(parcel, 0).map_err(status_to_callback_failure)?;
        write_strong_binder(parcel, self.start_input_token.as_ref()).map_err(status_to_callback_failure)?;
        write_strong_binder(parcel, self.remote_input_connection.as_ref()).map_err(status_to_callback_failure)?;
        write_int(parcel, i32::from(self.editor_info.is_some())).map_err(status_to_callback_failure)?;
        if let Some(editor) = &self.editor_info { editor.write_to_parcel(parcel, 0)?; }
        write_int(parcel, i32::from(self.restarting)).map_err(status_to_callback_failure)?;
        write_int(parcel, self.navigation_bar_flags).map_err(status_to_callback_failure)?;
        write_int(parcel, i32::from(self.ime_dispatcher.is_some())).map_err(status_to_callback_failure)?;
        if let Some(dispatcher) = &self.ime_dispatcher { dispatcher.write_to_parcel(parcel, 0)?; }
        let end = parcel.get_data_position();
        // Generated writeToParcel does not restore/backpatch on failure.
        unsafe { parcel.set_data_position(start) }.map_err(|code| status_to_callback_failure(code.into()))?;
        write_int(parcel, end.wrapping_sub(start)).map_err(status_to_callback_failure)?;
        unsafe { parcel.set_data_position(end) }.map_err(|code| status_to_callback_failure(code.into()))
    }
    pub(super) fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        use native_binder_death::proxy::{read_int, read_strong_binder};
        let start = parcel.get_data_position();
        let size = read_int(parcel);
        let result = (|| {
            if size < 4 { return Err(super::bad_parcelable("Parcelable too small")); }
            let mut value = Self::default();
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.start_input_token = read_strong_binder(parcel);
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.remote_input_connection = read_strong_binder(parcel);
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            if read_int(parcel) != 0 { value.editor_info = Some(crate::native_editor_info::EditorInfo::read_from_parcel(parcel)?); }
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.restarting = read_int(parcel) != 0;
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.navigation_bar_flags = read_int(parcel);
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            if read_int(parcel) != 0 {
                value.ime_dispatcher = Some(crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher::read_from_parcel(parcel)?);
            }
            Ok(value)
        })();
        // Generated finally advances on both success and failure, with the
        // original overflow exception taking precedence over an earlier error.
        if start > i32::MAX.wrapping_sub(size) {
            return Err(super::bad_parcelable("Overflow in the size of parcelable"));
        }
        unsafe { parcel.set_data_position(start.wrapping_add(size)) }
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        result
    }
}
