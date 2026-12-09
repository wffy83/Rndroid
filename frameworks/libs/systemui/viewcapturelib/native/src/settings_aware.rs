// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SettingsAwareViewCapture singleton and observer/SA work ordering.
use super::{lock, missing, CaptureHandle, ViewCapture};
use super::looper_executor::{LooperExecutor, Task};
use native_application_abi::{SharedReference, SourceBinding};
use native_application_client::ApplicationContext;
use native_context_sdk::{Context, ContentObserverChange, ContentUri, NativeContentObserverTransport};
use native_handler_runtime::{CallbackFailure, Handler};
use native_view_client::ConstructorContext;
use std::sync::{Arc, Mutex};

/// Original class statics in the same statically linked view_capture library,
/// owned by the application's actual ClassStatics.
pub struct ViewCaptureStatics { instance: Mutex<Option<Arc<ViewCapture>>>, main: Mutex<Option<LooperExecutor>> }
impl ViewCaptureStatics {
    /// Fresh class statics; INSTANCE is created by the first getInstance.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { instance: Mutex::new(None), main: Mutex::new(None) }))
    }
    fn main_executor(&self) -> Result<LooperExecutor, CallbackFailure> {
        let cached = { lock(&self.main).clone() };
        if let Some(main) = cached { return Ok(main); }
        // Allocating image ClassStatics does not initialize this Java class.
        // The actual first MAIN getInstance initializes MAIN_EXECUTOR before
        // applicationContext/Choreographer/SA HandlerThread construction.
        let main = LooperExecutor::main()?;
        *lock(&self.main) = Some(main.clone());
        Ok(main)
    }
    /// # Safety
    /// Actual selected Launcher getInstance call on MAIN. The original unused
    /// background submit().get() branch is not a new thread/MAIN proxy here.
    /// application_source is this same APP's constructor-issued Application,
    /// not the Activity/code-only source or currentApplication replacement.
    pub unsafe fn get_instance(self: &Arc<Self>, context: &ConstructorContext,
        application_source: &SourceBinding) -> Result<ViewCaptureLease, CallbackFailure> {
        let main = self.main_executor()?;
        let cached = { lock(&self.instance).clone() };
        if let Some(instance) = cached { return Ok(ViewCaptureLease::new(instance)); }
        let issued = context.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = ApplicationContext::from(issued);
        let context = application.into_inward(application_source)?;
        let choreographer = native_choreographer_client::Choreographer::get_instance()?;
        let background = LooperExecutor::create_and_start("SAViewCapture", -2)?;
        let instance = ViewCapture::construct_base(context,
            main, choreographer, background)?;
        // This same Arc covers construction. Escaping work owns its captures;
        // only after the subclass finishes is INSTANCE published.
        instance.initialize_settings()?;
        let old = lock(&self.instance).replace(instance.clone());
        drop(old);
        Ok(ViewCaptureLease::new(instance))
    }
}
/// Outward lease of the same ViewCapture, owning that allocation once.
pub struct ViewCaptureLease { original: Arc<ViewCapture> }
impl ViewCaptureLease {
    fn new(original: Arc<ViewCapture>) -> Self {
        Self { original }
    }
    /// # Safety
    /// Actual same Window and MAIN startup caller, complete result source until
    /// field publication or final release. No work is implicitly cancelled.
    pub unsafe fn start_capture(&self, window: &native_window_client::Window) -> Result<CaptureHandle, CallbackFailure> {
        self.original.start_capture(window)
    }
}

impl ViewCapture {
    pub(crate) fn request_settings_update(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let original = self.clone(); let source = self.source().rooted_shared()?;
        let accepted = source.clone();
        let task = Task::new(move || original.read_settings_bg(&accepted), source);
        self.background.execute(&task)
    }
    fn read_settings_bg(self: &Arc<Self>, admitted_source: &SharedReference) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let context = Context::from_borrowed(application.as_abi());
        let resolver = context.content_resolver().map_err(|original| original.into_callback_failure())?;
        let enabled = native_settings_app_sdk::global_int(&resolver.resolver_client(), "view_capture_enabled", 0)? != 0;
        let same = self.clone(); let source = admitted_source.clone();
        let update = Task::new(move || unsafe { same.enable_or_disable(enabled) }, source);
        self.main.execute(&update)?;
        // This expression follows posting MAIN, including enabled=false on the
        // very first read: it is never folded into a guessed default/no-op.
        let launcher_apps = context.launcher_apps()?;
        let callback = lock(&self.settings).as_ref().expect("callback precedes init work").callback.clone();
        if enabled { launcher_apps.register_dump_callback(Some(&callback)) }
        else { launcher_apps.unregister_dump_callback(Some(&callback)) }
    }
    pub(crate) fn register_settings_observer(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // Preserve contentResolver, Global.getUriFor, Handler(), anonymous
        // ContentObserver construction and register order from the Kotlin call.
        let application = self.context.rooted()?;
        let resolver = Context::from_borrowed(application.as_abi()).content_resolver()
            .map_err(|original| original.into_callback_failure())?;
        let uri = native_settings_app_sdk::global_uri_for("view_capture_enabled");
        let uri = ContentUri::from_uri(&uri).map_err(|original| original.into_callback_failure())?;
        let handler = Handler::new_current()?;
        let weak = Arc::downgrade(self);
        let factory = Arc::new(move || {
            let original = weak.upgrade().ok_or_else(missing)?;
            let changed: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> = Arc::new(move |_| {
                // Original onChange(selfChange) ignores the flag and rereads.
                original.request_settings_update()
            });
            Ok(changed)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(handler, factory, &self.source().rooted()?)
            .map_err(|original| original.into_callback_failure())?;
        resolver.register_content_observer(&uri, false, observer).map_err(|original| original.into_callback_failure())
        // No unregister/quit/observer field is added on close or failed INSTANCE
        // publication: registration and accepted/queued work retain originals.
    }
}
