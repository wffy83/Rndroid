// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethodSession virtual interface and AbstractInputMethodSessionImpl fields.
//! The concrete IME creates the actual session; this module creates no successful stand-in.
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEventReference;
use std::sync::{Arc, Mutex};

/// Original InputMethodSession.EventCallback, retaining its actual receiver.
pub trait EventCallback: Send + Sync {
    /// Original finishedEvent removes the same pending event before acknowledging it.
    /// # Safety
    /// Runs on this session's original main Looper; any asynchronous concrete
    /// session must deliver its completion back to that same Looper.
    unsafe fn finished_event(&self, sequence: i32, handled: bool) -> Result<(), CallbackFailure>;
}

/// Actual InputMethodSession methods consumed by the original wrapper. APP
/// implementations remain behind their image/SDK capabilities, not this Rust trait.
pub trait InputMethodSession: Send + Sync {
    /// Reports the app editor's extracted text to the actual enabled input method.
    fn update_extracted_text(&self, token: i32,
        text: Option<Arc<crate::native_editor_info::extracted_text::ExtractedText>>) -> Result<(), CallbackFailure>;
    /// Delivers the editor's selection to the original enabled IME session.
    fn update_selection(&self, old: [i32; 2], new: [i32; 2], candidates: [i32; 2])
        -> Result<(), CallbackFailure>;
    /// Runs the enabled session's original onViewClicked callback.
    fn view_clicked(&self, focus_changed: bool) -> Result<(), CallbackFailure>;
    /// This actual Session allocation's constructor-issued Object identity.
    fn object_token(&self) -> native_handler_runtime::ObjectToken;
    /// Original concrete class's virtual Object.toString, under its own retained source.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original AbstractInputMethodSessionImpl superclass fields of this session.
    fn abstract_session(&self) -> &AbstractInputMethodSession;
    /// Dispatches this same KeyEvent, not a serialized or reconstructed input event.
    fn dispatch_key_event(&self, sequence: i32, event: &InputEventReference,
        callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure>;
    /// Dispatches this same trackball MotionEvent.
    fn dispatch_trackball_event(&self, sequence: i32, event: &InputEventReference,
        callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure>;
    /// Dispatches this same generic MotionEvent.
    fn dispatch_generic_motion_event(&self, sequence: i32, event: &InputEventReference,
        callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure>;
    /// Original concrete session's removeImeSurface behavior, not finishSession.
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure>;
    /// Finishes the active input while preserving the original bound session.
    fn finish_input(&self) -> Result<(), CallbackFailure>;
}

struct Fields { enabled: bool, revoked: bool }

/// Original AbstractInputMethodSessionImpl.mEnabled/mRevoked. No binding/readiness
/// state is inferred from these fields, and revocation is not destruction.
pub struct AbstractInputMethodSession { fields: Mutex<Fields> }
impl Default for AbstractInputMethodSession { fn default() -> Self { Self::new() } }
impl AbstractInputMethodSession {
    /// Original enabled=true, revoked=false construction.
    pub fn new() -> Self { Self { fields: Mutex::new(Fields { enabled: true, revoked: false }) } }
    /// Original isEnabled.
    pub fn is_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled
    }
    /// Original isRevoked.
    pub fn is_revoked(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).revoked
    }
    /// Revoked sessions cannot be enabled again; no virtual callback holds this storage guard.
    pub fn set_enabled(&self, enabled: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !fields.revoked { fields.enabled = enabled; }
    }
    /// Original revokeSelf commits revoked before disabling this same session.
    pub fn revoke_self(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.revoked = true;
        fields.enabled = false;
    }
}

/// Transparent Message.obj loan of this SAME non-Parcelable session, including
/// the actual class owner's enclosing Service/image roots; no adapter identity.
pub(crate) fn message_object(session: Arc<dyn InputMethodSession>)
    -> Arc<dyn crate::native_message::RustMessageObject> { Arc::new(SessionObject(session)) }
/// Recovers the actual session facet from its own Message projection.
pub(crate) fn from_message_object(object: &dyn crate::native_message::RustMessageObject)
    -> Option<Arc<dyn InputMethodSession>> {
    object.as_any().downcast_ref::<SessionObject>().map(|value| value.0.clone())
}
struct SessionObject(Arc<dyn InputMethodSession>);
impl crate::native_message::RustMessageObject for SessionObject {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.0.object_token() }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.0.to_string_utf16().map(Some)
    }
    // InputMethodSession does not implement Parcelable. The original Message
    // owner rejects it at the original obj position after writing its scalars.
}
