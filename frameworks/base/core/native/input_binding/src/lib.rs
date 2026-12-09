// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputBinding.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! InputBinding's immutable token/identity values for the original IMMS client constructor.
//! No input connection authority or session is constructed here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use std::sync::Arc;

pub mod remote_edit;
pub mod remote_text;

/// Original local InputConnection object facet. Its actual concrete connection
/// owns editing/IPC behavior; the immutable binding neither implements it nor
/// looks it up again from its separately remotable Binder token.
pub trait InputConnection: Send + Sync {
    /// Allocator-issued original concrete class projection for same-Framework
    /// consumers. SDK/APP references are never interpreted as this Rust layout.
    fn as_any(&self) -> &dyn std::any::Any;
    /// BaseInputConnection's default leaves dispatch on the served View's Looper.
    fn handler(&self) -> Result<Option<native_handler_runtime::Handler>, native_handler_runtime::CallbackFailure> {
        Ok(None)
    }
    /// Report a fullscreen change to the connection on its editing Looper.
    fn report_fullscreen_mode(&self, enabled: bool) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Original InputConnection.finishComposingText. The concrete original
    /// connection owns its synchronous/local result or remote command sender;
    /// the immutable InputBinding never supplies a default editing success.
    fn finish_composing_text(&self) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Replaces the composing text or selection on the original editor.
    fn set_composing_text(&self, text: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Selects a composing range on the original UTF-16 buffer without replacing it.
    fn set_composing_region(&self, start: i32, end: i32) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Updates the live editor selection at the two UTF-16 offsets.
    fn set_selection(&self, start: i32, end: i32) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Delivers the IME action to the original editor or its owning window.
    fn perform_editor_action(&self, action: i32) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Reads the original selection and styled/unstyled text on this connection's owner.
    fn query_text(&self, query: remote_text::Query) -> Result<remote_text::Reply, native_handler_runtime::CallbackFailure>;
    /// Commit the original text to this connection's live editor.
    fn commit_text(&self, text: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Starts an edit batch on the same editor.
    fn begin_batch_edit(&self) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Ends an edit batch on the same editor.
    fn end_batch_edit(&self) -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Dispatches a key from the IME through the editor's original connection.
    fn send_key_event(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Delete UTF-16 units immediately before and after the current selection.
    fn delete_surrounding_text(&self, before: i32, after: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Delete Unicode code points around the current selection.
    fn delete_surrounding_text_in_code_points(&self, before: i32, after: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
    /// Original closeConnection. Its owner releases the live editing state.
    fn close_connection(&self) -> Result<(), native_handler_runtime::CallbackFailure>;
}

/// Original InputBinding(null connection, non-null connection token, uid, pid).
pub struct InputBinding {
    identity: native_handler_runtime::ObjectToken,
    connection: Option<Arc<dyn InputConnection>>,
    connection_token: Option<SpIBinder>,
    uid: i32,
    pid: i32,
}
impl InputBinding {
    /// Original allocation identity shared by all Message and Parcelable loans.
    pub fn object_token(&self) -> native_handler_runtime::ObjectToken { self.identity }
    /// Original InputBinding.toString override; nullable token remains null.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let token = match &self.connection_token {
            None => "null".to_utf16_vec(),
            Some(token) => native_binder_death::binder_proxy_object_to_string_utf16(token)
                .ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "InputBinding local connectionToken original virtual toString is not paired")))?,
        };
        let mut text: Vec<u16> = "InputBinding{".to_utf16_vec();
        text.extend(token);
        text.extend(format!(" / uid {} / pid {}}}", self.uid, self.pid).encode_utf16());
        Ok(text)
    }
    /// Transparent same-allocation Message.obj, not a new binding or identity.
    pub fn message_object(value: Arc<Self>) -> Arc<dyn crate::native_message::RustMessageObject> {
        Arc::new(BindingMessage(value))
    }
    /// Recovers that original binding after Message projection.
    pub fn from_message_object(object: &dyn crate::native_message::RustMessageObject) -> Option<Arc<Self>> {
        object.as_any().downcast_ref::<BindingMessage>().map(|value| value.0.clone())
    }
    /// Retains the same fallback-connection Binder and original caller identity.
    pub fn new_without_connection(connection_token: SpIBinder, uid: i32, pid: i32) -> Self {
        Self { identity: native_handler_runtime::ObjectToken::new(), connection: None, connection_token: Some(connection_token), uid, pid }
    }
    /// Original copy constructor takes a NEW local InputConnection, then reads
    /// the source token/uid/pid in their original order. It does not copy a Binder.
    pub fn with_connection(connection: Option<Arc<dyn InputConnection>>, binding: &Self) -> Self {
        Self { identity: native_handler_runtime::ObjectToken::new(), connection, connection_token: binding.connection_token().cloned(),
            uid: binding.uid(), pid: binding.pid() }
    }
    /// Same nullable original local InputConnection, distinct from its token.
    pub fn connection(&self) -> Option<Arc<dyn InputConnection>> { self.connection.clone() }
    /// Original mConnectionToken, not the client's Binder.
    pub fn connection_token(&self) -> Option<&SpIBinder> { self.connection_token.as_ref() }
    /// Original application UID.
    pub fn uid(&self) -> i32 { self.uid }
    /// Original application PID.
    pub fn pid(&self) -> i32 { self.pid }
    /// Original Parcelable writes only the connection token, UID and PID;
    /// the local InputConnection is not sent across the process boundary.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> binder::Result<()> {
        native_binder_death::proxy::write_strong_binder(parcel, self.connection_token.as_ref())?;
        native_binder_death::proxy::write_int(parcel, self.uid)?;
        native_binder_death::proxy::write_int(parcel, self.pid)
    }
    /// Original Parcel constructor, preserving a genuinely nullable token and
    /// null local InputConnection instead of dereferencing the received token.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Self {
        Self { identity: native_handler_runtime::ObjectToken::new(), connection: None, connection_token: native_binder_death::proxy::read_strong_binder(parcel),
            uid: native_binder_death::proxy::read_int(parcel),
            pid: native_binder_death::proxy::read_int(parcel) }
    }
}

struct BindingMessage(Arc<InputBinding>);
impl crate::native_message::RustMessageObject for BindingMessage {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.0.object_token() }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        self.0.to_string_utf16().map(Some)
    }
    fn original_parcelable(&self) -> Result<Option<native_bundle_object_client::Parcelable>, native_handler_runtime::CallbackFailure> {
        Ok(Some(binding_parcelable(self.0.clone())))
    }
}
fn binding_parcelable(value: Arc<InputBinding>) -> native_bundle_object_client::Parcelable {
    use native_bundle_object_client::{Parcelable, ParcelableOps, ParcelableReference, ParcelResult, Text};
    use std::ffi::c_void;
    // API: M:android.view.inputmethod.InputBinding#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn clone_reference(value: *const c_void) -> *const c_void {
        Arc::increment_strong_count(value.cast::<InputBinding>()); value
    }
    // API: M:android.view.inputmethod.InputBinding#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<InputBinding>())); }
    // API: M:android.view.inputmethod.InputBinding#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn class_name(_: *const c_void) -> Text {
        let name = "android.view.inputmethod.InputBinding";
        Text { data: name.as_ptr(), length: name.len() }
    }
    // API: M:android.view.inputmethod.InputBinding#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn write(value: *const c_void, parcel: *mut c_void, _: i32) -> ParcelResult {
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .expect("original Parcelable borrowed Parcel");
        let failure = (*value.cast::<InputBinding>()).write_to_parcel(&mut parcel).err()
            .map(native_binder_failure_sdk::status_to_callback_failure)
            .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle);
        ParcelResult { status: 0, failure }
    }
    // API: M:android.view.inputmethod.InputBinding#describeContents()
    unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }
    static OPS: ParcelableOps = ParcelableOps { clone_reference, release, class_name, write, describe_contents };
    unsafe { Parcelable::from_owned(ParcelableReference { object: Arc::into_raw(value).cast(), operations: &OPS }) }
}
