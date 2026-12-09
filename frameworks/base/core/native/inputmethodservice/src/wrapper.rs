// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethodWrapper. Each bind constructs a wrapper with its own
//! HandlerCaller on the same main Looper, and weak views of the resident IME
//! interfaces. No second service, Looper, Binder registry or readiness state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_abstract_input_method_service::cancellation_group::CancellationGroup;
use crate::native_abstract_input_method_service::input_method::SessionCallback;
use crate::native_abstract_input_method_service::internal::RemoteInputConnection;
use crate::native_abstract_input_method_service::references::{InputMethodReference, InputMethodServiceInternalReference,
    WeakInputMethodReference, WeakInternalReference};
use crate::native_abstract_input_method_service::session::InputMethodSession;
use crate::native_abstract_input_method_service::session_wrapper::SessionWrapper;
use binder::{Interface, SpIBinder, Strong};
use native_application_abi::SourceLease;
use crate::native_context_theme_wrapper::ApplicationContextReference;
use crate::native_framework_input_channel::InputChannel;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_caller::{Callback, HandlerCaller};
use native_message_client::Message;
use crate::native_some_args::SomeArgs;
use once_cell::sync::OnceCell;
use crate::native_input_binding::InputBinding;
use crate::native_input_method_interface::{BnInputMethod, IInputMethod, InitParams, SoftInputRequest, StartInputParams};
use std::sync::{Arc, Mutex};

const TAG: &str = "InputMethodWrapper";
const SHOW_SOFT_INPUT: i32 = 60;
const HIDE_SOFT_INPUT: i32 = 70;
const UPDATE_TOOL_TYPE: i32 = 140;
fn native_failure(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn log(priority: i32, message: &[u16]) {
    crate::native_log_output::record_utf16(crate::native_log_output::MAIN, priority,
        &TAG.to_utf16_vec(), message);
}
fn log_text(priority: i32, message: &str) { log(priority, &message.to_utf16_vec()); }

struct Fields {
    target: WeakInternalReference,
    context: OnceCell<Option<ApplicationContextReference>>,
    caller: OnceCell<HandlerCaller>,
    input_method: OnceCell<Option<WeakInputMethodReference>>,
    target_sdk: OnceCell<i32>,
    cancellation_group: Mutex<Option<Arc<CancellationGroup>>>,
}
fn operation(what: i32) -> &'static str { match what {
    10 => "DO_INITIALIZE_INTERNAL", 20 => "DO_SET_INPUT_CONTEXT", 30 => "DO_UNSET_INPUT_CONTEXT",
    32 => "DO_START_INPUT", 35 => "DO_ON_NAV_BUTTON_FLAGS_CHANGED",
    40 => "DO_CREATE_SESSION", 45 => "DO_SET_SESSION_ENABLED",
    SHOW_SOFT_INPUT => "DO_SHOW_SOFT_INPUT", HIDE_SOFT_INPUT => "DO_HIDE_SOFT_INPUT",
    UPDATE_TOOL_TYPE => "DO_UPDATE_TOOL_TYPE", _ => "UNKNOWN",
} }
fn cast_failure() -> CallbackFailure { native_failure("IInputMethodWrapper original Message.obj class capability mismatch") }
fn some_args(message: &Message) -> Result<Option<Arc<SomeArgs>>, CallbackFailure> {
    unsafe { crate::native_message::rust_object(message.as_raw()) }.map(|value|
        SomeArgs::from_message_object(value.as_ref()).ok_or_else(cast_failure)).transpose()
}
fn arg<T: std::any::Any + Send + Sync>(args: &SomeArgs, index: usize)
    -> Result<Option<Arc<T>>, CallbackFailure> {
    args.with_fields(|fields| fields.objects[index].clone())
        .map(|value| value.downcast::<T>().map_err(|_| cast_failure())).transpose()
}
fn two_args(first: Option<crate::native_some_args::Object>, second: Option<crate::native_some_args::Object>) -> Arc<SomeArgs> {
    let args = SomeArgs::obtain();
    let retired = args.with_fields(|fields| [std::mem::replace(&mut fields.objects[0], first),
        std::mem::replace(&mut fields.objects[1], second)]);
    drop(retired);
    args
}
impl Fields {
    fn caller(&self) -> &HandlerCaller { self.caller.get().expect("original final HandlerCaller initialized") }
    fn group(&self) -> Option<Arc<CancellationGroup>> {
        self.cancellation_group.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn set_group(&self, group: Option<Arc<CancellationGroup>>) {
        let retired = std::mem::replace(&mut *self.cancellation_group.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), group);
        drop(retired);
    }
    fn send(self: &Arc<Self>, what: i32, arg1: i32,
        object: Option<Arc<dyn crate::native_message::RustMessageObject>>) -> Result<(), CallbackFailure> {
        let message = self.caller().obtain_message(what, arg1, 0);
        unsafe { crate::native_message::set_rust_object(message.as_raw(), object); }
        self.caller().execute_or_send_message(&message, SourceLease::Rust(self.clone()))
    }
}
impl Callback for Fields {
    fn execute_message(&self, message: &Message) -> Result<(), CallbackFailure> {
        // Original executeMessage reads both weak referents before inspecting msg.what.
        let input_method = self.input_method.get().expect("original mInputMethod initialized")
            .as_ref().and_then(WeakInputMethodReference::upgrade);
        let target = self.target.upgrade();
        let mut args = None;
        let result = (|| {
            let what = message.scalars().what;
            let visibility = matches!(what, SHOW_SOFT_INPUT | HIDE_SOFT_INPUT);
            if !matches!(what, 10 | 20 | 30 | 32 | 35 | 40 | 45 | UPDATE_TOOL_TYPE) && !visibility {
                log_text(5, &format!("Unhandled message code: {what}"));
                return Ok(());
            }
            // The original SomeArgs local survives reentry/obj replacement through
            // its explicit normal/invalid recycle; a callback failure skips that line.
            if matches!(what, 32 | 40) || visibility { args = some_args(message)?; }
            let visibility_request = if visibility {
                let args = args.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Some(arg::<SoftInputRequest>(args, 0)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?)
            } else { None };
            if input_method.is_none() || target.is_none()
                || target.as_ref().map_or(false, |target| target.is_service_destroyed()) {
                let mut text = format!("Ignoring {}, InputMethod:", operation(what))
                    .to_utf16_vec();
                text.extend(match &input_method { Some(value) => value.to_string_utf16()?,
                    None => "null".to_utf16_vec() });
                text.extend(", InputMethodServiceInternal:".encode_utf16());
                text.extend(match &target { Some(value) => value.to_string_utf16()?,
                    None => "null".to_utf16_vec() });
                log(5, &text);
                if let Some(request) = visibility_request.as_ref() {
                    crate::native_ime_tracker::for_logging()?.on_failed(request.stats.as_deref(), 12)?;
                }
                if matches!(what, 32 | 40) || visibility {
                    args.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.recycle()?;
                }
                return Ok(());
            }
            let input_method = input_method.as_ref().expect("original isValid checked receiver");
            let result = match what {
                10 => {
                    let object = unsafe { crate::native_message::rust_object(message.as_raw()) };
                    let params = object.map(|value| InitParams::from_message_object(value.as_ref())
                        .ok_or_else(cast_failure)).transpose()?;
                    input_method.initialize_internal(params)
                },
                20 => {
                    let object = unsafe { crate::native_message::rust_object(message.as_raw()) }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let binding = InputBinding::from_message_object(object.as_ref()).ok_or_else(cast_failure)?;
                    input_method.bind_input(binding)
                },
                30 => input_method.unbind_input(),
                32 => {
                    let args = args.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let connection = arg::<RemoteInputConnection>(args, 0)?;
                    let params = arg::<StartInputParams>(args, 1)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    input_method.dispatch_start_input(connection, params)
                },
                35 => input_method.on_nav_button_flags_changed(message.scalars().arg1),
                40 => {
                    let args = args.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let channel = arg::<InputChannel>(args, 0)?;
                    let callback = arg::<Strong<dyn crate::native_input_method_interface::session_callback::IInputMethodSessionCallback>>(args, 1)?;
                    input_method.create_session(Arc::new(SessionCallbackWrapper {
                        context: self.context.get().expect("original mContext initialized").clone(), channel,
                        callback: callback.map(|callback| (*callback).clone()) }))
                },
                45 => {
                    let object = unsafe { crate::native_message::rust_object(message.as_raw()) }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let session = crate::native_abstract_input_method_service::session::from_message_object(object.as_ref()).ok_or_else(cast_failure)?;
                    input_method.set_session_enabled(session, message.scalars().arg1 != 0)
                },
                SHOW_SOFT_INPUT | HIDE_SOFT_INPUT => {
                    let request = visibility_request.as_ref().expect("visibility request decoded");
                    crate::native_ime_tracker::for_logging()?.on_progress(request.stats.as_deref(), 12)?;
                    input_method.set_soft_input_visibility(what == SHOW_SOFT_INPUT, request)
                },
                UPDATE_TOOL_TYPE => input_method.update_editor_tool_type(message.scalars().arg1),
                _ => unreachable!("selected original wrapper message"),
            };
            if result.is_ok() && (matches!(what, 32 | 40) || visibility) {
                args.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.recycle()?;
            }
            result
        })();
        // Same original Message, captured SomeArgs and BOTH promoted referents
        // remain alive through foreign release RETURN.
        result
    }
}

struct InputMethodWrapper { fields: Arc<Fields> }
impl Interface for InputMethodWrapper {}
impl IInputMethod for InputMethodWrapper {
    fn set_soft_input_visibility(&self, show: bool, request: SoftInputRequest)
        -> Result<(), CallbackFailure> {
        crate::native_ime_tracker::for_logging()?.on_progress(request.stats.as_deref(), 11)?;
        let what = if show { SHOW_SOFT_INPUT } else { HIDE_SOFT_INPUT };
        let args = two_args(Some(Arc::new(request) as crate::native_some_args::Object), None);
        self.fields.send(what, 0, Some(args.message_object()))
    }
    fn update_editor_tool_type(&self, tool_type: i32) -> Result<(), CallbackFailure> {
        self.fields.send(UPDATE_TOOL_TYPE, tool_type, None)
    }
    fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        self.fields.send(35, flags, None)
    }
    fn is_proxy(&self) -> bool { false }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    fn initialize_internal(&self, params: Option<InitParams>) -> Result<(), CallbackFailure> {
        self.fields.send(10, 0, params.map(|params| InitParams::message_object(Arc::new(params))))
    }
    fn bind_input(&self, binding: Option<Arc<InputBinding>>) -> Result<(), CallbackFailure> {
        if self.fields.group().is_some() { log_text(6, "bindInput must be paired with unbindInput."); }
        let group = CancellationGroup::new();
        // Original assignment precedes binding dereference/connection creation.
        self.fields.set_group(Some(group.clone()));
        let binding = binding.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let connection = RemoteInputConnection::new(self.fields.target.clone(),
            binding.connection_token().cloned(), group)?;
        let binding = Arc::new(InputBinding::with_connection(Some(connection), &binding));
        self.fields.send(20, 0, Some(InputBinding::message_object(binding)))
    }
    fn unbind_input(&self) -> Result<(), CallbackFailure> {
        if let Some(group) = self.fields.group() {
            group.cancel_all()?;
            // Original clear happens only after cancelAll's normal completion.
            self.fields.set_group(None);
        } else { log_text(6, "unbindInput must be paired with bindInput."); }
        self.fields.send(30, 0, None)
    }
    fn start_input(&self, params: Option<StartInputParams>) -> Result<(), CallbackFailure> {
        let group = match self.fields.group() { Some(group) => group, None => {
            log_text(6, "startInput must be called after bindInput.");
            let group = CancellationGroup::new();
            self.fields.set_group(Some(group.clone()));
            group
        } };
        let params = params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        params.editor_info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .make_compatible(*self.fields.target_sdk.get().expect("original target SDK initialized"));
        let connection = params.remote_input_connection.as_ref().map(|connection|
            RemoteInputConnection::new(self.fields.target.clone(), Some(connection.clone()), group))
            .transpose()?;
        let args = two_args(connection.map(|value| value as crate::native_some_args::Object),
            Some(Arc::new(params) as crate::native_some_args::Object));
        self.fields.send(32, 0, Some(args.message_object()))
    }
    fn create_session(&self, channel: Option<Arc<InputChannel>>, callback: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let callback = callback.map(crate::native_input_method_interface::session_callback::from_binder)
            .transpose().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let args = two_args(channel.map(|value| value as crate::native_some_args::Object),
            callback.map(|value| Arc::new(value) as crate::native_some_args::Object));
        self.fields.send(40, 0, Some(args.message_object()))
    }
    fn set_session_enabled(&self, session: Option<Strong<dyn crate::native_input_method_session::IInputMethodSession>>,
        enabled: bool) -> Result<(), CallbackFailure> {
        // Java null casts successfully, then the method dereference throws NPE;
        // only a real wrong-class value enters the original ClassCast catch.
        let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(wrapper) = session.as_any().downcast_ref::<SessionWrapper>() else {
            let message = format!("{} cannot be cast to {}", session.native_class_name(),
                std::any::type_name::<SessionWrapper>()).to_utf16_vec();
            let original = native_throwable_sdk::class_cast_message(Some(&message));
            let mut message = "Incoming session not of correct type: ".to_utf16_vec();
            message.extend(session.to_string_utf16()?);
            let readout = native_throwable_sdk::borrowed_readout(&original)
                .ok_or_else(|| native_failure("ClassCastException has no original readout"))?;
            // SAFETY: actual original exception/cause allocation retained in
            // original through the complete shared Log.printlns operation.
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                &TAG.to_utf16_vec(), &message, readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            return Ok(());
        };
        let Some(internal) = wrapper.internal_session() else {
            let mut message = "Session is already finished: ".to_utf16_vec();
            message.extend(session.to_string_utf16()?);
            log(5, &message);
            return Ok(());
        };
        self.fields.send(45, i32::from(enabled), Some(crate::native_abstract_input_method_service::session::message_object(internal)))
    }
}

struct SessionCallbackWrapper {
    context: Option<ApplicationContextReference>,
    channel: Option<Arc<InputChannel>>,
    callback: Option<Strong<dyn crate::native_input_method_interface::session_callback::IInputMethodSessionCallback>>,
}
impl SessionCallback for SessionCallbackWrapper {
    fn session_created(&self, session: Option<Arc<dyn InputMethodSession>>) -> Result<(), CallbackFailure> {
        let result = (|| {
            let wrapper = if let Some(session) = session {
                Some(crate::native_abstract_input_method_service::session_wrapper::new(self.context.as_ref(), session, self.channel.clone())?)
            } else {
                if let Some(channel) = &self.channel { channel.dispose(); }
                None
            };
            self.callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .session_created(wrapper)
        })();
        match result {
            Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => Ok(()),
            result => result,
        }
    }
}

/// Original constructor order: weak target, application Context, async
/// HandlerCaller, weak InputMethod, then a SECOND getContext/targetSdk query.
pub(crate) fn new(target: Option<InputMethodServiceInternalReference>,
    input_method: Option<InputMethodReference>) -> Result<Strong<dyn IInputMethod>, CallbackFailure> {
    let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let fields = Arc::new(Fields { target: target.inward_binding(), context: OnceCell::new(),
        caller: OnceCell::new(), input_method: OnceCell::new(), target_sdk: OnceCell::new(),
        cancellation_group: Mutex::new(None) });
    let context = target.context()?.application_context()?;
    assert!(fields.context.set(context).is_ok(), "original mContext assigned once");
    let callback: Arc<dyn Callback> = fields.clone();
    let caller = HandlerCaller::new(None, || fields.context.get().expect("mContext assigned")
        .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .inherited_base.main_looper_queue()?.ok_or_else(native_throwable_sdk::null_pointer_failure),
        Arc::downgrade(&callback), true)?;
    assert!(fields.caller.set(caller).is_ok(), "original mCaller assigned once");
    assert!(fields.input_method.set(input_method.as_ref().map(InputMethodReference::inward_binding)).is_ok(),
        "original mInputMethod assigned once");
    let target_sdk = target.context()?.target_sdk_version()?;
    assert!(fields.target_sdk.set(target_sdk).is_ok(), "original target SDK assigned once");
    Ok(BnInputMethod::new_binder(InputMethodWrapper { fields }, binder::BinderFeatures::default()))
}
