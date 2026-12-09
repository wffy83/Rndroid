// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethod virtual receiver, separate from its IInputMethod Binder wrapper.
use crate::native_abstract_input_method_service::internal::RemoteInputConnection;
use crate::native_abstract_input_method_service::session::InputMethodSession;
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_interface::{InitParams, SoftInputRequest, StartInputParams};
use std::sync::Arc;

/// Original InputMethod.SessionCallback. The wrapper owns its same nullable
/// channel/callback; a concrete session is created only by the real IME factory.
pub trait SessionCallback: Send + Sync {
    /// Original nullable sessionCreated.
    fn session_created(&self, session: Option<Arc<dyn InputMethodSession>>) -> Result<(), CallbackFailure>;
}

/// Real concrete IME InputMethod implementation. There are no successful default
/// methods; a missing onCreate/onBind/session implementation is not readiness.
pub trait InputMethod: Send + Sync {
    /// Show or hide through the real InputMethodImpl on its main Looper.
    fn set_soft_input_visibility(&self, show: bool, request: &SoftInputRequest)
        -> Result<(), CallbackFailure>;
    /// Original editor tool type callback.
    fn update_editor_tool_type(&self, tool_type: i32) -> Result<(), CallbackFailure>;
    /// Original virtual Object.toString over this same receiver allocation.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original initializeInternal.
    fn initialize_internal(&self, params: Option<Arc<InitParams>>) -> Result<(), CallbackFailure>;
    /// Original bindInput receives the wrapper's new binding with its local connection.
    fn bind_input(&self, binding: Arc<crate::native_input_binding::InputBinding>) -> Result<(), CallbackFailure>;
    /// Original unbindInput is distinct from wrapper cancellation.
    fn unbind_input(&self) -> Result<(), CallbackFailure>;
    /// Original dispatchStartInput retains the same mutable EditorInfo in params.
    fn dispatch_start_input(&self, connection: Option<Arc<RemoteInputConnection>>, params: Arc<StartInputParams>)
        -> Result<(), CallbackFailure>;
    /// Original InputMethodImpl navigation flags callback on the same Service main owner.
    fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure>;
    /// Original createSession calls the real virtual session factory/callback.
    fn create_session(&self, callback: Arc<dyn SessionCallback>) -> Result<(), CallbackFailure>;
    /// Original setSessionEnabled uses the same AbstractInputMethodSessionImpl object.
    fn set_session_enabled(&self, session: Arc<dyn InputMethodSession>, enabled: bool)
        -> Result<(), CallbackFailure>;
}
