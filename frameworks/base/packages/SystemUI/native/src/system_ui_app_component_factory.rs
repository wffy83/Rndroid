// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SystemUIAppComponentFactoryBase and SystemUIInitializerFactory's DISTINCT
//! original class fields. This does not supply a placeholder initializer graph.
//! The actual selected InitializerImpl must implement every construction/inject
//! operation below before the SystemUI image can be assembled or run.
use crate::system_ui_application::{ContextInitialization, SystemUIApplication, SystemUIInitializer};
use crate::{context_component_resolver::ContextComponentResolver,
    wallpapers::image_wallpaper::ImageWallpaper};
use crate::reference_component_providers::{ReferenceGlobalProviders, ReferenceSysUIProviders};
use native_application_abi::SourceBinding;
use native_application_client::{Application, ApplicationContext, InwardApplicationContext};
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Looper, MessageQueue};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const INIT_TAG: &str = "SysUIInitializerFactory";

/// Producer-known checked failures from the original init declaration, not an
/// inference from a CallbackFailure message/class-name or an opaque Native error.
pub enum InitializerInitFailure {
    Execution(CallbackFailure),
    Interrupted(CallbackFailure),
    Original(CallbackFailure),
}
impl InitializerInitFailure {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(original) => original,
            Self::Execution(original) | Self::Interrupted(original) => {
                // Preserve the SAME checked cause. An unavailable Native cause
                // is not transformed into an invented Android RuntimeException.
                match native_throwable_sdk::retained_cause(&original) {
                    Some(cause) if !cause.readout.context.is_null() =>
                        native_throwable_sdk::runtime_exception_message_cause(Some(
                            &"Failed to initialize SysUI".encode_utf16().collect::<Vec<_>>()), cause),
                    Some(cause) => {
                        if let Some(release) = cause.release { unsafe { release(cause.context); } }
                        original
                    }
                    None => original,
                }
            }
        }
    }
}

/// Native form of the original abstract Initializer constructor/init and the
/// actual SysUIComponent.inject(factory) call. There are no default/success bodies.
pub trait InitializerImplementation: SystemUIInitializer + Sized + 'static {
    /// Returns the original build-selected initializer class name.
    fn class_name() -> &'static str;
    /// Constructs this original owner object without evaluating unrelated lazy providers.
    fn new(context: InwardApplicationContext,
        dependency_class_fields: Arc<crate::dependency::DependencyClassFields>,
        main_values: native_view_client::MainValueFactory)
        -> Result<Arc<Self>, CallbackFailure>;
    /// Runs the original selected synchronous initialization at this caller.
    fn init(self: &Arc<Self>, from_test: bool) -> Result<(), InitializerInitFailure>;
    /// Injects the same scoped component helper into the actual component factory.
    fn inject_factory(&self, factory: &SystemUIAppComponentFactory<Self>)
        -> Result<(), CallbackFailure>;
}

/// The original two static caches are separate: constructor commit precedes
/// init; fully initialized commit follows the original factory injection. These
/// fields are shared by factory instances of the SAME loaded SystemUI class.
/// The eventual image owns this class-field set, not a Framework global registry.
pub struct SystemUIClassFields<I: InitializerImplementation> {
    constructor_cache: Mutex<Option<Arc<I>>>,
    initialized_cache: Mutex<Option<Arc<I>>>,
    // Weak handle to the original Application constructor result. The Provider's
    // attach-time initializer needs its MAIN value issuer before Application.onCreate.
    // Services still require the published allocation identity set at onCreate.
    application: Mutex<Option<crate::system_ui_service::ServiceApplication>>,
    // Original provider fields, not a diagnostic replacement Root/Initializer.
    // Never stored in the original fully-initialized class cache above.
    wallpaper_diagnostic_providers: Mutex<Option<Arc<ReferenceSysUIProviders>>>,
    assert: OnceCell<MainThreadAssert>,
    startup: Arc<native_androidx_startup_runtime::ClassFields>,
    process: Arc<native_androidx_lifecycle_process::ClassFields>,
    // Original Dependency.sDependency belongs to this SAME loaded APP cohort.
    // It is separate from both Initializer class caches and has no Framework
    // registry or strong Application back-edge.
    dependency: Arc<crate::dependency::DependencyClassFields>,
    // Weak class publication shares the actual Application/factory-owned fields.
    publication: Option<&'static SystemUIClassFieldsPublication<I>>,
}
impl<I: InitializerImplementation> SystemUIClassFields<I> {
    pub(crate) fn dependency(&self) -> &crate::dependency::DependencyClassFields { &self.dependency }

    /// Constructs this original owner object without evaluating unrelated lazy providers.
    pub fn new() -> Self {
        Self { constructor_cache: Mutex::new(None), initialized_cache: Mutex::new(None),
            application: Mutex::new(None),
            wallpaper_diagnostic_providers: Mutex::new(None),
            assert: OnceCell::new(), startup: Arc::new(native_androidx_startup_runtime::ClassFields::new()),
            process: Arc::new(native_androidx_lifecycle_process::ClassFields::new()),
            dependency: crate::dependency::DependencyClassFields::new(), publication: None }
    }
}
impl<I: InitializerImplementation> Default for SystemUIClassFields<I> {
    fn default() -> Self { Self::new() }
}
/// Original class-cohort publication in the actual SystemUI image. The Application
/// callback/factory holds the SAME fields strongly; the publication itself must not
/// permanently root its cached initializer or its own image through a static Arc.
pub struct SystemUIClassFieldsPublication<I: InitializerImplementation> {
    fields: Mutex<Option<Weak<SystemUIClassFields<I>>>>,
}
impl<I: InitializerImplementation> SystemUIClassFieldsPublication<I> {
    /// Constructs this original owner object without evaluating unrelated lazy providers.
    pub const fn new() -> Self { Self { fields: Mutex::new(None) } }
    /// Same loaded-class generation, including partial constructor/injection commits.
    pub fn for_application_constructor(&'static self) -> Arc<SystemUIClassFields<I>> {
        let mut publication = lock(&self.fields);
        if let Some(fields) = publication.as_ref().and_then(Weak::upgrade) { return fields; }
        let mut fields = SystemUIClassFields::new();
        fields.publication = Some(self);
        let fields = Arc::new(fields);
        *publication = Some(Arc::downgrade(&fields));
        fields
    }
    /// After LoadedApk's actual Application publication, Service/Provider may only
    /// retain these fields. A vanished cohort is not re-created from an image lease.
    pub fn retain_existing(&self) -> Option<Arc<SystemUIClassFields<I>>> {
        lock(&self.fields).as_ref().and_then(Weak::upgrade)
    }
}
impl<I: InitializerImplementation> Default for SystemUIClassFieldsPublication<I> {
    fn default() -> Self { Self::new() }
}
impl<I: InitializerImplementation> Drop for SystemUIClassFields<I> {
    fn drop(&mut self) {
        if let Some(publication) = self.publication {
            let retired = {
                let mut published = lock(&publication.fields);
                if published.as_ref().map_or(false, |fields|
                    std::ptr::eq(fields.as_ptr(), self)) { published.take() } else { None }
            };
            // Retire only the weak publication before ordinary cache-field destruction.
            drop(retired);
        }
    }
}

/// Original SystemUIAppComponentFactory owner representation.
pub struct SystemUIAppComponentFactory<I: InitializerImplementation> {
    class_fields: Arc<SystemUIClassFields<I>>,
    component_helper: Mutex<Option<Arc<ContextComponentResolver>>>,
}
impl<I: InitializerImplementation> SystemUIAppComponentFactory<I> {
    /// Constructs this original owner object without evaluating unrelated lazy providers.
    pub fn new(class_fields: Arc<SystemUIClassFields<I>>) -> Arc<Self> {
        Arc::new(Self { class_fields, component_helper: Mutex::new(None) })
    }
    /// Original super.instantiateProviderCompat result. InitializationProvider is NOT a
    /// ContextInitializer and receives no injected SysUI initializer callback or graph build.
    pub fn instantiate_initialization_provider(&self)
        -> Result<crate::startup_provider::InitializationProvider, CallbackFailure> {
        crate::startup_provider::InitializationProvider::new(
            self.class_fields.startup.clone(), self.class_fields.process.clone())
    }

    /// Original SysUIComponent.inject assignment. Resolving a Service must not
    /// run the provider while setting this actual helper field.
    pub fn set_component_helper(&self, helper: Arc<ContextComponentResolver>) {
        let retired = lock(&self.component_helper).replace(helper);
        drop(retired);
    }

    /// Selected original instantiateServiceCompat path. A fresh factory may
    /// repeat injection from the initialized class cache; it does not construct
    /// or initialize a replacement graph when that cache is genuinely null.
    pub fn instantiate_image_wallpaper(&self) -> Result<Arc<ImageWallpaper>, CallbackFailure> {
        self.component_helper()?.resolve_image_wallpaper()
    }

    pub(crate) fn instantiate_system_ui_service(&self)
        -> Result<crate::system_ui_service::SystemUIService, CallbackFailure> {
        self.component_helper()?.resolve_system_ui_service()
    }

    pub(crate) fn instantiate_keyguard_service(&self)
        -> Result<crate::keyguard_service::KeyguardService, CallbackFailure> {
        self.component_helper()?.resolve_keyguard_service()
    }

    pub(crate) fn instantiate_doze_service(&self)
        -> Result<Arc<crate::doze_service::DozeService>, CallbackFailure> {
        self.component_helper()?.resolve_doze_service()
    }

    pub(crate) fn auxiliary_dump_handler(&self)
        -> Result<Arc<crate::dump_handler::DumpHandler>, CallbackFailure> {
        self.component_helper()?.resolve_auxiliary_dump_handler()
    }

    pub(crate) fn service_application(&self)
        -> Result<crate::system_ui_service::ServiceApplication, CallbackFailure> {
        // Also evaluate the original resolver injection before falling back to
        // the parameterless SystemUISecondaryUserService constructor.
        self.component_helper()?;
        lock(&self.class_fields.application).as_ref()
            .filter(|application| application.allocation_identity != 0)
            .cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn component_helper(&self) -> Result<Arc<ContextComponentResolver>, CallbackFailure> {
        if lock(&self.component_helper).is_none() {
            let diagnostic = lock(&self.class_fields.wallpaper_diagnostic_providers).clone();
            if let Some(providers) = diagnostic {
                self.set_component_helper(providers.component_resolver()?);
            }
            let initialized = lock(&self.class_fields.initialized_cache).clone();
            if let Some(initialized) = initialized { initialized.inject_factory(self)?; }
        }
        // The original failed lateinit access has its own Kotlin declaration.
        // Until that selected constructor is paired, do not fabricate an NPE,
        // RuntimeException or successful absent provider from this missing field.
        lock(&self.component_helper).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "NativeBoundary: original componentHelper uninitialized-property failure is unpaired")))
    }

    /// The selected SystemUIApplication constructor is the actual superclass
    /// factory result; no class-name test fabricates a ContextInitializer.
    pub fn instantiate_application(self: &Arc<Self>, base: Application)
        -> Result<Arc<SystemUIApplication>, CallbackFailure> {
        let application = SystemUIApplication::new(base)?;
        let retired = lock(&self.class_fields.application).replace(
            crate::system_ui_service::ServiceApplication {
                application: Arc::downgrade(&application),
                allocation_identity: 0,
            });
        drop(retired);
        let factory = self.clone();
        application.set_context_available_callback(Arc::new(move |application, source| {
            let retired = lock(&factory.class_fields.application).replace(
                crate::system_ui_service::ServiceApplication {
                    application: Arc::downgrade(application),
                    allocation_identity: source.allocation_identity(),
                });
            drop(retired);
            if core_wallpaper_diagnostic()? {
                factory.prepare_wallpaper_diagnostic(&application.base_context()?, source)?;
                return Ok(ContextInitialization::WallpaperDiagnostic);
            }
            // createSystemUIInitializerInternal's outer static hit must not
            // evaluate a Context getter. Only the first actual callback needs
            // the inherited attached ContextWrapper view.
            let cached = lock(&factory.class_fields.initialized_cache).clone();
            let initializer = match cached {
                Some(initializer) => initializer,
                None => factory.context_available(&application.base_context()?, source)?,
            };
            let same: Arc<dyn SystemUIInitializer> = initializer;
            Ok(ContextInitialization::Original(same))
        }));
        Ok(application)
    }

    fn prepare_wallpaper_diagnostic(&self, context: &Context, source: &SourceBinding)
        -> Result<(), CallbackFailure> {
        self.class_fields.assert.get_or_init(MainThreadAssert::new).check()?;
        let cached = lock(&self.class_fields.wallpaper_diagnostic_providers).clone();
        let providers = match cached {
            Some(providers) => providers,
            None => {
                let application = context.application_context()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let inward = application.into_inward(source)?;
                let root = ReferenceGlobalProviders::new(inward);
                let providers = ReferenceSysUIProviders::for_wallpaper_diagnostic(root);
                let retired = lock(&self.class_fields.wallpaper_diagnostic_providers).replace(providers.clone());
                drop(retired);
                providers
            }
        };
        self.set_component_helper(providers.component_resolver()?);
        Ok(())
    }

    /// Invoked by BOTH Application and the real ContextInitializer Provider at
    /// their original evaluation point. Provider startup does not assume onCreate
    /// already ran. The call's source comes from its same published Application.
    pub(crate) fn context_available(&self, context: &Context, source: &SourceBinding)
        -> Result<Arc<I>, CallbackFailure> {
        // The original outer cache hit performs no Context getter/init/inject.
        if let Some(value) = lock(&self.class_fields.initialized_cache).clone() {
            return Ok(value);
        }
        let application = context.application_context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = lock(&self.class_fields.application).as_ref()
            .and_then(|application| application.application.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let main_values = owner.base().main_value_factory()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = self.create_initializer(application, source, main_values)?;
        value.init(false).map_err(InitializerInitFailure::into_callback_failure)?;
        value.inject_factory(self)?;
        let retired = lock(&self.class_fields.initialized_cache).replace(value.clone());
        drop(retired);
        Ok(value)
    }

    /// SystemUIInitializerFactory.createWithContext: assertion is before its
    /// constructor cache hit. No monitor spans resource calls, constructors,
    /// injection, first synchronous callbacks, failure or foreign destruction.
    fn create_initializer(&self, context: ApplicationContext, source: &SourceBinding,
        main_values: native_view_client::MainValueFactory)
        -> Result<Arc<I>, CallbackFailure> {
        self.class_fields.assert.get_or_init(MainThreadAssert::new).check()?;
        if let Some(value) = lock(&self.class_fields.constructor_cache).clone() { return Ok(value); }
        let selected = Context::from_borrowed(context.as_abi()).context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .string(crate::application_resource_ids::CONFIG_SYSTEMUIFACTORYCOMPONENT)
            .map_err(|error| error.into_callback_failure())?;
        if selected.is_empty() {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"No SystemUIFactory component configured".encode_utf16().collect::<Vec<_>>())));
        }
        let constructed = (|| {
            // Classloading/reflection is removed, not real selected constructor
            // work. An unimplemented configured class remains explicit; no local
            // default initializer or synthetic ClassNotFound Throwable is returned.
            if selected != I::class_name() {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("NativeBoundary: SystemUI initializer {selected} is not implemented"))));
            }
            // Original Constructor.newInstance wraps an actual target failure;
            // removing reflection does not remove that observable same-cause
            // wrapper. Opaque Native failures remain opaque in the shared SDK.
            I::new(context.into_inward(source)?, self.class_fields.dependency.clone(), main_values)
                .map_err(|original| native_throwable_sdk::invocation_target_exception_cause(Some(&original)))
        })();
        match constructed {
            Ok(value) => {
                let retired = lock(&self.class_fields.constructor_cache).replace(value.clone());
                drop(retired);
                Ok(value)
            }
            Err(original) => {
                // Original catch(Throwable) Log.w precedes rethrow of the SAME
                // object. A real logging failure escapes instead; it is not caught
                // or replaced with a diagnostic string here.
                log_constructor_failure(&selected, &original)?;
                Err(original)
            }
        }
    }
}

/// The wallpaper-only recovery profile keeps its established initializer.
/// SystemUI validation uses the production APP initializer inside the AMS-ready
/// diagnostic so it exercises the same startable and component providers.
fn core_wallpaper_diagnostic() -> Result<bool, CallbackFailure> {
    let ams_ready = native_system_properties_read_sdk::get_boolean(
        "ro.boot.native_core_diagnostic_ams_ready", false)?;
    if ams_ready && native_system_properties_read_sdk::get_boolean(
        "ro.boot.native_systemui_validation", false)? {
        return Ok(false);
    }
    if native_system_properties_read_sdk::get_boolean("ro.boot.native_core_diagnostic", false)? {
        return Ok(true);
    }
    Ok(ams_ready)
}

struct MainThreadAssert { main_looper: Option<MessageQueue> }
impl MainThreadAssert {
    fn new() -> Self { Self { main_looper: Looper::main_queue() } }
    fn check(&self) -> Result<(), CallbackFailure> {
        // Original Assert.sMainLooper is captured once at class initialization.
        let queue = self.main_looper.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if queue.is_current_thread() { return Ok(()); }
        let main = queue.looper_thread();
        let current = native_thread_client::Thread::current();
        let (_, main_name) = main.identity().ok_or_else(unpaired_thread)?;
        let (_, current_name) = current.identity().ok_or_else(unpaired_thread)?;
        let mut message: Vec<u16> = "should be called from the main thread. sMainLooper.threadName="
            .encode_utf16().collect();
        message.extend(main_name);
        message.extend(" Thread.currentThread()=".encode_utf16());
        message.extend(current_name);
        Err(native_throwable_sdk::illegal_state_message(Some(&message)))
    }
}
fn log_constructor_failure(selected: &str, original: &CallbackFailure) -> Result<(), CallbackFailure> {
    // Native constructor Boundary has unavailable Throwable readout; preserve it
    // instead of classifying/formatting it into a fake Android exception.
    let readout = native_throwable_sdk::failure_throwable(original)
        .filter(native_throwable_sdk::FailureThrowable::has_context).ok_or_else(|| original.clone())?;
    native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &INIT_TAG.encode_utf16().collect::<Vec<_>>(),
        &format!("Error creating SystemUIInitializer component: {selected}")
            .encode_utf16().collect::<Vec<_>>(), &readout).map(|_| ())
}
fn unpaired_thread() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
        "NativeBoundary: Assert Thread identity is not initialized"))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
