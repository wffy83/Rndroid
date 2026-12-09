// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcessLifecycleInitializer/LifecycleDispatcher/ProcessLifecycleOwner class fields.
//! Bound-time initialization registers the two real Application callbacks. Future Activity
//! registration and ReportFragment injection remain explicit unpaired consumer boundaries.
use native_androidx_lifecycle_client::{Event, Registry};
use native_application_client::{ActivityEvent, ActivityLifecycleCallbacks, ActivityLifecycleObserver, Application, Reference};
use native_application_abi::SourceBinding;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, Looper,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

/// Distinct original static fields, owned by the same loaded APK class cohort.
pub struct ClassFields {
    dispatcher_initialized: AtomicBool,
    process: OnceCell<Arc<ProcessLifecycleOwner>>,
}
impl ClassFields {
    pub fn new() -> Self { Self { dispatcher_initialized: AtomicBool::new(false),
        process: OnceCell::new() } }
    pub fn initialize(&self, context: &Context, source: &SourceBinding, eagerly_discovered: bool)
        -> Result<Arc<ProcessLifecycleOwner>, CallbackFailure> {
        if !eagerly_discovered {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &concat!("ProcessLifecycleInitializer cannot be initialized lazily. \n",
                    "Please ensure that you have: \n", "<meta-data\n",
                    "    android:name='androidx.lifecycle.ProcessLifecycleInitializer' \n",
                    "    android:value='androidx.startup' /> \n",
                    "under InitializationProvider in your AndroidManifest.xml")
                    .encode_utf16().collect::<Vec<_>>())));
        }
        // Atomic commits BEFORE the original Application lookup/registration; a failure
        // cannot roll it back or register the dispatcher twice during a retry.
        if !self.dispatcher_initialized.swap(true, Ordering::AcqRel) {
            let application = context.application_base().map_err(|error| error.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            register_callback(&application, CallbackKind::Dispatcher, source)?;
        }
        let process = self.process.get_or_init(|| Arc::new(ProcessLifecycleOwner::new())).clone();
        process.attach(context, source)?;
        Ok(process)
    }
}
impl Default for ClassFields { fn default() -> Self { Self::new() } }

pub struct ProcessLifecycleOwner {
    registry: Registry,
    fields: Mutex<Fields>,
    delayed_pause: CallbackToken,
}
struct Fields {
    handler: Option<TypedHandler<Arc<ProcessLifecycleOwner>>>,
    started: i32,
    resumed: i32,
    pause_sent: bool,
    stop_sent: bool,
}
struct DelayedPause;
impl TypedEventDispatcher<Arc<ProcessLifecycleOwner>> for DelayedPause {
    fn dispatch(&self, _: Arc<ProcessLifecycleOwner>) {
        unreachable!("shared Runtime uses original fallible try_dispatch")
    }
    fn try_dispatch(&self, owner: Arc<ProcessLifecycleOwner>) -> Result<(), CallbackFailure> {
        owner.delayed_pause()
    }
}
impl ProcessLifecycleOwner {
    fn new() -> Self {
        Self { registry: Registry::new(), fields: Mutex::new(Fields {
            handler: None, started: 0, resumed: 0, pause_sent: true, stop_sent: true,
        }), delayed_pause: CallbackToken::new() }
    }
    fn attach(self: &Arc<Self>, context: &Context, source: &SourceBinding)
        -> Result<(), CallbackFailure> {
        let queue = Looper::current_queue().ok_or_else(|| {
            let Some(thread) = native_thread_client::Thread::current().java_to_string_utf16() else {
                return boundary("original Handler() Thread.toString capability is unpaired");
            };
            let mut message: Vec<u16> = "Can't create handler inside thread ".encode_utf16().collect();
            message.extend(thread);
            message.extend(" that has not called Looper.prepare()".encode_utf16());
            native_throwable_sdk::runtime_exception_message(Some(&message))
        })?;
        let handler = queue.create_handler(false, false).typed(Arc::new(DelayedPause));
        let retired = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .handler.replace(handler);
        drop(retired);
        // ON_CREATE failure keeps the new Handler and the separate Dispatcher registration.
        self.registry.handle_event(Event::Create)?;
        let application = context.application_base().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        register_callback(&application, CallbackKind::Process(self.clone()), source)
    }
    /// Original ActivityInitializationListener/API29 Activity-local callback body. This
    /// method does not register that future callback or synthesize an Application event.
    pub fn activity_started(&self) -> Result<(), CallbackFailure> {
        let start = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.started = fields.started.wrapping_add(1);
            fields.started == 1 && fields.stop_sent
        };
        if start {
            self.registry.handle_event(Event::Start)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).stop_sent = false;
        }
        Ok(())
    }
    /// Same original count/Registry/Handler order. Only the future Activity-local consumer
    /// may call this; global Application.onActivityResumed is not the original caller.
    pub fn activity_resumed(&self) -> Result<(), CallbackFailure> {
        let pause_sent = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.resumed = fields.resumed.wrapping_add(1);
            if fields.resumed != 1 { return Ok(()); }
            fields.pause_sent
        };
        if pause_sent {
            self.registry.handle_event(Event::Resume)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).pause_sent = false;
        } else {
            let handler = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                .handler.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            handler.handler().remove_callbacks(self.delayed_pause, None);
        }
        Ok(())
    }
    fn activity_paused(self: &Arc<Self>, source: &Reference) -> Result<(), CallbackFailure> {
        let handler = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.resumed = fields.resumed.wrapping_sub(1);
            if fields.resumed != 0 { return Ok(()); }
            fields.handler.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        match handler.send_delayed_with_source(self.clone(), 700, MessageOptions {
            callback_token: Some(self.delayed_pause), ..MessageOptions::default()
        }, source) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original postDelayed false ignored.
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(HandlerError::NullTokenOnSharedHandler) => Err(boundary(
                "ProcessLifecycleOwner original unshared Handler rejected its callback token")),
        }
    }
    fn activity_stopped(&self) -> Result<(), CallbackFailure> {
        { let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.started = fields.started.wrapping_sub(1); }
        self.dispatch_stop_if_needed()
    }
    fn delayed_pause(&self) -> Result<(), CallbackFailure> {
        let pause = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.resumed == 0 { fields.pause_sent = true; true } else { false }
        };
        if pause { self.registry.handle_event(Event::Pause)?; }
        self.dispatch_stop_if_needed()
    }
    fn dispatch_stop_if_needed(&self) -> Result<(), CallbackFailure> {
        let stop = { let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.started == 0 && fields.pause_sent };
        if stop {
            self.registry.handle_event(Event::Stop)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).stop_sent = true;
        }
        Ok(())
    }
}
enum CallbackKind { Dispatcher, Process(Arc<ProcessLifecycleOwner>) }
struct Callback { kind: CallbackKind, source: SourceBinding }
fn register_callback(application: &Application, kind: CallbackKind, source: &SourceBinding)
    -> Result<(), CallbackFailure> {
    let source_root = source.rooted().ok_or_else(|| boundary("lifecycle registration source retired"))?;
    let callback = ActivityLifecycleCallbacks::new(Arc::new(Callback { kind, source: source.clone() }));
    // This same Application holds the callback. Delayed work still acquires its source.
    application.register_activity_lifecycle_callbacks(callback);
    drop(source_root);
    Ok(())
}

impl ActivityLifecycleObserver for Callback {
    fn on_activity_event(&self, event: ActivityEvent, _: &Reference, _: Option<&mut Reference>)
        -> Result<(), CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("lifecycle callback source retired"))?;
        match (&self.kind, event) {
            (CallbackKind::Dispatcher, ActivityEvent::Created) => Err(boundary(
                "LifecycleDispatcher.onActivityCreated ReportFragment injection is not paired")),
            (CallbackKind::Process(_), ActivityEvent::PreCreated) => Err(boundary(
                "ProcessLifecycleOwner.onActivityPreCreated Activity callback registration is not paired")),
            (CallbackKind::Process(owner), ActivityEvent::Paused) => owner.activity_paused(&source),
            (CallbackKind::Process(owner), ActivityEvent::Stopped) => owner.activity_stopped(),
            _ => Ok(()),
        }
    }
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}")))
}
