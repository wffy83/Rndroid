// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ClientState/ClientDeathRecipient, typed client callbacks and session roots.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use native_framework::{native_binder_death, native_handler_runtime, native_input_binding,
    native_framework_input_channel};
use binder::{SpIBinder, Strong};
use native_framework::native_input_method_client_interface::IInputMethodClient;
use native_binder_death::BinderDeathRecipient;
use native_handler_runtime::Handler;
use std::sync::{Arc, Mutex, Weak};

/// Original stateless IInputMethodClientInvoker constructor. Local callbacks use the
/// supplied IMMS Handler; remote callbacks retain their actual oneway Binder transport.
// The same wrapper is retained by its original direct/posted client callbacks.
#[allow(dead_code)]
pub(super) struct InputMethodClientInvoker {
    pub(super) target: Strong<dyn IInputMethodClient>,
    pub(super) is_proxy: bool,
    pub(super) handler: Option<Handler>,
}
#[derive(Clone, Copy)]
enum ClientActivation { Legacy, Interactive }

impl InputMethodClientInvoker {
    pub(super) fn report_fullscreen_mode(self: &Arc<Self>, fullscreen: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.is_proxy { return self.report_fullscreen_mode_internal(fullscreen); }
        struct Fullscreen { invoker: Arc<InputMethodClientInvoker> }
        impl native_handler_runtime::TypedEventDispatcher<bool> for Fullscreen {
            fn dispatch(&self, _: bool) { unreachable!("original failure-returning dispatch") }
            fn try_dispatch(&self, fullscreen: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
                self.invoker.report_fullscreen_mode_internal(fullscreen)
            }
        }
        let handler = self.handler.as_ref().expect("original non-proxy invoker has supplied Handler");
        match handler.typed(Arc::new(Fullscreen { invoker: self.clone() })).send(fullscreen,
            native_handler_runtime::MessageOptions { callback_token: Some(native_handler_runtime::CallbackToken::new()),
                ..native_handler_runtime::MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }
    fn report_fullscreen_mode_internal(&self, fullscreen: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match self.target.report_fullscreen_mode(fullscreen) {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) { return Ok(()); }
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodClientInvoker RemoteException readout"))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &"IPC failed at IInputMethodClientInvoker#reportFullscreenModeInternal".to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|error|
                        native_framework::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())
            },
            result => result,
        }
    }
    pub(super) fn on_bind_method(self: &Arc<Self>, result: Arc<native_framework::native_input_bind_result::InputBindResult>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.is_proxy { return self.on_bind_method_internal(&result); }
        struct Bind { invoker: Arc<InputMethodClientInvoker> }
        impl native_handler_runtime::TypedEventDispatcher<Arc<native_framework::native_input_bind_result::InputBindResult>> for Bind {
            fn dispatch(&self, _: Arc<native_framework::native_input_bind_result::InputBindResult>) {
                unreachable!("original failure-returning dispatch")
            }
            fn try_dispatch(&self, result: Arc<native_framework::native_input_bind_result::InputBindResult>)
                -> Result<(), native_handler_runtime::CallbackFailure> {
                self.invoker.on_bind_method_internal(&result)
            }
        }
        let handler = self.handler.as_ref().expect("original non-proxy invoker has supplied Handler");
        match handler.typed(Arc::new(Bind { invoker: self.clone() })).send(result,
            native_handler_runtime::MessageOptions { callback_token: Some(native_handler_runtime::CallbackToken::new()),
                ..native_handler_runtime::MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }
    fn on_bind_method_internal(&self, result: &Arc<native_framework::native_input_bind_result::InputBindResult>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        struct ChannelFinally<'a> {
            result: &'a native_framework::native_input_bind_result::InputBindResult,
            is_proxy: bool,
        }
        impl Drop for ChannelFinally<'_> {
            fn drop(&mut self) {
                if let Some(channel) = &self.result.channel {
                    if self.is_proxy { channel.dispose(); }
                }
            }
        }
        let _finally = ChannelFinally { result, is_proxy: self.is_proxy };
        match self.target.on_bind_method(Some(result.clone())) {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) { return Ok(()); }
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodClientInvoker RemoteException readout"))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &"IPC failed at IInputMethodClientInvoker#onBindMethodInternal".to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|error|
                        native_framework::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())
            },
            result => result,
        }
    }
    pub(super) fn new(target: Strong<dyn IInputMethodClient>, handler: &Handler) -> Self {
        // A local Binder without a matching local interface still yields the
        // generated proxy. Keep this same mTarget for every internal call.
        let is_proxy = target.is_proxy();
        Self { target, is_proxy, handler: (!is_proxy).then(|| handler.clone()) }
    }
    pub(super) fn on_unbind_method(self: &Arc<Self>, sequence: i32, reason: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.is_proxy { return self.on_unbind_method_internal(sequence, reason); }
        struct Unbind { invoker: Arc<InputMethodClientInvoker> }
        impl native_handler_runtime::TypedEventDispatcher<(i32, i32)> for Unbind {
            fn dispatch(&self, _: (i32, i32)) { unreachable!("original failure-returning dispatch") }
            fn try_dispatch(&self, (sequence, reason): (i32, i32))
                -> Result<(), native_handler_runtime::CallbackFailure> {
                self.invoker.on_unbind_method_internal(sequence, reason)
            }
        }
        let handler = self.handler.as_ref().expect("original non-proxy invoker has supplied Handler");
        match handler.typed(Arc::new(Unbind { invoker: self.clone() })).send((sequence, reason),
            native_handler_runtime::MessageOptions { callback_token: Some(native_handler_runtime::CallbackToken::new()),
                ..native_handler_runtime::MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }
    fn on_unbind_method_internal(&self, sequence: i32, reason: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match self.target.on_unbind_method(sequence, reason) {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) { return Ok(()); }
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodClientInvoker RemoteException readout"))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &"IPC failed at IInputMethodClientInvoker#onUnbindMethodInternal".to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|result|
                        native_framework::native_log_wtf::LogPrintFailure::from(result).into_callback_failure())
            }
            result => result,
        }
    }
    pub(super) fn set_active(self: &Arc<Self>, active: bool, fullscreen: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.send_activation(ClientActivation::Legacy, active, fullscreen)
    }

    pub(super) fn set_interactive(self: &Arc<Self>, interactive: bool, fullscreen: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.send_activation(ClientActivation::Interactive, interactive, fullscreen)
    }

    fn send_activation(self: &Arc<Self>, operation: ClientActivation, active: bool, fullscreen: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.is_proxy { return self.send_activation_internal(operation, active, fullscreen); }
        struct Activation { invoker: Arc<InputMethodClientInvoker>, operation: ClientActivation }
        impl native_handler_runtime::TypedEventDispatcher<(bool, bool)> for Activation {
            fn dispatch(&self, _: (bool, bool)) { unreachable!("original failure-returning dispatch") }
            fn try_dispatch(&self, (active, fullscreen): (bool, bool))
                -> Result<(), native_handler_runtime::CallbackFailure> {
                self.invoker.send_activation_internal(self.operation, active, fullscreen)
            }
        }
        let handler = self.handler.as_ref().expect("original non-proxy invoker has supplied Handler");
        match handler.typed(Arc::new(Activation { invoker: self.clone(), operation })).send((active, fullscreen),
            native_handler_runtime::MessageOptions { callback_token: Some(native_handler_runtime::CallbackToken::new()),
                ..native_handler_runtime::MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }

    fn send_activation_internal(&self, operation: ClientActivation, active: bool, fullscreen: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = match operation {
            ClientActivation::Legacy => self.target.set_active(active, fullscreen),
            ClientActivation::Interactive => self.target.set_interactive(active, fullscreen),
        };
        match result {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                if native_framework::native_binder_death::is_dead_object_callback_failure(&failure) { return Ok(()); }
                let method = match operation {
                    ClientActivation::Legacy => "setActiveInternal",
                    ClientActivation::Interactive => "setInteractiveInternal",
                };
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| crate::input_method::boundary("IInputMethodClientInvoker RemoteException readout"))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"InputMethodManagerService".to_utf16_vec(),
                    &format!("IPC failed at IInputMethodClientInvoker#{method}").to_utf16_vec(),
                    original) }.map(|_| ()).map_err(|result|
                        native_framework::native_log_wtf::LogPrintFailure::from(result).into_callback_failure())
            }
            result => result,
        }
    }
}

/// Same original SessionState. The resident client back edge is inward; every
/// escaping reference below retains the original whole ClientState allocation.
pub(super) struct SessionState {
    pub(super) client: Weak<ClientState>,
    pub(super) method: Arc<crate::input_method::method_invoker::InputMethodInvoker>,
    pub(super) session: Mutex<Option<Strong<dyn native_framework::native_input_method_session::IInputMethodSession>>>,
    pub(super) channel: Mutex<Option<Arc<native_framework_input_channel::InputChannel>>>,
}
/// Original outward SessionState references retain mClient without introducing
/// a permanent ClientState.mCurSession -> ClientState strong ownership ring.
#[derive(Clone)]
pub(super) struct SessionReference {
    pub(super) state: Arc<SessionState>,
    // Outward references keep mClient's whole allocation through dispatch,
    // failure and final release; reading a member is not needed for this root.
    #[allow(dead_code)]
    pub(super) client: Arc<ClientState>,
}
impl SessionReference {
    pub(super) fn new(client: Arc<ClientState>, state: Arc<SessionState>) -> Self {
        debug_assert!(Weak::ptr_eq(&state.client, &Arc::downgrade(&client)));
        Self { state, client }
    }
}
// Preserve original constructor state/roots; subsequent nonempty consumers remain unpaired.
#[allow(dead_code)]
pub(super) struct AccessibilitySessionState {
    pub(super) client: Weak<ClientState>,
    pub(super) id: i32,
    pub(super) session: Option<SpIBinder>,
}
pub(super) type AccessibilitySessionMap = Arc<Mutex<Vec<(i32, Arc<AccessibilitySessionState>)>>>;
pub(super) struct SessionFields {
    pub(super) requested: bool,
    pub(super) accessibility_requested: bool,
    pub(super) current: Option<Arc<SessionState>>,
    pub(super) accessibility: AccessibilitySessionMap,
}

pub(super) struct ClientState {
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) client: Arc<InputMethodClientInvoker>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) fallback_input_connection: SpIBinder,
    pub(super) uid: i32,
    pub(super) pid: i32,
    pub(super) display: i32,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) binding: Arc<native_input_binding::InputBinding>,
    pub(super) death: BinderDeathRecipient,
    pub(super) sessions: Mutex<SessionFields>,
}
impl ClientState {
    pub(super) fn to_string_utf16(&self) -> Vec<u16> {
        format!("ClientState{{{:x} mUid={} mPid={} mSelfReportedDisplayId={}}}",
            self as *const Self as usize as u32, self.uid, self.pid, self.display).to_utf16_vec()
    }
    pub(super) fn new(client: InputMethodClientInvoker, fallback: SpIBinder,
        uid: i32, pid: i32, display: i32, death: BinderDeathRecipient) -> Arc<Self> {
        let binding = Arc::new(native_input_binding::InputBinding::new_without_connection(fallback.clone(), uid, pid));
        Arc::new(Self { client: Arc::new(client), fallback_input_connection: fallback, uid, pid, display,
            binding, death, sessions: Mutex::new(SessionFields {
                requested: false, accessibility_requested: false, current: None,
                accessibility: Arc::new(Mutex::new(Vec::new())),
            }) })
    }
}

/// Original mClients ArrayMap: hash-order traversal, actual Binder equality and collision
/// insertion order. There is no UID/display replica or global client identity registry.
#[derive(Default)]
pub(super) struct Clients(Vec<(SpIBinder, Arc<ClientState>)>);
impl Clients {
    pub(super) fn len(&self) -> usize { self.0.len() }
    pub(super) fn value_at(&self, index: usize) -> Option<Arc<ClientState>> {
        self.0.get(index).map(|(_, state)| state.clone())
    }
    pub(super) fn get(&self, client: &SpIBinder) -> Option<Arc<ClientState>> {
        self.0.iter().find(|(key, _)| key == client).map(|(_, state)| state.clone())
    }
    pub(super) fn values(&self) -> impl Iterator<Item = &Arc<ClientState>> {
        self.0.iter().map(|(_, state)| state)
    }
    pub(super) fn put(&mut self, client: SpIBinder, state: Arc<ClientState>) -> Option<Arc<ClientState>> {
        if let Some((_, existing)) = self.0.iter_mut().find(|(key, _)| key == &client) {
            return Some(std::mem::replace(existing, state));
        }
        let hash = native_binder_death::object_identity_hash_code(&client);
        let at = self.0.iter().position(|(key, _)|
            native_binder_death::object_identity_hash_code(key) > hash).unwrap_or(self.0.len());
        self.0.insert(at, (client, state));
        None
    }
    pub(super) fn remove(&mut self, client: &SpIBinder) -> Option<Arc<ClientState>> {
        self.0.iter().position(|(key, _)| key == client).map(|index| self.0.remove(index).1)
    }
}
