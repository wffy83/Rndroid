// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ContextThemeWrapper.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ContextThemeWrapper constructors and ContextWrapper's nullable base field.
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_autofill_manager_reference::AutofillClient;
use crate::native_layout_inflater::LayoutInflater;
use crate::native_view::ViewContext;
use native_system_resources_client::{Resources, Theme};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

mod inflation_theme;
pub use inflation_theme::InflationThemeContext;
mod sdk_owner;
pub use sdk_owner::{inflater_for_sdk, new_sdk};

/// The actual outer Activity's Context.getResources override. ContextImpl stores only
/// this inward edge; original active calls and escaped callbacks retain the component.
/// It is the original mOuterContext relation, not a new Context or service provider.
pub trait ActivityOuterContext: Send + Sync {
    /// Original constructor-selected Activity source, without borrowing APP Rc.
    fn sensor_outer_source(&self)->Result<crate::native_sensor_manager_reference::OuterContextSource,CallbackFailure>;
    /// Outward or in-flight uses root the same component/callback capability.
    fn retained_context(&self) -> Result<Reference, CallbackFailure>;
    /// Original inherited Activity ContextWrapper.getDisplayId on its actual base.
    fn display_id(&self) -> Result<i32, CallbackFailure>;
    /// Original Context.getDisplay with its visual-Context verification.
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>;
    /// Original inherited ContextWrapper.getMainLooper, not a new Handler.
    fn main_looper_queue(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure>;
    /// Original Context.getMainThreadHandler, delegated to the same ActivityThread field.
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure>;
    /// Same actual virtual Resources getter on the instantaneous calling thread.
    /// The resource-only projection does not expose the main-local Activity.
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// Original outer Activity's inherited nullable options getter.
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure>;
    /// The same Activity's final ContentCaptureClient component getter.
    fn content_capture_component(&self) -> Result<crate::native_intent::ComponentName, CallbackFailure>;
}

/// The actual Application parameter and its inherited ContextWrapper base. Neither
/// identity is replaced by a new Context or by the Activity's Context facade.
#[derive(Clone)]
pub struct ApplicationContextReference {
    /// Original Application object.
    pub object: native_application_abi::SharedReference,
    /// Actual attached mBase through which the inherited Context calls dispatch.
    pub inherited_base: Arc<dyn BaseContext>,
}

/// Same-platform facet of the original Context, implemented only by its actual owner.
/// No private C getter, copied configuration, default Context or replacement cache is used.
pub trait BaseContext: Send + Sync {
    /// Original cached AUDIO_SERVICE manager on this same Context object.
    /// Other unselected base facets stay explicit instead of inventing null.
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "original base Context AUDIO_SERVICE View facet is not paired")))
    }
    /// Original SensorManager cache fetch using its actual owner factory;
    /// the successful constructor's outer Context/source stays with that instance.
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>;
    /// Same Context-cached SearchManager and its outward original Context lease.
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>;
    /// Original Context-cached AutofillManager reference and outward Context
    /// source; a null service alone does not make the manager absent.
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure>;
    /// Same ContextImpl ContentCaptureManager CachedServiceFetcher, including
    /// its original options and optional-service null results.
    fn content_capture_manager(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// The actual base's TextClassificationManager settings projection,
    /// including its original default-settings branch.
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure>;
    /// Original ContextImpl binding, preserving the same outer Context and
    /// declared ServiceConnection rather than selecting another Context.
    /// # Safety
    /// Keep the original Context/component/code and borrowed Intent/connection
    /// sources alive on the actual caller through dispatch and escaping failure
    /// release. Nullable arguments keep their original owner-side checks.
    unsafe fn bind_service(&self, intent: Option<&Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure>;
    /// Explicit unbind of this same Context/connection pair through its original
    /// LoadedApk dispatcher registration and service IPC.
    /// # Safety
    /// Borrowed Context/connection sources and code cover this synchronous call
    /// and returned failure release; dispatcher-held roots continue covering
    /// already accepted callbacks and their final foreign release returns.
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure>;
    /// Resident type projection of this actual allocating Context, not an SDK payload cast.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Original Checker context-unwrapping classification and nullable ActivityInfo facts.
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure>;
    /// Reads this original Context's op-package name, independently of its package name.
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Original ContextWrapper.getAttributionSource on this same attached base.
    fn attribution_source(&self)
        -> Result<framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
            CallbackFailure>;
    /// Advances this Context's original Autofill id allocator.
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure>;
    /// Original ContextWrapper.getMainExecutor delegates to this same attached base.
    fn main_executor(&self) -> Result<Arc<native_handler_runtime::HandlerExecutor>, CallbackFailure>;
    /// Same original mMainThread.mAppThread, never another endpoint.
    fn application_thread(&self)->Result<binder::SpIBinder,CallbackFailure>;
    /// ContextImpl's original nullable permission argument and caller check.
    fn check_self_permission(&self,permission:Option<&str>)->Result<i32,CallbackFailure>;
    /// Retains this same allocating Context as an outward Android object reference.
    fn context_reference(self: Arc<Self>) -> SharedReference;
    /// Existing View facet of this same base Context. Its consumer retains the
    /// original outward Context reference separately through use and release.
    fn view_context(self: Arc<Self>)
        -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure>;
    /// Returns the ContentResolver belonging to this original Context.
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure>;
    /// ContextWrapper.getPackageName delegates to this same attached Context owner.
    fn package_name(&self) -> Result<String, CallbackFailure>;
    /// Original getBasePackageName, retaining null independently of getPackageName.
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Original same ActivityThread main Looper field.
    fn main_looper_queue(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure>;
    /// Original ContextWrapper.getMainThreadHandler on this same attached base.
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure>;
    /// Original non-cached IMM ServiceFetcher on this base's actual outer Context.
    /// The base roots its original outer object and uses the live resource-only
    /// virtual projection on the instantaneous caller, without a main-local borrow.
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure>;
    /// Same selected original IMM, exposed only through its paired SDK table.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>;
    /// ContextWrapper's original user selection, not the process uid or a launch default.
    fn user_id(&self) -> Result<i32, CallbackFailure>;
    /// ContextImpl.getApplicationContext's nullable LoadedApk Application.
    fn application_context(&self) -> Result<Option<ApplicationContextReference>, CallbackFailure>;
    /// Same nullable Application with its allocator-issued Context API table.
    /// The table stays paired with the returned original object/source lease.
    fn application_context_sdk(&self)
        -> Result<Option<native_application_abi::ApplicationContextResult>, CallbackFailure>;
    /// Original ContextImpl.setOuterContext(activity), before Activity.attach/publication.
    fn set_outer_activity(&self, context: std::sync::Weak<dyn ActivityOuterContext>);
    /// The same original cached WallpaperManager; APP sees only its SDK object lease.
    /// # Safety
    /// Constructor virtual Resources getters run on the actual synchronous caller owner.
    unsafe fn wallpaper_manager(&self)
        -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, CallbackFailure>;
    /// Same Context-selected UserManager SDK lease; legal null is not a missing implementation.
    fn user_manager(&self) -> Result<Option<::native_context_sdk::UserManager>, CallbackFailure>;
    /// Same ContextImpl CachedServiceFetcher, with its original outer Context.
    fn app_widget_manager(&self) -> Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>, CallbackFailure>;
    /// Original LauncherApps cached object lease on this Context; the allocating
    /// fetcher retains its actual service/null/error decisions.
    fn launcher_apps(&self) -> Result<Option<::native_context_sdk::LauncherApps>, CallbackFailure>;
    /// Same cached PowerManager, including the original allocating Context/display relation.
    fn power_manager(&self) -> Result<Option<::native_context_sdk::PowerManager>, CallbackFailure>;
    /// Same ApplicationPackageManager selected by the attached Context, not a process facade.
    fn package_manager(&self) -> Result<Option<::native_context_sdk::PackageManager>, CallbackFailure>;
    /// Same cached ApplicationPackageManager fields for a same-Framework consumer.
    /// The SDK object projection above is not reinterpreted as a Rust object.
    fn package_manager_typed_reference(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure>;
    /// Original ContextImpl's same manager and allocating Context for resource queries.
    fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure>;
    /// Original Context.registerReceiver, including nullable sticky Intent. The same
    /// receiver object and Handler go to this base's LoadedApk dispatcher.
    fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure>;
    /// Explicit unregister on the same original receiver, not final Reference release.
    fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure>;
    /// Original Context.sendBroadcast(Intent) on this attached base Context.
    fn send_broadcast(&self, intent: crate::native_intent::Intent) -> Result<(), CallbackFailure>;
    /// Same Context-cached AccessibilityManager from the original getInstance
    /// fetcher, preserving the allocating owner's nullable result and failure.
    fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>, CallbackFailure>;
    /// Original base's identity/permission/main-Looper facet used by AccessibilityManager.
    /// Resource getters are independently evaluated on the outer Activity below, not here.
    fn accessibility_constructor_context(self: Arc<Self>)
        -> Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>;
    /// Reads this Context's actual nullable Resources object.
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// Creates the original derived Context with the supplied override configuration.
    fn configuration_context(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<Arc<dyn BaseContext>, CallbackFailure>;
    /// Reads this same Context's nullable Theme.
    fn theme(&self) -> Result<Option<Theme>, CallbackFailure>;
    /// Applies this Context's original default-theme selection to the resource id.
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure>;
    /// Reports the original Context's configuration-context constructor flag.
    fn is_configuration_context(&self) -> bool;
    /// Original ContextImpl kind, not inferred from a Window allocation.
    fn is_ui_context(&self) -> bool;
    /// Reads the target SDK from this Context's original ApplicationInfo.
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure>;
    /// Original getApplicationInfo's nullable result, followed by a target SDK
    /// field read on that same object. Missing Native producer facts are errors,
    /// not the original legal null branch.
    fn application_info_target_sdk(&self) -> Result<Option<i32>, CallbackFailure>;
    /// The same attached ApplicationInfo public flags, including FLAG_SUPPORTS_RTL.
    fn application_flags(&self) -> Result<u32, CallbackFailure>;
    /// ContextWrapper.isRestricted delegates to this original base's constructor field.
    fn is_restricted(&self) -> bool;
    /// Same base's original package/op-package check, not LoadedApk securityViolation.
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure>;
    /// Original ApplicationInfo.onBackEnabled from the same bind snapshot, not
    /// a partial raw flags mask or a requery for the current package.
    fn application_on_back_invoked_callback_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Reads the global setting through this Context's actual resolver.
    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure>;
    /// Queries this Context's original PackageManager for the requested feature.
    fn has_system_feature(&self, name: &str) -> Result<bool, CallbackFailure>;
    /// Returns the same Context-cached WindowManager with its outward roots retained.
    fn window_manager(self: Arc<Self>)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure>;
    /// Reads the original display id, including the Context's null-display fallback.
    fn display_id(&self) -> Result<i32, CallbackFailure>;
    /// Original virtual Context.getDisplay, including its association check and
    /// the actual nullable Display result from this same Context.
    fn display(&self) -> Result<Option<native_display_client::Display>, CallbackFailure>;
    /// Actual Display without the getDisplayId null-to-default fallback.
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure>;
    /// Updates the display on this same Context at the original call site.
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure>;
    /// Reads the original nullable AutofillOptions object without replacing its identity.
    fn autofill_options(&self) -> Option<Arc<crate::native_autofill_options::AutofillOptions>>;
    /// Stores the supplied original nullable AutofillOptions object.
    fn set_autofill_options(&self, options: Option<Arc<crate::native_autofill_options::AutofillOptions>>);
    /// Reads this Context's original nullable ContentCaptureOptions object.
    fn content_capture_options(&self)
        -> Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>;
    /// Stores the supplied original nullable ContentCaptureOptions object.
    fn set_content_capture_options(&self,
        options: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>);
    /// Stores the actual nullable inward AutofillClient facet on this Context.
    fn set_autofill_client(&self, client: Option<Arc<dyn AutofillClient>>);
    /// Returns this Context's original cached inflater for the actual outer Context.
    /// # Safety
    /// The caller is on the original outer component's owner thread and keeps its
    /// Context/factory callback roots alive throughout the synchronous lookup.
    unsafe fn layout_inflater(self: Arc<Self>, outer: Arc<dyn ViewContext>)
        -> Result<Arc<LayoutInflater>, CallbackFailure>;
}

/// Opaque transport for the actual attachBaseContext argument. Only this resident owner
/// reads the same-platform facet; APP code receives an ordinary Reference, never a Rust
/// Arc/trait layout. An outward retained argument also roots the same launch component.
#[derive(Clone)]
pub struct BaseContextReference(Arc<BaseContextLease>);
struct BaseContextLease {
    base: Arc<dyn BaseContext>,
    _activity: Reference,
}
impl BaseContextReference {
    /// Keeps the actual attachBaseContext argument and its same Activity root together.
    pub fn for_activity(base: Arc<dyn BaseContext>, activity: Reference) -> Self {
        Self(Arc::new(BaseContextLease { base, _activity: activity }))
    }
    /// Retains the same allocating base Context from this argument lease.
    pub fn base_context(&self) -> Arc<dyn BaseContext> { self.0.base.clone() }
    /// Retains this same opaque argument lease as an Android object reference.
    pub fn as_reference(&self) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(self.0.clone()).cast(),
            retain_base_context_argument, release_base_context_argument, BASE_CONTEXT_ARGUMENT_REFERENCE_CLASS.identity()) }
    }
    /// # Safety
    /// reference is a live lease. Matching resident operations identify this owner-issued
    /// argument, not the validity of an arbitrary foreign pointer with forged callbacks.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Option<Self> {
        if !reference.has_class(BASE_CONTEXT_ARGUMENT_REFERENCE_CLASS.identity()) { return None; }
        Arc::increment_strong_count(reference.as_ptr().cast::<BaseContextLease>());
        Some(Self(Arc::from_raw(reference.as_ptr().cast::<BaseContextLease>())))
    }
}
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn retain_base_context_argument(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<BaseContextLease>());
}
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn release_base_context_argument(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<BaseContextLease>()));
}

struct Fields {
    base: Option<native_application_abi::SharedReference>,
    // Typed facet of precisely that base, not a second Context or an APP-owned override.
    typed_base: Option<Arc<dyn BaseContext>>,
    // Alternate typed facet of the same original mBase for an XML wrapper. It
    // retains the platform facet, not an outward Activity capability/member cycle.
    view_base: Option<Arc<dyn crate::native_view::ViewContext>>,
    theme_resource: u32,
    resources: Option<Resources>,
    override_configuration: Option<crate::native_configuration::ConfigurationReference>,
    theme: Option<Theme>,
    inflater: Option<Arc<LayoutInflater>>,
}

/// One original wrapper; resources, theme and inflater remain uninitialized in both ctors.
pub struct ContextThemeWrapper {
    fields: Mutex<Fields>,
}

impl ContextThemeWrapper {
    /// ContextThemeWrapper() calls ContextWrapper(null), without accessing resources.
    pub fn new_default() -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(Fields { base: None, typed_base: None, view_base: None,
            theme_resource: 0, resources: None, override_configuration: None,
            theme: None, inflater: None }) })
    }

    /// ContextWrapper.attachBaseContext permits null, but rejects an already non-null base.
    pub fn attach_base_context(&self, base: Option<Reference>) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.base.is_some() || fields.view_base.is_some() {
            const MESSAGE: &[u16] = &[66, 97, 115, 101, 32, 99, 111, 110, 116, 101, 120, 116,
                32, 97, 108, 114, 101, 97, 100, 121, 32, 115, 101, 116];
            return Err(native_throwable_sdk::illegal_state_message(Some(MESSAGE)));
        }
        // All Context SDK base descriptors retain a resident allocation or
        // an owner-scheduled component envelope.
        fields.base = base.map(|base| unsafe { native_application_abi::SharedReference::from_owned(base) });
        Ok(())
    }

    /// The original nullable base reference, retained without making a new Context.
    pub fn base_context(&self) -> Result<Option<Reference>, CallbackFailure> {
        self.shared_base_context().map(|base| base.map(SharedReference::into_reference))
    }

    pub(super) fn shared_base_context(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        let (base, view_base) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            (fields.base.clone(), fields.view_base.clone())
        };
        match view_base {
            Some(base) => base.retained_context().map(Some),
            None => Ok(base),
        }
    }

    /// Matches an actual getBaseContext result to this wrapper's original mBase.
    /// Reference.clone retains the same constructor-issued data; it does not allocate
    /// another Context. An unknown non-null override is not classified as ContextImpl.
    pub fn typed_base_for_reference(&self, reference: &Reference)
        -> Result<Arc<dyn BaseContext>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if !fields.base.as_ref().is_some_and(|base| base.as_reference().same_allocation(reference)) {
            return Err(CallbackFailure::new(MissingContextFacet));
        }
        fields.typed_base.clone().ok_or_else(|| CallbackFailure::new(MissingContextFacet))
    }

    /// Actual Activity.attach producer supplies the typed facet together with that owner's
    /// constructor-issued reference. It never interprets an arbitrary foreign reference.
    pub fn attach_context(&self, base: Arc<dyn BaseContext>) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.base.is_some() || fields.view_base.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(
                Some(&"Base context already set".to_utf16_vec())));
        }
        fields.base = Some(base.clone().context_reference());
        fields.typed_base = Some(base);
        Ok(())
    }

    fn typed_base(&self) -> Result<Arc<dyn BaseContext>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.base.is_none() && fields.view_base.is_none() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        fields.typed_base.clone().ok_or_else(|| CallbackFailure::new(
            MissingContextFacet))
    }

    /// Original inherited getSystemService(UserManager.class) delegate to the same mBase.
    pub fn user_manager(&self) -> Result<Option<::native_context_sdk::UserManager>, CallbackFailure> {
        self.typed_base()?.user_manager()
    }

    /// Original inherited getSystemService(PowerManager.class), preserving a null service.
    pub fn power_manager(&self) -> Result<Option<::native_context_sdk::PowerManager>, CallbackFailure> {
        self.typed_base()?.power_manager()
    }

    /// ContextThemeWrapper's non-inflater service delegate after its actual
    /// virtual getBaseContext read. This is that SAME attached base, not a
    /// current Application or another Context's service cache.
    pub fn content_capture_manager_for_base(&self, base: &Reference)
        -> Result<Option<Reference>, CallbackFailure> {
        self.typed_base_for_reference(base)?.content_capture_manager()
    }

    /// Original ContextWrapper.getPackageManager, retaining the same attached manager.
    pub fn package_manager(&self) -> Result<Option<::native_context_sdk::PackageManager>, CallbackFailure> {
        self.typed_base()?.package_manager()
    }
    /// Original ContextWrapper delegates to its same attached base.
    pub fn package_manager_typed_reference(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        self.typed_base()?.package_manager_typed_reference()
    }

    pub(crate) fn application_package_manager(&self)
        -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure> {
        self.typed_base()?.application_package_manager()
    }

    // ContextWrapper's options methods are the exceptional nullable-base delegates:
    // unlike getResources, a genuinely null mBase returns null and setters do nothing.
    // A present base with a missing selected native facet is not treated as that null.
    fn nullable_typed_base(&self) -> Result<Option<Arc<dyn BaseContext>>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.base.is_none() && fields.view_base.is_none() { return Ok(None); }
        fields.typed_base.clone().map(Some)
            .ok_or_else(|| CallbackFailure::new(MissingContextFacet))
    }

    /// ContextWrapper.getAutofillOptions delegates without allocating an options object.
    pub fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, CallbackFailure> {
        Ok(self.nullable_typed_base()?.and_then(|base| base.autofill_options()))
    }

    /// Original null-base no-op, otherwise replacement in precisely the attached Context.
    pub fn set_autofill_options(&self, options: Option<Arc<crate::native_autofill_options::AutofillOptions>>)
        -> Result<(), CallbackFailure> {
        if let Some(base) = self.nullable_typed_base()? { base.set_autofill_options(options); }
        Ok(())
    }

    /// ContextWrapper retains the same nullable ContentCaptureOptions object.
    pub fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        Ok(self.nullable_typed_base()?.and_then(|base| base.content_capture_options()))
    }

    /// Original nullable field delegate, not a ContentCaptureManager lookup.
    pub fn set_content_capture_options(&self,
        options: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>)
        -> Result<(), CallbackFailure> {
        if let Some(base) = self.nullable_typed_base()? { base.set_content_capture_options(options); }
        Ok(())
    }

    /// Original one-time override checks precede the Configuration copy constructor. Null
    /// input fails there rather than being used as a request to clear the old override.
    pub fn apply_override_configuration(&self,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.resources.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"getResources() or getAssets() has already been called"
                    .to_utf16_vec())));
        }
        if fields.override_configuration.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Override configuration has already been set"
                    .to_utf16_vec())));
        }
        let configuration = configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        fields.override_configuration = Some(crate::native_configuration::ConfigurationReference::copy_of(
            &configuration.snapshot()));
        Ok(())
    }

    /// Original getOverrideConfiguration retains the actual stored copy, not another copy.
    pub fn override_configuration(&self) -> Option<crate::native_configuration::ConfigurationReference> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).override_configuration.clone()
    }

    /// Original mResources lazy identity, including the real override Context construction.
    /// Failure leaves it null; resources are not recreated after successful publication.
    pub fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        if let Some(resources) = &self.fields.lock().unwrap_or_else(|error| error.into_inner()).resources {
            return Ok(Some(resources.clone()));
        }
        let override_configuration = self.override_configuration();
        let view_base = self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_base.clone();
        let resources = match (override_configuration, view_base) {
            (None, Some(base)) => unsafe { base.view_resources()? },
            (None, None) => self.typed_base()?.resources()?,
            (Some(configuration), _) => self.typed_base()?.configuration_context(&configuration)?.resources()?,
        };
        // ContextThemeWrapper.getResourcesInternal stores the nullable result itself.
        // A null remains null, so the next call repeats the original lazy read; callers
        // dereference at their own original position rather than in this field getter.
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).resources = resources.clone();
        Ok(resources)
    }

    /// ContextWrapper.getContentResolver delegates at the original call site to precisely
    /// the attached Context's resolver, not a new attribution/provider-holder projection.
    pub fn content_resolver(&self)
        -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        self.typed_base()?.content_resolver()
    }

    /// ContextWrapper.registerReceiver delegates synchronously to the attached mBase.
    /// This wrapper neither stores a registration nor replaces mOuterContext.
    pub fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        self.typed_base()?.register_receiver(receiver, registration, handler)
    }

    /// Same ContextWrapper delegation, including the original null-base error.
    /// # Safety
    /// Use the original synchronous caller with this Context/component and
    /// borrowed argument sources retained through dispatcher work and any
    /// escaping failure's final release; original nullable checks still apply.
    pub unsafe fn bind_service(&self, intent: Option<&Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> {
        self.typed_base()?.bind_service(intent, connection, flags)
    }
    /// Original explicit ContextWrapper.unbindService on the same attached base
    /// and connection, including its nullable/error path.
    /// # Safety
    /// Keep the original borrowed Context/connection and code through this call
    /// and failure release. Existing dispatcher captures retain accepted callbacks
    /// through their own execution and foreign release returns.
    pub unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> {
        self.typed_base()?.unbind_service(connection)
    }

    /// ContextWrapper.unregisterReceiver keeps explicit removal distinct from Drop.
    pub fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        self.typed_base()?.unregister_receiver(receiver)
    }

    /// ContextWrapper.sendBroadcast(Intent) delegates to the same attached base Context.
    pub fn send_broadcast(&self, intent: crate::native_intent::Intent) -> Result<(), CallbackFailure> {
        self.typed_base()?.send_broadcast(intent)
    }

    /// The original inherited ContextWrapper getter, including its null-base NPE.
    /// No LoadedApk/ActivityInfo package snapshot substitutes the attached Context.
    pub fn package_name(&self) -> Result<String, CallbackFailure> {
        self.typed_base()?.package_name()
    }
    /// Original ContextWrapper.getBasePackageName delegate.
    pub fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.typed_base()?.base_package_name()
    }
    /// Delegates ContextWrapper.getOpPackageName to this same attached base.
    pub fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_base.clone();
        match base { Some(base) => base.op_package_name(), None => self.typed_base()?.op_package_name() }
    }
    /// Delegates ContextWrapper.getNextAutofillId to this same attached base.
    pub fn next_autofill_id(&self) -> Result<i32, CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_base.clone();
        match base { Some(base) => base.next_autofill_id(), None => self.typed_base()?.next_autofill_id() }
    }
    /// Reads the original attached base's class/ActivityInfo without selecting the outer Activity.
    pub fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_base.clone();
        match base { Some(base) => base.back_activity_info(), None => self.typed_base()?.back_activity_info() }
    }
    /// Original ContextWrapper.getApplicationInfo fact on this same attached base.
    pub fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_base.clone();
        match base { Some(base) => base.application_predictive_back_enabled(),
            None => self.typed_base()?.application_on_back_invoked_callback_enabled() }
    }
    /// Original ContextWrapper.getMainLooper delegate.
    pub fn main_looper_queue(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure> {
        self.typed_base()?.main_looper_queue()
    }
    /// Original ContextWrapper.getMainThreadHandler delegate, not a newly constructed H.
    pub fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.typed_base()?.main_thread_handler()
    }
    /// Original inherited ContextWrapper.getMainExecutor on this same base.
    pub fn main_executor(&self) -> Result<Arc<native_handler_runtime::HandlerExecutor>, CallbackFailure> {
        self.typed_base()?.main_executor()
    }
    /// Original inherited ContextWrapper.getIApplicationThread on this same base.
    /// # Safety
    /// The actual wrapped base and original Intent stay live during the call.
    pub(crate) unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        let base = self.typed_base()?.view_context()?;
        unsafe { base.start_activity(intent) }
    }

    pub fn application_thread(&self)->Result<binder::SpIBinder,CallbackFailure>{self.typed_base()?.application_thread()}

    /// Attribution tag of the original attached base Context.
    pub fn attribution_tag(&self) -> Result<Option<String>, CallbackFailure> {
        Ok(self.typed_base()?.attribution_source()?.r#attributionTag)
    }
    /// Original inherited ContextWrapper.checkSelfPermission, including null.
    pub fn check_self_permission(&self,permission:Option<&str>)->Result<i32,CallbackFailure>{self.typed_base()?.check_self_permission(permission)}
    /// Original ContextWrapper.getSystemService(INPUT_METHOD_SERVICE) delegate.
    /// Delegates on the instantaneous caller to the same outer Context's live
    /// resource-only getter; it neither queues work nor substitutes a Context.
    pub fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        self.typed_base()?.input_method_manager()
    }
    /// Same original base getter and its actual SDK table.
    pub fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        self.typed_base()?.input_method_manager_sdk()
    }
    /// Original same-base AutofillManager fetch with its outward Context lease
    /// and the original nullable manager/service behavior.
    pub fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.typed_base()?.autofill_manager()
    }
    /// Delegates the original settings/default branch to this same attached base.
    pub fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.typed_base()?.text_classification_settings()
    }

    /// The same attached Context's user; a null base keeps the original dereference failure.
    pub fn user_id(&self) -> Result<i32, CallbackFailure> {
        self.typed_base()?.user_id()
    }

    /// Original ContextWrapper delegate, including its null-base dereference.
    pub fn application_context(&self)
        -> Result<Option<ApplicationContextReference>, CallbackFailure> {
        self.typed_base()?.application_context()
    }

    /// ContextWrapper.getApplicationContext through this same attached base,
    /// returning the actual Application object and its paired Context API table.
    pub fn application_context_sdk(&self)
        -> Result<Option<native_application_abi::ApplicationContextResult>, CallbackFailure> {
        self.typed_base()?.application_context_sdk()
    }

    /// Original ContextWrapper.getDisplay delegates to this same attached base,
    /// preserving its visual-Context verification and nullable result.
    pub fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{
        self.typed_base()?.display()
    }
    /// Inherited getDisplayNoVerify keeps an actually null result.
    pub fn display_no_verify(&self)
        -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.typed_base()?.display_no_verify()
    }

    /// ContextWrapper.getSystemService(WALLPAPER_SERVICE) delegates to the same mBase.
    /// # Safety
    /// The original service constructor runs on this component's synchronous owner.
    pub unsafe fn wallpaper_manager(&self)
        -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, CallbackFailure> {
        self.typed_base()?.wallpaper_manager()
    }

    /// Original inherited ContextWrapper.getSystemService(SEARCH_SERVICE).
    /// This uses the attached base's SAME cache and actual outer Activity;
    /// Application Context is not substituted for the incoming receiver.
    /// Original ContextWrapper.getSystemService(AUDIO_SERVICE), using the same
    /// attached mBase and its existing CachedServiceFetcher instance.
    pub fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        self.typed_base()?.audio_manager()
    }
    /// Same inherited ContextWrapper service; the actual mBase selects its cache.
    pub fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        self.typed_base()?.search_manager()
    }
    /// Original AppWidgetManager getter on the same mBase, preserving its actual
    /// Context cache, outer Context and nullable result.
    pub fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        self.typed_base()?.app_widget_manager()
    }
    /// Delegates to this same base's cached LauncherApps and original object lease.
    pub fn launcher_apps(&self)->Result<Option<::native_context_sdk::LauncherApps>,CallbackFailure>{
        self.typed_base()?.launcher_apps()
    }

    /// Original inherited ACCESSIBILITY_SERVICE fetch on the same attached base.
    pub fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>, CallbackFailure> {
        self.typed_base()?.accessibility_manager()
    }

    /// Returns the same ContextImpl facet; no AccessibilityManager/cache is built here.
    pub fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure> {
        Ok(self.typed_base()?.accessibility_constructor_context())
    }

    /// ContextThemeWrapper.setTheme commits the ID before initializeTheme. The caller is
    /// the actual derived Activity's synchronous virtual dispatch, not a default APP port.
    pub fn set_theme(&self, resource: u32,
        resources: &impl Fn() -> Result<Option<Resources>, CallbackFailure>,
        apply: &impl Fn(&Theme, u32, bool) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.theme_resource == resource { return Ok(()); }
            fields.theme_resource = resource;
        }
        self.initialize_theme(resources, apply)
    }

    /// Original lazy getTheme: target-SDK selection precedes initialization, and an already
    /// published Theme is returned without replaying the derived onApplyThemeResource call.
    pub fn theme(&self,
        resources: &impl Fn() -> Result<Option<Resources>, CallbackFailure>,
        apply: &impl Fn(&Theme, u32, bool) -> Result<(), CallbackFailure>)
        -> Result<Option<Theme>, CallbackFailure> {
        if let Some(theme) = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .theme.clone() { return Ok(Some(theme)); }
        let resource = self.fields.lock().unwrap_or_else(|error| error.into_inner()).theme_resource;
        let selected = self.default_theme_resource(resource)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).theme_resource = selected;
        self.initialize_theme(resources, apply)?;
        Ok(self.fields.lock().unwrap_or_else(|error| error.into_inner()).theme.clone())
    }

    fn initialize_theme(&self,
        resources: &impl Fn() -> Result<Option<Resources>, CallbackFailure>,
        apply: &impl Fn(&Theme, u32, bool) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let first = self.fields.lock().unwrap_or_else(|error| error.into_inner()).theme.is_none();
        if first {
            // initializeTheme's getResources is virtual on this very Context. The actual
            // derived receiver supplies the original result; a null result throws here,
            // not by silently replacing it with this wrapper's superclass Resources.
            let resources = resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let theme = resources.new_theme()?;
            // mTheme is committed before the base Theme lookup and SetTo. A failure at either
            // point retains that partial state; Rust cache borrows never span the other owner.
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).theme = Some(theme.clone());
            let view_base = self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_base.clone();
            let base_theme = match view_base {
                // XML constructors/Theme callbacks are invoked only through the
                // original serialized inflater below, with its outward root live.
                Some(base) => unsafe { base.view_theme()? },
                None => self.typed_base()?.theme()?,
            };
            if let Some(base_theme) = base_theme {
                theme.set_to(Some(&base_theme))?;
            }
        }
        let (theme, resource) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            (fields.theme.as_ref().expect("initializeTheme published mTheme").clone(),
                fields.theme_resource)
        };
        // No wrapper/Theme field borrow spans APP code, which can reenter getTheme/setTheme.
        apply(&theme, resource, first)
    }

    /// The original setTheme(Resources.Theme) may also clear mTheme. A derived application
    /// callback doing so is not overwritten by initializeTheme's return path.
    pub fn set_theme_object(&self, theme: Option<Theme>) {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            std::mem::replace(&mut fields.theme, theme)
        };
        drop(previous);
    }

    /// Original theme selection over precisely this wrapper's actual base.
    pub fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        let view_base = self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_base.clone();
        match view_base {
            Some(base) => base.default_theme_resource(resource),
            None => self.typed_base()?.default_theme_resource(resource),
        }
    }

    /// ContextWrapper.isConfigurationContext delegates to this exact base. No UI flag is
    /// inferred from display presence, caller package, Window allocation or activity naming.
    pub fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        Ok(self.nullable_typed_base()?.map_or(false, |base| base.is_configuration_context()))
    }

    /// ContextWrapper returns false for an actually null base.
    pub fn is_ui_context(&self) -> Result<bool, CallbackFailure> {
        Ok(self.nullable_typed_base()?.map_or(false, |base| base.is_ui_context()))
    }

    /// The attached Context's actual LoadedApk ApplicationInfo, never an APP-supplied SDK.
    pub fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.typed_base()?.application_target_sdk()
    }

    /// ContextWrapper.getApplicationInfo delegates to its same real base object.
    pub fn application_flags(&self) -> Result<u32, CallbackFailure> {
        self.typed_base()?.application_flags()
    }

    /// XML wrappers delegate this inherited Context method to their same mBase, without
    /// replacing its flags with the wrapper's theme/resource state.
    pub fn is_restricted(&self) -> Result<bool, CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_base.clone();
        match base { Some(base) => base.is_restricted(), None => Ok(self.typed_base()?.is_restricted()) }
    }

    /// Original ContextWrapper.canLoadUnsafeResources delegation on the same base.
    pub fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        let base = self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_base.clone();
        match base { Some(base) => base.can_load_unsafe_resources(),
            None => self.typed_base()?.can_load_unsafe_resources() }
    }

    /// Same LoadedApk ApplicationInfo field used by the original back-callback checker.
    pub fn application_on_back_invoked_callback_enabled(&self) -> Result<bool, CallbackFailure> {
        self.typed_base()?.application_on_back_invoked_callback_enabled()
    }

    /// PhoneWindow's Settings read delegates to the same Context resolver and shared cache.
    pub fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        self.typed_base()?.global_setting(name, fallback)
    }

    /// The original Context-cached PackageManager's feature query, with its actual failure.
    pub fn has_system_feature(&self, name: &str) -> Result<bool, CallbackFailure> {
        self.typed_base()?.has_system_feature(name)
    }

    /// ContextWrapper's original same-base WindowManager service delegation. Keeping the
    /// returned reference alive protects that Context while Window creates its local manager.
    pub fn window_manager(&self)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure> {
        self.typed_base()?.window_manager()
    }
    /// Uses the same base's SensorManager cache and supplied original owner
    /// factory; cache hits keep the constructor-selected outer source.
    pub fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{
        self.typed_base()?.sensor_manager(create)
    }

    /// Delegates getDisplayId to the same attached base Context.
    pub fn display_id(&self) -> Result<i32, CallbackFailure> {
        self.typed_base()?.display_id()
    }

    /// Activity.dispatchMovedToDisplay first delegates updateDisplay through its actual base.
    /// There is no copied display-id field or second ResourcesManager query in this wrapper.
    pub fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.typed_base()?.update_display(display_id)
    }

    /// Original getSystemService(LAYOUT_INFLATER_SERVICE): base's existing cached inflater,
    /// then cloneInContext(this), finally cache only a successfully constructed clone.
    /// # Safety
    /// The caller runs on this actual outer Context's owner thread and keeps its
    /// Context and factory callback roots alive until the synchronous clone returns.
    pub unsafe fn layout_inflater(&self, context: Arc<dyn ViewContext>)
        -> Result<Arc<LayoutInflater>, CallbackFailure> {
        self.layout_inflater_internal(context, false)
    }

    /// Same original cache when its mContext is the owning Context itself.
    /// # Safety
    /// The original Context owner retains its allocation until the cache retires.
    pub unsafe fn layout_inflater_for_context_cache(&self, context: Arc<dyn ViewContext>)
        -> Result<Arc<LayoutInflater>, CallbackFailure> {
        self.layout_inflater_internal(context, true)
    }

    unsafe fn layout_inflater_internal(&self, context: Arc<dyn ViewContext>, cached: bool)
        -> Result<Arc<LayoutInflater>, CallbackFailure> {
        if let Some(inflater) = &self.fields.lock().unwrap_or_else(|error| error.into_inner()).inflater {
            return Ok(inflater.clone());
        }
        let original = self.typed_base()?.layout_inflater(context.clone())?;
        let inflater = if cached { original.clone_for_context_cache(&context)? }
            else { original.clone_in_context(&context)? };
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).inflater = Some(inflater.clone());
        Ok(inflater)
    }
}

#[derive(Debug)]
struct MissingContextFacet;
impl std::fmt::Display for MissingContextFacet {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original Context reference has no selected typed owner facet")
    }
}
impl std::error::Error for MissingContextFacet {}

unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ContextThemeWrapper>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ContextThemeWrapper>()));
}

/// Internal same-product constructor; the existing resident-reference operations are reused.
pub fn new_default_reference() -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(ContextThemeWrapper::new_default()).cast(), retain, release) }
}

/// Original protected attach, without a new private C entry.
/// # Safety
/// wrapper is a live reference returned by this exact owner; its code remains resident.
pub unsafe fn attach_base_context(wrapper: &Reference, base: Option<Reference>)
    -> Result<(), CallbackFailure> {
    (*wrapper.as_ptr().cast::<ContextThemeWrapper>()).attach_base_context(base)
}

/// # Safety
/// base is the allocating Context owner's live reference for the synchronous call. Its
/// callbacks remain resident while any wrapper is retained. No foreign Rust layout is read.
#[no_mangle]
pub unsafe extern "C" fn native_context_theme_wrapper_new(base: *const Reference,
    theme_resource: u32) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(ContextThemeWrapper {
        fields: Mutex::new(Fields { base: Some(native_application_abi::SharedReference::from_owned((*base).clone())), typed_base: None, view_base: None,
            theme_resource, resources: None, override_configuration: None,
            theme: None, inflater: None }),
    })).cast(), retain, release ) }
}

static BASE_CONTEXT_ARGUMENT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
