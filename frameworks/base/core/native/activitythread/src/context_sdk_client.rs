// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless local SDK facade; opaque API objects stay in their original Framework owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path="context_sdk_user_model_client.rs"] mod user_model;
#[path="context_sdk_package_home_client.rs"] mod package_home;
#[path="context_sdk_user_unlock_client.rs"] mod user_unlock;
#[path="context_sdk_user_demo_client.rs"] mod user_demo;
#[path="context_sdk_user_profile_objects_client.rs"] mod user_profile_objects;
#[path="context_sdk_keyguard_client.rs"] mod keyguard;
pub use keyguard::KeyguardManager;
#[path="context_constructor_client.rs"] mod context_constructor_client;
pub use native_context_content_sdk::{ContentObserverChange, ContentResolver, ContentService, ContentUri,
    NativeContentObserverTransport};
#[path = "context_sdk_receivers_client.rs"]
mod receivers;
#[path = "context_sdk_managers_client.rs"]
mod managers;
#[path = "context_sdk_display_client.rs"]
mod display;
#[path = "context_sdk_launcher_apps_client.rs"]
mod launcher_apps;
#[path = "context_sdk_appwidget_client.rs"]
mod appwidget;
#[path = "context_sdk_vibrator_client.rs"]
mod vibrator;
#[path = "context_sdk_service_client.rs"]
mod service;
pub use service::{ContextServiceCalls, ServiceConnection, ServiceConnectionCallbacks, ServiceConnectionEvent};
pub use appwidget::{AppWidgetManager, AppWidgetProviderInfo};
#[doc(hidden)]
pub use native_context_sdk_abi::AppWidgetManagerHandle;
#[path = "context_sdk_package_info_client.rs"]
mod package_info;
pub use package_info::PackageInfoObject;
#[path = "context_sdk_device_policy_strings_client.rs"]
mod device_policy_strings;
#[path = "context_sdk_search_client.rs"]
mod search;
#[path = "context_sdk_slice_client.rs"]
mod slice;
#[path = "context_sdk_plugin_services_client.rs"]
mod plugin_services;
pub use plugin_services::ResolvedServiceInfo;
#[path = "context_sdk_user_profiles_client.rs"]
mod user_profiles;
#[path = "context_sdk_user_realtime_client.rs"]
mod user_realtime;
pub use launcher_apps::{LauncherApps, LauncherAppsCallback, LauncherCallback,
    LauncherText, LauncherPackageEventLoan, LauncherCallbackLoan,
    ApplicationInfo, ActivityInfo, LauncherActivityInfo, SessionInfo, PackageInstaller, ShortcutInfo,
    InstallerSessionCallback, InstallerSessionCallbackLoan, InstallerSessionCallbackMethods,
    InstallerSessionEvent, InstallerSessionExecutor, InstallerSessionExecutorLoan,
    InstallerSessionExecutorMethods, InstallerSessionRunnable};
pub use display::{DisplayCutout, DisplayListener, DisplayManager, Insets, WindowBounds, WindowInsets, WindowInsetsBuilder, WindowMetrics, WindowManager};
pub use managers::{ActiveSubscriptionInfo, SubscriptionInfo, DeviceStateManager, DeviceStateCallback, DeviceStateExecutor,
    DeviceStateRunnable, FoldStateListener, FoldStateConsumer, NativePendingIntent, get_broadcast_immutable_action,
    get_broadcast_update_current_packaged_action, MediaSessionManager};
pub use receivers::{BroadcastDelivery, BroadcastPendingResult, BroadcastAsyncResult, Intent, IntentData, IntentFilter, ReceivedIntent,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use binder::{binder_impl::Parcel, unstable_api::AsNative};
use native_application_abi::{ReferenceClass, SharedReference};
use native_context_sdk_abi::{Complete, ContextResult, ContextObjectResult, Reference, ReferenceResult, StatusRef, Text};
pub use native_context_content_sdk::Error;
pub use native_package_manager_property_sdk::Property;
use native_context_content_sdk::{copied_error, receive_reference, value_call, void_call, parcel_call};
use native_handler_runtime::CallbackFailure;
#[path="context_sdk_view_receiver_client.rs"] mod view_receiver;
pub use view_receiver::ContextReceiverCalls;
use std::ffi::c_void;

impl Context {
    /// Same Handler backing the original Context.getMainExecutor. This API
    /// projection is for a HandlerExecutor consumer, not a new main Handler.
    pub fn main_executor_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_get_main_executor_handler(context: *const c_void,
                output: *mut *const c_void) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let cause = unsafe { native_context_sdk_get_main_executor_handler(
            self.base.object.as_ptr(), output.as_mut_ptr()) };
        if cause.is_null() {
            Ok(unsafe { native_handler_runtime::Handler::from_owned_native_handle(output.assume_init()) })
        } else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
    }

    /// Original explicit-display overload. Its returned ordinary Context keeps the
    /// whole WindowContext/callback graph rooted; it is not a copied ContextImpl.
    pub fn create_window_context(&self, display: Option<&native_display_client::Display>,
        window_type: i32, options: Option<&native_bundle_object_client::Bundle>)
        -> Result<WindowContext, CallbackFailure> {
        let options = options.map(native_bundle_object_client::Bundle::as_reference);
        let mut context = std::mem::MaybeUninit::uninit();
        let mut inward = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_create_window_context_on_display(
            self.base.object.as_reference(),
            display.map_or(std::ptr::null(), std::ptr::from_ref),
            window_type, options.as_ref().map_or(std::ptr::null(), |value| value),
            context.as_mut_ptr(), inward.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(WindowContext { context: Context { base: unsafe { context.assume_init() } },
            inward: unsafe { inward.assume_init() } })
    }

    /// Original cached Context.getTheme, not Resources.newTheme or an APP cache.
    pub fn theme(&self) -> Result<native_system_resources_client::Theme, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_get_theme(self.base.object.as_ptr(), output.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(unsafe { output.assume_init() })
    }

    /// Reads the original ContextImpl theme resource without initializing it.
    pub fn theme_resource_id(&self) -> Result<u32, CallbackFailure> {
        extern "C" { fn native_context_sdk_get_theme_res_id(context: *const c_void,
            output: *mut u32) -> *mut c_void; }
        let mut output = 0;
        let cause = unsafe { native_context_sdk_get_theme_res_id(self.base.object.as_ptr(), &mut output) };
        if cause.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
    }
}
extern "C" {
    fn native_context_sdk_create_window_context_on_display(context: *const Reference,
        display: *const native_display_client::Display, window_type: i32, options: *const Reference,
        output: *mut native_application_abi::Context,
        inward: *mut native_context_sdk_abi::WindowContextInwardReference) -> *mut c_void;
    fn native_window_context_sdk_register_component_callbacks(member: *const c_void,
        callback: native_application_client::MemoryCallbacks<'_>)->*mut c_void;
    fn native_window_context_sdk_unregister_component_callbacks(member: *const c_void,
        identity: u64)->*mut c_void;
    fn native_context_sdk_get_theme(context: *const c_void,
        output: *mut native_system_resources_client::Theme) -> *mut c_void;
}

/// One ordinary constructor-issued WindowContext, preserving its original outer object.
pub struct WindowContext {
    context: Context,
    inward: native_context_sdk_abi::WindowContextInwardReference,
}
impl WindowContext {
    /// Original returned Context; an escaping clone retains the same callback roots.
    pub fn context(&self) -> &Context { &self.context }
    /// Store only this owner's private member edge. It remains the same object;
    /// all outward uses must first call `InwardWindowContext::rooted`.
    pub fn into_inward(self) -> InwardWindowContext {
        let native_context_sdk_abi::WindowContextInwardReference { context, object, promote } = self.inward;
        let inward = InwardWindowContext { context: Context { base: context }, object, promote };
        drop(self.context);
        inward
    }
}

/// Same original WindowContext as an inward member of its registered callback.
/// No WindowToken, Resources, callback registry or Context state lives in the APP.
pub struct InwardWindowContext {
    context: Context,
    object: native_application_abi::SharedReference,
    promote: unsafe extern "C" fn(*const c_void,*mut bool,*mut native_application_abi::Context)->*mut c_void,
}
impl InwardWindowContext {
    /// Only borrow for the owner's synchronous field operations. Do not clone
    /// this inward Context into an outward getter, callback, message or cache.
    pub fn context(&self) -> &Context { &self.context }
    /// Acquire the same complete outer object before an outward operation.
    pub fn rooted(&self) -> Result<Context, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present=false;
        let failure=unsafe{(self.promote)(self.object.as_ptr(),&mut present,output.as_mut_ptr())};
        if !failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(failure)});}
        if !present {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: original WindowContext was retired")));
        }
        Ok(Context { base: unsafe { output.assume_init() } })
    }
    /// Registers a callback stored by the object that owns this WindowContext.
    pub fn register_component_callbacks<T: native_application_client::ComponentCallbacks>(
        &self, callback: std::sync::Arc<T>, source: &native_application_client::InwardApplicationContext,
    ) -> Result<(), CallbackFailure> {
        native_application_client::MemoryCallbacks::with_window_member(callback, source, |callback| {
            let failure = unsafe { native_window_context_sdk_register_component_callbacks(self.object.as_ptr(), callback) };
            if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
        })
    }
    /// Original first-match unregister; already collected snapshots are unaffected.
    pub fn unregister_component_callbacks(&self, callback: &impl native_application_client::ComponentCallbacks)
        -> Result<(), CallbackFailure> {
        let failure = unsafe {
            native_window_context_sdk_unregister_component_callbacks(self.object.as_ptr(), callback.identity().as_raw())
        };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

/// Original immutable Country parcel value and same-identity CountryListener SDK objects.
pub use native_country_detector_client::{Country, CountryDetector, CountryListener};
impl Context {
    /// Process-shared CountryDetector, with the original uncached nullable missing-service result.
    pub fn country_detector(&self) -> Result<Option<CountryDetector>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_country_detector(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous original CountryDetector lookup")
            .map(|manager| manager.map(|manager| unsafe { CountryDetector::from_reference(manager) }))
    }
}
extern "C" {
    fn native_context_sdk_country_detector(context: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_create_device_protected_context(context: *const c_void,
        receive: ContextResult, output: *mut c_void);
}

impl PackageManager {
    /// Reads ServiceInfo.isEnabled; None represents the checked NameNotFound result.
    pub fn service_info_enabled(&self, component: &native_component_name_sdk::ComponentName, flags: i32)
        -> Result<Option<bool>, Error> {
        extern "C" {
            fn native_context_sdk_package_manager_service_info_enabled(owner: *const c_void,
                name: *const Reference, flags: i32, parcel: *mut c_void, receive: Complete,
                output: *mut c_void);
        }
        let value: i32 = value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_service_info_enabled(self.0.as_ptr(),
                component.as_reference(), flags, parcel, receive, output)
        })?;
        Ok((value >= 0).then_some(value != 0))
    }

    /// Ordered packageName projection of the original implicit receiver results.
    /// This selected API path performs the real server query; it is not a scan,
    /// resource lookup or an empty-list approximation of unimplemented results.
    pub fn query_broadcast_receiver_package_names(&self, intent: &native_intent_sdk::Intent,
        flags: i64) -> Result<Vec<String>, CallbackFailure> {
        let parcel = parcel_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_query_receiver_packages(self.0.as_ptr(),
                intent.as_reference(), flags, parcel, receive, output)
        }).map_err(Error::into_callback_failure)?;
        parcel.read::<Vec<String>>().map_err(|status| Error::Parcel(status).into_callback_failure())
    }

    /// Original metadata-key overload. Package owns filtering before output metadata flags.
    pub fn query_content_providers(&self, process: Option<&str>, uid: i32, flags: i64,
        metadata_key: Option<&str>) -> Result<Vec<ProviderInfo>, Error> {
        // API: M:android.content.pm.PackageManager#queryContentProviders(String,int,int,String)
        unsafe extern "C" fn receive(output: *mut c_void, references: *const Reference,
            length: usize, failure: *mut c_void) {
            let result = if failure.is_null() {
                let references = if length == 0 { &[] } else {
                    std::slice::from_raw_parts(references, length) };
                Ok(references.iter().cloned().map(ProviderInfo).collect())
            } else { Err(Error::Original(CallbackFailure::from_owned_handle(failure))) };
            *output.cast::<Option<Result<Vec<ProviderInfo>, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_context_sdk_package_manager_query_content_providers(self.0.as_ptr(),
            Text::optional(process), uid, flags, Text::optional(metadata_key), receive,
            (&mut result as *mut Option<Result<Vec<ProviderInfo>, Error>>).cast()); }
        result.expect("synchronous original queryContentProviders")
    }

    /// Original String overload, including actual NameNotFound and Resources ownership.
    pub fn resources_for_application(&self, package: &str)
        -> Result<native_system_resources_client::Resources, Error> {
        // API: M:android.content.pm.PackageManager#getResourcesForApplication(String)
        unsafe extern "C" fn receive(output: *mut c_void,
            view: *const native_system_resources_client::ResourcesSdkView, missing: bool,
            failure: *mut c_void) {
            let result = if !failure.is_null() {
                let original = CallbackFailure::from_owned_handle(failure);
                Err(if missing { Error::NameNotFound(original) } else { Error::Original(original) })
            } else { Ok(native_system_resources_client::Resources::from_sdk_view(
                view.as_ref().expect("successful original Resources view").clone())) };
            *output.cast::<Option<Result<native_system_resources_client::Resources, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_context_sdk_package_manager_resources_for_application(self.0.as_ptr(),
            Text::required(package), receive,
            (&mut result as *mut Option<Result<native_system_resources_client::Resources, Error>>).cast()); }
        result.expect("synchronous original getResourcesForApplication")
    }

    /// Original ApplicationInfo overload of getResourcesForApplication.
    pub fn resources_for_application_info(&self, application: &Reference)
        -> Result<native_system_resources_client::Resources, Error> {
        // API: M:android.content.pm.PackageManager#getResourcesForApplication(android.content.pm.ApplicationInfo)
        unsafe extern "C" fn receive(output: *mut c_void,
            view: *const native_system_resources_client::ResourcesSdkView, missing: bool,
            failure: *mut c_void) {
            let result = if !failure.is_null() {
                let original = CallbackFailure::from_owned_handle(failure);
                Err(if missing { Error::NameNotFound(original) } else { Error::Original(original) })
            } else { Ok(native_system_resources_client::Resources::from_sdk_view(
                view.as_ref().expect("successful original Resources view").clone())) };
            *output.cast::<Option<Result<native_system_resources_client::Resources, Error>>>() = Some(result);
        }
        extern "C" { fn native_context_sdk_package_manager_resources_for_application_info(
            owner: *const c_void, application: *const Reference,
            receive: unsafe extern "C" fn(*mut c_void,
                *const native_system_resources_client::ResourcesSdkView, bool, *mut c_void),
            output: *mut c_void); }
        let mut result = None;
        unsafe { native_context_sdk_package_manager_resources_for_application_info(self.0.as_ptr(),
            application, receive,
            (&mut result as *mut Option<Result<native_system_resources_client::Resources, Error>>).cast()); }
        result.expect("synchronous original getResourcesForApplication")
    }

    /// Original PackageManager.getDefaultActivityIcon(), returning its original Drawable.
    pub fn default_activity_icon(&self) -> Result<Option<Drawable>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_package_manager_default_activity_icon(
                owner: *const c_void, present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void;
        }
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_context_sdk_package_manager_default_activity_icon(self.0.as_ptr(), &mut present, output.as_mut_ptr())
        };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { Drawable::from_value(output.assume_init()) }))
    }

    /// Original ComponentInfo.loadIcon(PackageManager) for a received ActivityInfo.
    pub fn load_activity_icon(&self, application: &Reference, package: &[u16], declared_icon: i32)
        -> Result<Option<Drawable>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_package_manager_load_activity_icon(
                owner: *const c_void, application: *const Reference,
                package: *const u16, package_length: usize, declared_icon: i32,
                present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void;
        }
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_context_sdk_package_manager_load_activity_icon(self.0.as_ptr(), application,
                package.as_ptr(), package.len(), declared_icon, &mut present, output.as_mut_ptr())
        };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { Drawable::from_value(output.assume_init()) }))
    }

    /// Original getProperty: absent and non-Boolean are distinct; null arguments preserve
    /// public packageName-before-propertyName checks in the selected Framework owner.
    pub fn get_application_property(&self, property_name: Option<&[u16]>, package_name: Option<&[u16]>)
        -> Result<Property, Error> {
        // API: M:android.content.pm.PackageManager#getProperty(String,String)
        unsafe extern "C" fn receive(out: *mut c_void,
            property: *const native_package_manager_property_sdk::PropertyReference,
            status: StatusRef, failure: *mut c_void) {
            let value = property.as_ref().map(|reference| Property::from_reference(reference.clone()));
            *out.cast::<Option<Result<Property, Error>>>() = Some(copied_error(status, failure)
                .and_then(|()| value.ok_or_else(|| Error::Original(CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidData,
                        "PackageManager.getProperty omitted its successful Property lease"))))));
        }
        let view = |value: Option<&[u16]>| native_context_sdk_abi::Utf16 {
            data: value.map_or(std::ptr::null(), |value| value.as_ptr()),
            len: value.map_or(0, |value| value.len()),
        };
        let mut result: Option<Result<Property, Error>> = None;
        unsafe { native_context_sdk_package_manager_get_application_property(self.0.as_ptr(),
            view(property_name), property_name.is_some(), view(package_name), package_name.is_some(),
            receive, (&mut result as *mut Option<Result<Property, Error>>).cast()); }
        result.expect("synchronous original PackageManager.getProperty")
    }
}
extern "C" {
    fn native_context_sdk_package_manager_query_receiver_packages(owner: *const c_void,
        intent: *const Reference, flags: i64, parcel: *mut c_void, receive: Complete, output: *mut c_void);
}
extern "C" {
    fn native_context_sdk_package_manager_get_application_property(owner: *const c_void,
        property: native_context_sdk_abi::Utf16, property_present: bool,
        package: native_context_sdk_abi::Utf16, package_present: bool,
        receive: unsafe extern "C" fn(*mut c_void,
            *const native_package_manager_property_sdk::PropertyReference, StatusRef, *mut c_void),
        output: *mut c_void);
}

/// Opaque original PowerManager.WakeLock; counts/held/monitor remain in the Framework owner.
pub struct PowerWakeLock(native_application_abi::SharedReference);
impl PowerManager {
    /// Original PowerManager.isInteractive on the same cached manager.
    pub fn is_interactive(&self) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_power_is_interactive(self.0.as_ptr(), parcel, receive, output)
        })
    }
    /// Original time/reason/details wakeUp using this manager's Context identity.
    pub fn wake_up(&self, when: i64, reason: i32, details: &str) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_power_wake_up(self.0.as_ptr(), when, reason, Text::required(details), receive, output)
        })
    }
    /// Same original Context-owned PowerManager's cached isPowerSaveMode.
    pub fn is_power_save_mode(&self) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_power_is_power_save_mode(owner: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut value = false;
        let failure = unsafe { native_context_sdk_power_is_power_save_mode(self.0.as_ptr(), &mut value) };
        if failure.is_null() { Ok(value) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original PowerManager.setPowerSaveModeEnabled; false when PMS rejects the change.
    pub fn set_power_save_mode_enabled(&self, mode: bool) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_power_set_power_save_mode_enabled(owner: *const c_void, mode: bool,
                output: *mut bool) -> *mut c_void;
        }
        let mut value = false;
        let failure = unsafe { native_context_sdk_power_set_power_save_mode_enabled(self.0.as_ptr(), mode, &mut value) };
        if failure.is_null() { Ok(value) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original same-Context newWakeLock, including validation before opPackageName.
    pub fn new_wake_lock(&self, flags: i32, tag: &str) -> Result<PowerWakeLock, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_power_new_wake_lock(self.0.as_ptr(), flags, Text::required(tag),
            receive_reference, (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous newWakeLock")?.map(|owner| PowerWakeLock(unsafe { native_application_abi::SharedReference::from_owned(owner) }))
            .ok_or_else(|| Error::Original(null_pointer_failure()))
    }
}
impl PowerWakeLock {
    /// Original setReferenceCounted on this same WakeLock, with no client copy of its count.
    pub fn set_reference_counted(&self, counted: bool) {
        unsafe { native_context_sdk_wake_lock_set_reference_counted(self.0.as_ptr(), counted); }
    }
    /// Same acquire operation, keeping the complete Android exception.
    pub fn acquire_original(&self) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_wake_lock_acquire(self.0.as_ptr(), receive, output) })
    }
    /// The original acquire(timeout) registers a releaser on the owner Handler.
    pub fn acquire_with_timeout(&self, timeout_ms: i64) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_wake_lock_acquire_with_timeout(self.0.as_ptr(), timeout_ms, receive, output)
        })
    }
    /// Same release operation, keeping the complete Android exception.
    pub fn release_original(&self) -> Result<(), Error> {
        void_call(|receive, output| unsafe { native_context_sdk_wake_lock_release(self.0.as_ptr(), receive, output) })
    }
    /// Original acquire; its actual Binder Status/readout is retained.
    pub fn acquire(&self) -> binder::Result<()> {
        self.acquire_original().map_err(Error::into_status)
    }
    /// Original release, without client-local count updates or a success fallback.
    pub fn release(&self) -> binder::Result<()> {
        self.release_original().map_err(Error::into_status)
    }
}
extern "C" {
    fn native_context_sdk_power_is_interactive(owner: *const c_void, parcel: *mut c_void,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_power_wake_up(owner: *const c_void, when: i64, reason: i32,
        details: Text, receive: Complete, output: *mut c_void);
    fn native_context_sdk_wake_lock_set_reference_counted(owner: *const c_void, counted: bool);
    fn native_context_sdk_power_new_wake_lock(owner: *const c_void, flags: i32, tag: Text,
        receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_wake_lock_acquire(owner: *const c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_wake_lock_acquire_with_timeout(owner: *const c_void, timeout: i64,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_wake_lock_release(owner: *const c_void, receive: Complete, output: *mut c_void);
}


impl Context {
    /// Original per-Context cached AccountManager, without copying its listener maps.
    pub fn account_manager(&self) -> Result<Option<native_account_sdk::AccountManager>, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_context_sdk_account_manager(self.base.object.as_ptr(),
            value.as_mut_ptr(), &mut present) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { native_account_sdk::AccountManager::from_reference(value.assume_init()) }))
    }
    /// Original ContextImpl named MODE_PRIVATE cache; this does not substitute an Application Context.
    pub fn get_shared_preferences_named(&self, name: &str)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        let mut failure = std::ptr::null_mut();
        let handle = unsafe { (self.base.shared_preferences_named)(self.base.object.as_ptr(),
            name.as_ptr(), name.len(), &mut failure) };
        if !failure.is_null() {
            if !handle.is_null() { drop(unsafe {
                native_shared_preferences_client::NativeSharedPreferences::from_raw(handle)
            }); }
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        if handle.is_null() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Context.getSharedPreferences omitted its successful original reference")));
        }
        // The existing Context owner transfers this SharedPreferences retention once.
        Ok(unsafe { native_shared_preferences_client::NativeSharedPreferences::from_raw(handle) })
    }
    /// Original LayoutInflater.from(context), retaining the same cached object
    /// as an inward member. A true escape/inflate roots its actual outer Context.
    pub fn layout_inflater(&self)
        -> Result<native_layout_inflater_client::LayoutInflaterResident, Error> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_layout_inflater(self.base.object.as_reference(),
            output.as_mut_ptr()) };
        if !failure.is_null() { return Err(Error::Original(unsafe {
            CallbackFailure::from_owned_handle(failure)
        })); }
        Ok(unsafe { output.assume_init() })
    }
    /// Original getFilesDir's shared owner effects, followed by the path used
    /// in the reached File(parent, child)/File.toPath constructor expressions.
    pub fn files_directory_path(&self) -> Result<Vec<u16>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_files_directory_path(self.base.object.as_ptr(), parcel, receive, output)
        })
    }
    /// Original action-only sendBroadcast on this retained Provider/Context object,
    /// with its own user, null options and original process warning.
    pub fn send_broadcast(&self, intent: &Intent) -> Result<(), Error> {
        let mut parcel = Parcel::new();
        intent.write_to(&mut parcel.borrowed()).map_err(Error::Parcel)?;
        void_call(|receive, output| unsafe { native_context_sdk_context_send_broadcast(
            self.base.object.as_ptr(), parcel.as_native_mut().cast(), receive, output) })
    }
    /// Actual ordered broadcast overload; Binder identity remains inherited from its caller.
    pub fn send_ordered_broadcast_as_user_no_result(&self, intent: &Intent, user: i32,
        permission: Option<&str>) -> Result<(), Error> {
        let mut parcel = Parcel::new();
        intent.write_to(&mut parcel.borrowed()).map_err(Error::Parcel)?;
        void_call(|receive, output| unsafe { native_context_sdk_send_ordered_broadcast(
            self.base.object.as_ptr(), parcel.as_native_mut().cast(), user, Text::optional(permission),
            receive, output) })
    }
    /// Actual unordered broadcast overload with the selected real BroadcastOptions fields.
    pub fn send_broadcast_as_user(&self, intent: &Intent, user: i32, permission: Option<&str>,
        delivery_group_policy: i32, defer_until_active: bool) -> Result<(), Error> {
        let mut parcel = Parcel::new();
        intent.write_to(&mut parcel.borrowed()).map_err(Error::Parcel)?;
        void_call(|receive, output| unsafe { native_context_sdk_send_broadcast(
            self.base.object.as_ptr(), parcel.as_native_mut().cast(), user, Text::optional(permission),
            delivery_group_policy, defer_until_active, receive, output) })
    }
}
extern "C" {
    fn native_context_sdk_account_manager(context: *const c_void, output: *mut Reference,
        present: *mut bool) -> *mut c_void;
}
extern "C" {
    fn native_context_sdk_layout_inflater(context: *const Reference,
        output: *mut native_layout_inflater_client::LayoutInflaterResident) -> *mut c_void;
    fn native_context_sdk_files_directory_path(context: *const c_void, parcel: *mut c_void,
        receive: Complete, output: *mut c_void);
}
impl PackageManager {
    /// Original single application lookup, preserving NameNotFound as the existing None result.
    pub fn application_package_name_and_uid(&self, package: &str, flags: i64)
        -> Result<Option<(String, i32)>, Error> {
        let parcel = parcel_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_application_package_name_and_uid(self.0.as_ptr(),
                Text::required(package), flags, parcel, receive, output)
        })?;
        if parcel.read::<bool>().map_err(Error::Parcel)? {
            let package = parcel.read().map_err(Error::Parcel)?;
            let uid = parcel.read().map_err(Error::Parcel)?;
            Ok(Some((package, uid)))
        } else { Ok(None) }
    }
}
extern "C" {
    fn native_context_sdk_context_send_broadcast(context: *const c_void, intent: *mut c_void,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_send_ordered_broadcast(context: *const c_void, intent: *mut c_void,
        user: i32, permission: Text, receive: Complete, output: *mut c_void);
    fn native_context_sdk_send_broadcast(context: *const c_void, intent: *mut c_void,
        user: i32, permission: Text, policy: i32, defer: bool, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_application_package_name_and_uid(owner: *const c_void,
        package: Text, flags: i64, parcel: *mut c_void, receive: Complete, output: *mut c_void);
}

impl Context {
    /// Original resolver from this same Context; the canonical pure Content SDK owns the lease.
    pub fn content_resolver(&self) -> Result<native_context_content_sdk::ContentResolver, Error> {
        native_context_content_sdk::content_resolver(&self.base)
    }
}
impl Context {
    /// Original Context Registry's same process AccessibilityManager; no new lookup or singleton.
    pub fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>, Error> {
        // Existing Context API capability, with its original owned failure output.
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn receive(output: *mut c_void, reference: Reference) {
            *output.cast::<Option<Reference>>() = Some(reference);
        }
        let mut reference: Option<Reference> = None;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { (self.base.accessibility_manager)(self.base.object.as_ptr(),
            (&mut reference as *mut Option<Reference>).cast(), receive, &mut failure) };
        if !failure.is_null() {
            return Err(Error::Original(unsafe { CallbackFailure::from_owned_handle(failure) }));
        }
        if status != 0 {
            return Err(Error::Original(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "NativeBoundary: Context AccessibilityManager failed without its owned error"))));
        }
        Ok(reference.map(|reference| unsafe {
            native_accessibility_manager_client::AccessibilityManager::from_reference(reference)
        }))
    }
}
impl Context {
    /// Original getCacheDir; the returned lease is this Context's same cached File object.
    pub fn cache_dir(&self) -> Result<native_file_path_client::FilePath, Error> {
        // API: M:android.content.Context#getCacheDir()
        unsafe extern "C" fn receive(out: *mut c_void,
            file: *const native_file_path_client::FileReference, status: StatusRef, failure: *mut c_void) {
            *out.cast::<Option<Result<native_file_path_client::FilePath, Error>>>() = Some(
                copied_error(status, failure).map(|()|
                    native_file_path_client::FilePath::from_borrowed_reference(
                        file.as_ref().expect("successful original Context.getCacheDir File"))));
        }
        let mut result = None;
        unsafe { native_context_sdk_context_cache_dir(self.base.object.as_ptr(), receive,
            (&mut result as *mut Option<Result<native_file_path_client::FilePath, Error>>).cast()); }
        result.expect("synchronous original getCacheDir")
    }
    /// Original getFilesDir, retaining the SAME cached File rather than making
    /// a second File from a projected pathname. Null remains an actual null.
    pub fn files_directory(&self) -> Result<Option<native_file_path_client::FilePath>, Error> {
        // API: M:android.content.Context#getFilesDir()
        unsafe extern "C" fn receive(output: *mut c_void,
            file: *const native_file_path_client::FileReference, status: StatusRef, failure: *mut c_void) {
            *output.cast::<Option<Result<Option<native_file_path_client::FilePath>, Error>>>() = Some(
                copied_error(status, failure).map(|()| file.as_ref().map(|file|
                    native_file_path_client::FilePath::from_borrowed_reference(file))));
        }
        let mut result = None;
        unsafe { native_context_sdk_context_files_dir(self.base.object.as_ptr(), receive,
            (&mut result as *mut Option<Result<Option<native_file_path_client::FilePath>, Error>>).cast()); }
        result.expect("synchronous original getFilesDir")
    }
}
/// Original resolved ProviderInfo, retaining its same full ApplicationInfo resource view.
#[derive(Clone)]
pub struct ProviderInfo(Reference);
/// Scalar entries of this same ProviderInfo's manifest metadata in its producer order.
/// Non-String kind values remain non-String; discovery must not coerce them to a marker.
pub struct ProviderMetadata {
    /// Original manifest metadata entry key, in the existing producer string projection.
    pub name: String,
    /// Producer's typed scalar kind; a non-String kind is never coerced to String.
    pub kind: i32,
    /// Producer's text payload, preserving the existing projection's documented limits.
    pub text: String,
    /// Producer's numeric/boolean scalar bits, independent of its text payload.
    pub bits: i64,
}
impl ProviderInfo {
    /// Original inherited packageName from this same resolved ProviderInfo object.
    pub fn package_name(&self) -> String {
        unsafe extern "C" fn receive(output: *mut c_void, data: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) };
            *output.cast::<String>() = std::str::from_utf8_unchecked(bytes).to_owned();
        }
        let mut result = String::new();
        unsafe { native_context_sdk_provider_info_package_name(self.0.as_ptr(), receive,
            (&mut result as *mut String).cast()); }
        result
    }
    /// Read this same ProviderInfo's producer-ordered typed metadata entries.
    /// Existing general null/empty Bundle and UTF-16 projection limits still apply.
    pub fn metadata(&self) -> Vec<ProviderMetadata> {
        // API: F:android.content.pm.PackageItemInfo#metaData
        unsafe extern "C" fn receive(output: *mut c_void,
            entries: *const native_application_abi::ProviderMetaData, count: usize) {
            let entries = if count == 0 { &[] } else { std::slice::from_raw_parts(entries, count) };
            let string = |data, length| {
                let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) };
                std::str::from_utf8_unchecked(bytes).to_owned()
            };
            *output.cast::<Vec<ProviderMetadata>>() = entries.iter().map(|entry| ProviderMetadata {
                name: string(entry.name, entry.name_len), kind: entry.kind,
                text: string(entry.text, entry.text_len), bits: entry.bits,
            }).collect();
        }
        let mut entries = Vec::new();
        unsafe { native_context_sdk_provider_info_metadata(self.0.as_ptr(), receive,
            (&mut entries as *mut Vec<ProviderMetadata>).cast()); }
        entries
    }
}
impl PackageManager {
    /// Original Context-user getProviderInfo on this cached PackageManager;
    /// actual NameNotFound is distinct from constructor and remote/system failures.
    pub fn get_provider_info(&self, package: &str, class: &str, flags: i64)
        -> Result<ProviderInfo, Error> {
        // API: M:android.content.pm.PackageManager#getProviderInfo(android.content.ComponentName,int)
        unsafe extern "C" fn receive(output: *mut c_void, reference: *const Reference,
            missing: bool, status: StatusRef, failure: *mut c_void) {
            let result = if missing {
                Err(Error::NameNotFound(CallbackFailure::from_owned_handle(failure)))
            } else {
                copied_error(status, failure).map(|()| ProviderInfo(reference.as_ref()
                    .expect("successful getProviderInfo owner reference").clone()))
            };
            *output.cast::<Option<Result<ProviderInfo, Error>>>() = Some(result);
        }
        let mut result: Option<Result<ProviderInfo, Error>> = None;
        unsafe { native_context_sdk_package_manager_get_provider_info(self.0.as_ptr(),
            Text::required(package), Text::required(class), flags, receive,
            (&mut result as *mut Option<Result<ProviderInfo, Error>>).cast()); }
        result.expect("synchronous original getProviderInfo")
    }
}
extern "C" {
    fn native_context_sdk_package_manager_query_content_providers(owner: *const c_void,
        process: Text, uid: i32, flags: i64, key: Text,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize, *mut c_void),
        output: *mut c_void);
    fn native_context_sdk_provider_info_package_name(owner: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize), output: *mut c_void);
    fn native_context_sdk_package_manager_resources_for_application(owner: *const c_void,
        package: Text, receive: unsafe extern "C" fn(*mut c_void,
            *const native_system_resources_client::ResourcesSdkView, bool, *mut c_void),
        output: *mut c_void);
    fn native_context_sdk_package_manager_get_provider_info(owner: *const c_void,
        package: Text, class: Text, flags: i64,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference, bool, StatusRef, *mut c_void),
        output: *mut c_void);
    fn native_context_sdk_provider_info_metadata(owner: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const native_application_abi::ProviderMetaData, usize),
        output: *mut c_void);
}
impl PackageManager {
    /// Original resolveContentProvider; null is the actual PM result, not a missing owner.
    pub fn resolve_content_provider(&self, authority: Option<&str>, flags: i64)
        -> Result<Option<ProviderInfo>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_package_manager_resolve_content_provider(self.0.as_ptr(),
            Text::optional(authority), flags, receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        Ok(result.expect("synchronous original resolveContentProvider")?.map(ProviderInfo))
    }
}
impl ProviderInfo {
    /// Original loadXmlMetaData using the PackageManager evaluated by the caller at this site.
    pub fn load_xml_metadata(&self, manager: &PackageManager, key: &str)
        -> Result<Option<native_system_resources_client::XmlResourceParser>, Error> {
        // API: M:android.content.pm.PackageItemInfo#loadXmlMetaData(android.content.pm.PackageManager,String)
        unsafe extern "C" fn receive(out: *mut c_void, parser: *mut c_void,
            status: StatusRef, failure: *mut c_void) {
            let parser = native_system_resources_client::XmlResourceParser::adopt(parser);
            *out.cast::<Option<Result<Option<native_system_resources_client::XmlResourceParser>, Error>>>()
                = Some(copied_error(status, failure).map(|()| parser));
        }
        let mut result = None;
        unsafe { native_context_sdk_provider_info_load_xml_metadata(self.0.as_ptr(), manager.0.as_ptr(),
            Text::required(key), receive,
            (&mut result as *mut Option<Result<Option<native_system_resources_client::XmlResourceParser>, Error>>).cast()); }
        result.expect("synchronous original loadXmlMetaData")
    }
}
extern "C" {
    fn native_context_sdk_context_files_dir(context: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
            StatusRef, *mut c_void), output: *mut c_void);
    fn native_context_sdk_context_cache_dir(context: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
            StatusRef, *mut c_void), output: *mut c_void);
    fn native_context_sdk_package_manager_resolve_content_provider(owner: *const c_void,
        authority: Text, flags: i64, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_provider_info_load_xml_metadata(info: *const c_void, manager: *const c_void,
        key: Text, receive: unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef, *mut c_void),
        output: *mut c_void);
}
impl From<Context> for native_application_abi::Context {
    fn from(context: Context) -> Self { context.base }
}

/// Existing stateless Resources SDK object, not a Framework Resources owner or cache.
pub use native_system_resources_client::{Resources, ResourceReadError};

impl Context {
    /// Original getApplicationInfo().flags from this same Context's LoadedApk, with no PM
    /// lookup or local default. The field owner and failure remain in Framework.
    pub fn application_flags(&self) -> Result<u32, Error> {
        extern "C" { fn native_context_sdk_application_flags(context: *const c_void,
            output: *mut u32) -> *mut c_void; }
        let mut flags = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_context_sdk_application_flags(self.base.object.as_ptr(),
            flags.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { flags.assume_init() }) }
        else { Err(Error::Original(unsafe { CallbackFailure::from_owned_handle(failure) })) }
    }

    /// PreferenceManager.getDefaultSharedPreferences on this same Context. The original
    /// Framework owner evaluates the package name and selects the existing private file.
    pub fn default_shared_preferences(&self)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, Error> {
        extern "C" { fn native_preference_manager_get_default_shared_preferences(
            context: *const c_void, output: *mut *mut c_void) -> *mut c_void; }
        let mut handle = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_preference_manager_get_default_shared_preferences(
            self.base.object.as_ptr(), handle.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe {
            native_shared_preferences_client::NativeSharedPreferences::from_raw(handle.assume_init())
        }) } else { Err(Error::Original(unsafe { CallbackFailure::from_owned_handle(failure) })) }
    }

    /// Original getSharedPreferences(name, mode), on this same selected Context
    /// and the shared package/file cache; no APP-owned preference map is made.
    pub fn shared_preferences(&self, name: &[u16], mode: u32)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, Error> {
        // API: M:android.content.Context#getSharedPreferences(String,int)
        unsafe extern "C" fn receive(out: *mut c_void, handle: *mut c_void,
            status: StatusRef, failure: *mut c_void) {
            *out.cast::<Option<Result<native_shared_preferences_client::NativeSharedPreferences, Error>>>()
                = Some(copied_error(status, failure).map(|()| {
                    native_shared_preferences_client::NativeSharedPreferences::from_raw(handle)
                }));
        }
        let mut result: Option<Result<native_shared_preferences_client::NativeSharedPreferences, Error>> = None;
        unsafe { native_context_sdk_context_shared_preferences(self.base.object.as_ptr(),
            native_context_sdk_abi::Utf16 { data: name.as_ptr(), len: name.len() }, mode, receive,
            (&mut result as *mut Option<Result<native_shared_preferences_client::NativeSharedPreferences, Error>>).cast()); }
        result.expect("synchronous original Context.getSharedPreferences")
    }
    /// Original nullable filename lookup, with getFilesDir/makeFilename/policy
    /// executed by the same Context rather than reconstructed inside the APP.
    pub fn file_stream_path(&self, name: Option<&[u16]>)
        -> Result<native_file_path_client::FilePath, Error> {
        // API: M:android.content.Context#getFileStreamPath(String)
        unsafe extern "C" fn receive(out: *mut c_void,
            file: *const native_file_path_client::FileReference, status: StatusRef,
            failure: *mut c_void) {
            *out.cast::<Option<Result<native_file_path_client::FilePath, Error>>>() = Some(
                copied_error(status, failure).map(|()| {
                    native_file_path_client::FilePath::from_borrowed_reference(
                        file.as_ref().expect("original Context.getFileStreamPath File"))
                }));
        }
        let mut result: Option<Result<native_file_path_client::FilePath, Error>> = None;
        let units = name.unwrap_or(&[]);
        unsafe { native_context_sdk_context_file_stream_path(self.base.object.as_ptr(),
            native_context_sdk_abi::Utf16 { data: units.as_ptr(), len: units.len() },
            name.is_some(), receive,
            (&mut result as *mut Option<Result<native_file_path_client::FilePath, Error>>).cast()); }
        result.expect("synchronous original Context.getFileStreamPath")
    }
    /// Original Context.getDatabasePath on this same selected Context, not an
    /// APP-computed data-directory spelling or a new File construction.
    pub fn database_path(&self, name: &[u16]) -> Result<native_file_path_client::FilePath, Error> {
        // API: M:android.content.Context#getDatabasePath(String)
        unsafe extern "C" fn receive(out: *mut c_void,
            file: *const native_file_path_client::FileReference, status: StatusRef,
            failure: *mut c_void) {
            *out.cast::<Option<Result<native_file_path_client::FilePath, Error>>>() = Some(
                copied_error(status, failure).map(|()| {
                    native_file_path_client::FilePath::from_borrowed_reference(
                        file.as_ref().expect("original Context.getDatabasePath File"))
                }));
        }
        let mut result: Option<Result<native_file_path_client::FilePath, Error>> = None;
        unsafe { native_context_sdk_context_database_path(self.base.object.as_ptr(),
            native_context_sdk_abi::Utf16 { data: name.as_ptr(), len: name.len() }, receive,
            (&mut result as *mut Option<Result<native_file_path_client::FilePath, Error>>).cast()); }
        result.expect("synchronous original Context.getDatabasePath")
    }
    /// Original Context.getResources at the existing call point.
    pub fn context_resources(&self) -> Result<Option<Resources>, ResourceReadError> {
        self.resources_call(|receive, output, failure| unsafe {
            native_context_sdk_context_resources(self.base.object.as_ptr(), receive, output, failure)
        })
    }
    /// Original same getResources return, retained for an Android constructor
    /// that takes a Resources object rather than performing a resource read.
    pub fn resources_sdk_view(&self) -> Result<Option<native_system_resources_client::ResourcesSdkView>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_context_resources_view(context: *const c_void,
                present: *mut bool, output: *mut native_system_resources_client::ResourcesSdkView) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let cause = unsafe { native_context_sdk_context_resources_view(self.base.object.as_ptr(),
            &mut present, output.as_mut_ptr()) };
        if !cause.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(cause) }); }
        Ok(if present { Some(unsafe { output.assume_init() }) } else { None })
    }
    /// Original SubscriptionManager.getResourcesForSubId with its selected Context.
    pub fn subscription_resources_for_sub_id(&self, sub_id: i32, root_locale: bool)
        -> Result<Option<Resources>, ResourceReadError> {
        self.resources_call(|receive, output, failure| unsafe {
            native_context_sdk_subscription_resources(self.base.object.as_ptr(), sub_id, root_locale,
                receive, output, failure)
        })
    }
    fn resources_call(&self, call: impl FnOnce(native_context_sdk_abi::ResourcesResult,
        *mut c_void, *const native_resources_read_abi::ReadFailure) -> bool)
        -> Result<Option<Resources>, ResourceReadError> {
        // API: M:android.content.Context#getResources()
        unsafe extern "C" fn receive(output: *mut c_void,
            view: *const native_resources_read_abi::ResourcesSdkView) {
            *output.cast::<Option<Option<Resources>>>() = Some(
                view.as_ref().cloned().map(Resources::from_sdk_view));
        }
        let (mut result, mut error) = (None, None);
        let failure = unsafe { native_resources_read_abi::ReadFailure::receiver(&mut error) };
        if call(receive, (&mut result as *mut Option<Option<Resources>>).cast(), &failure) {
            Ok(result.expect("synchronous original Resources result"))
        } else { Err(error.expect("synchronous original Resources error")) }
    }
}
extern "C" {
    fn native_context_sdk_context_shared_preferences(context: *const c_void,
        name: native_context_sdk_abi::Utf16, mode: u32,
        receive: unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef, *mut c_void),
        output: *mut c_void);
    fn native_context_sdk_context_file_stream_path(context: *const c_void,
        name: native_context_sdk_abi::Utf16, present: bool,
        receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
            StatusRef, *mut c_void), output: *mut c_void);
    fn native_context_sdk_context_database_path(context: *const c_void,
        name: native_context_sdk_abi::Utf16,
        receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
            StatusRef, *mut c_void), output: *mut c_void);
    fn native_context_sdk_context_resources(context: *const c_void,
        receive: native_context_sdk_abi::ResourcesResult, output: *mut c_void,
        failure: *const native_resources_read_abi::ReadFailure) -> bool;
    fn native_context_sdk_subscription_resources(context: *const c_void, sub_id: i32,
        root_locale: bool, receive: native_context_sdk_abi::ResourcesResult, output: *mut c_void,
        failure: *const native_resources_read_abi::ReadFailure) -> bool;
}

extern "C" {
    fn native_context_sdk_context_netd_service(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_telephony_manager_is_data_capable(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_telephony_manager_active_modem_count(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_telephony_manager_sim_state_for_slot(owner: *const c_void, slot: i32,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_telephony_manager_carrier_service_package_for_logical_slot(owner: *const c_void, slot: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_telephony_manager_check_carrier_privileges_for_package_any_phone(owner: *const c_void, package: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_telephony_manager_subscriber_id(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_subscription_manager_complete_active_subscription_id_list(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void);
}
impl Context {
    /// Original netd_service, retaining nullable values and allocating failure owner.
    pub fn netd_service(&self) -> Result<Option<binder::SpIBinder>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_context_netd_service(self.base.object.as_ptr(), parcel, receive, output)
        })
    }
}

impl TelephonyManager {
    /// Original is_data_capable, retaining nullable values and allocating failure owner.
    pub fn is_data_capable(&self) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_telephony_manager_is_data_capable(self.0.as_ptr(), parcel, receive, output)
        })
    }
}

impl TelephonyManager {
    /// Original active_modem_count, retaining nullable values and allocating failure owner.
    pub fn active_modem_count(&self) -> Result<i32, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_telephony_manager_active_modem_count(self.0.as_ptr(), parcel, receive, output)
        })
    }
    /// Original logical-slot SIM state, with LOADED reported as READY.
    pub fn sim_state_for_slot(&self, slot: i32) -> Result<i32, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_telephony_manager_sim_state_for_slot(
                self.0.as_ptr(), slot, parcel, receive, output)
        })
    }
}

impl TelephonyManager {
    /// Original carrier_service_package_for_logical_slot, retaining nullable values and allocating failure owner.
    pub fn carrier_service_package_for_logical_slot(&self, slot: i32) -> Result<Option<String>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_telephony_manager_carrier_service_package_for_logical_slot(self.0.as_ptr(), slot, parcel, receive, output)
        })
    }
}

impl TelephonyManager {
    /// Original check_carrier_privileges_for_package_any_phone, retaining nullable values and allocating failure owner.
    pub fn check_carrier_privileges_for_package_any_phone(&self, package: Option<&str>) -> Result<i32, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_telephony_manager_check_carrier_privileges_for_package_any_phone(self.0.as_ptr(), Text::optional(package), parcel, receive, output)
        })
    }
}

impl TelephonyManager {
    /// Original subscriber_id, retaining nullable values and allocating failure owner.
    pub fn subscriber_id(&self) -> Result<Option<String>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_telephony_manager_subscriber_id(self.0.as_ptr(), parcel, receive, output)
        })
    }
}

impl SubscriptionManager {
    /// Original complete_active_subscription_id_list, retaining nullable values and allocating failure owner.
    pub fn complete_active_subscription_id_list(&self) -> Result<Vec<i32>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_subscription_manager_complete_active_subscription_id_list(self.0.as_ptr(), parcel, receive, output)
        })
    }
}

/// Actual NullPointerException at the original nullable API dereference, using its real owner.
pub fn null_pointer_failure() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}

/// Original IllegalStateException(message,cause), preserving the allocating cause's readout.
pub fn illegal_state_with_cause(message: &str, original: CallbackFailure) -> CallbackFailure {
    let Some(cause) = native_throwable_sdk::retained_cause(&original) else {
        // The real NameNotFound branch always supplies its Throwable; an old opaque failure
        // stays explicitly unsupported, never acquiring a fabricated checked catch class.
        return original;
    };
    native_throwable_sdk::illegal_state_message_cause(
        Some(&message.to_utf16_vec()), cause)
}

/// Immutable typed PackageInfo payload, not the PackageManager client or its caches.
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeInstalledPackageInfo::NativeInstalledPackageInfo as InstalledPackageInfo;
/// Immutable ResolveInfo subset returned by the original fixed Connectivity resource query.
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeResourceActivity::NativeResourceActivity as ResourceActivity;
/// Immutable original PackageInfo result with its package version, not another package cache.
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativePackageInfo::NativePackageInfo as PackageInfo;

/// Thin SDK view over the actual public SystemService lifecycle table.
#[derive(Clone)]
pub struct SystemService(native_context_sdk_abi::SystemService);
impl SystemService {
    /// Retains the original service table; no concrete constructor is inferred or exported.
    pub fn from_borrowed(service: &native_context_sdk_abi::SystemService) -> Self { Self(service.clone()) }
    /// Original SystemService.onStart at its caller's current main-Looper call point.
    pub fn on_start(&self) -> Result<(), Error> {
        void_call(|receive, output| unsafe { (self.0.on_start)(self.0.object.as_ptr(), receive, output) })
    }
    /// Original SystemService.onBootPhase with no readiness substitution.
    pub fn on_boot_phase(&self, phase: i32) -> Result<(), Error> {
        void_call(|receive, output| unsafe { (self.0.on_boot_phase)(self.0.object.as_ptr(), phase, receive, output) })
    }
    /// Original SystemService.getContext, not ActivityThread.currentApplication().
    pub fn get_context(&self) -> Result<Context, Error> {
        // API: M:com.android.server.SystemService#getContext()
        unsafe extern "C" fn receive(output: *mut c_void, context: *const native_application_abi::Context,
            status: StatusRef, failure: *mut c_void) {
            *output.cast::<Option<Result<Context, Error>>>() = Some(copied_error(status, failure)
                .map(|()| Context::from_borrowed(context.as_ref().expect("original SystemService Context"))));
        }
        let mut result = None;
        unsafe { (self.0.get_context)(self.0.object.as_ptr(), receive,
            (&mut result as *mut Option<Result<Context, Error>>).cast()); }
        result.expect("synchronous SystemService.getContext")
    }
}

/// The same selected Context SDK view; not an Application substitution or new service cache.
#[derive(Clone)]
pub struct Context { base: native_application_abi::Context }

impl From<&native_application_client::ApplicationContext> for Context {
    fn from(application: &native_application_client::ApplicationContext) -> Self {
        Self::from_borrowed(application.as_abi())
    }
}
impl Context {
    /// Original Context.setTheme on this same attached base and Resources/Theme.
    pub fn set_theme(&self, resource: u32) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_context_sdk_context_set_theme(self.base.object.as_ptr(), resource) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original Context.getApplicationContext, without substituting this Provider Context.
    pub fn application_context(&self) -> Option<native_application_client::ApplicationContext> {
        native_application_client::ApplicationContext::from_context(&self.base)
    }
    /// Same loaded package's actual Application projected to its inherited Framework base.
    /// Retains the shared producer's original Framework base lease.
    pub fn application_base(&self) -> Result<Option<native_application_client::Application>, Error> {
        self.read_context_object(native_context_sdk_context_application_base)
            .map(|value| value.map(native_application_client::Application::from))
    }
    /// Original createPackageContext(package,0), preserving its checked missing-package cause.
    pub fn create_package_context_resource_only(&self, package: &str, user: u32) -> Result<Self, Error> {
        // API: M:android.content.Context#createPackageContext(String,int)
        unsafe extern "C" fn receive(output: *mut c_void, value: *const native_application_abi::Context,
            missing: bool, status: StatusRef, failure: *mut c_void) {
            let result = if missing {
                Err(Error::NameNotFound(CallbackFailure::from_owned_handle(failure)))
            } else {
                copied_error(status, failure).map(|()| Context::from_borrowed(
                    value.as_ref().expect("successful package Context result")))
            };
            *output.cast::<Option<Result<Context, Error>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_context_sdk_create_package_context(self.base.object.as_ptr(),
            Text::required(package), user, receive, (&mut result as *mut Option<Result<Self, Error>>).cast()); }
        result.expect("synchronous package Context SDK result")
    }
    /// Original createPackageContextAsUser(package, flags, UserHandle.of(user)).
    pub fn create_package_context_as_user(&self, package: &str, flags: i32, user: i32) -> Result<Self, Error> {
        // API: M:android.content.Context#createPackageContextAsUser(String,int,android.os.UserHandle)
        unsafe extern "C" fn receive(output: *mut c_void, value: *const native_application_abi::Context,
            missing: bool, status: StatusRef, failure: *mut c_void) {
            let result = if missing {
                Err(Error::NameNotFound(CallbackFailure::from_owned_handle(failure)))
            } else {
                copied_error(status, failure).map(|()| Context::from_borrowed(
                    value.as_ref().expect("successful package Context result")))
            };
            *output.cast::<Option<Result<Context, Error>>>() = Some(result);
        }
        extern "C" { fn native_context_sdk_create_package_context_as_user(context: *const c_void,
            package: Text, flags: i32, user: i32, receive: native_context_sdk_abi::PackageContextResult,
            output: *mut c_void); }
        let mut result = None;
        unsafe { native_context_sdk_create_package_context_as_user(self.base.object.as_ptr(),
            Text::required(package), flags, user, receive, (&mut result as *mut Option<Result<Self, Error>>).cast()); }
        result.expect("synchronous package Context SDK result")
    }
    /// Retains the exact original Context through its resident Framework C operations.
    pub fn from_borrowed(context: &native_application_abi::Context) -> Self {
        Self { base: context.clone() }
    }
    /// Borrows this selected Context for existing real SDK builders, without Rust owner access.
    pub fn as_abi(&self) -> &native_application_abi::Context { &self.base }
    /// Same IApplicationThread Binder from this ContextImpl's ActivityThread.
    pub fn i_application_thread(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_application_thread(context: *const c_void,
                output: *mut *mut binder::unstable_api::AIBinder) -> *mut c_void;
        }
        let mut output = std::ptr::null_mut();
        let failure = unsafe { native_context_sdk_application_thread(self.base.object.as_ptr(), &mut output) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        unsafe { binder::unstable_api::new_spibinder(output) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original Context package, distinct from AppOps opPackageName.
    pub fn package_name(&self) -> String { self.base.package_name() }
    /// Signed Context UserHandle, including ALL=-1, for original registration calls.
    pub fn registration_user_id(&self) -> i32 { unsafe { (self.base.user_id)(self.base.object.as_ptr()) } }
    /// Concrete Context user; the original ALL Context rejects this concrete-user operation.
    pub fn user_id(&self) -> u32 {
        let user = self.registration_user_id();
        assert!(user >= 0, "UserHandle.ALL Context has no concrete user ID; use registration_user_id");
        user as u32
    }
    /// Original nullable attribution tag. Empty remains present, distinct from null.
    pub fn attribution_tag(&self) -> Option<String> {
        // API: M:android.content.Context#getAttributionTag()
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, len: usize, present: bool) {
            *output.cast::<Option<String>>() = present.then(|| {
                let bytes = if len == 0 { &[] } else { std::slice::from_raw_parts(bytes, len) };
                String::from_utf8_unchecked(bytes.to_vec())
            });
        }
        let mut result = None;
        unsafe { (self.base.attribution_tag)(self.base.object.as_ptr(),
            (&mut result as *mut Option<String>).cast(), receive); }
        result
    }
    /// Original LoadedApk ApplicationInfo targetSdk, read at this call's original point.
    pub fn application_target_sdk(&self) -> Result<i32, Error> {
        native_context_content_sdk::application_target_sdk(&self.base)
    }
    /// Original createContextAsUser(user,0) on this Context, including its same LoadedApk.
    pub fn create_system_context_as_user(&self, user: u32) -> Result<Self, Error> {
        self.create_context_as_user(user as i32, 0)
    }
    /// Original createContextAsUser(UserHandle.ALL,0), not an Application cache replacement.
    pub fn create_system_context_for_all_users(&self) -> Result<Self, Error> {
        self.create_context_as_user(-1, 0)
    }
    /// Original createContextAsUser on this Context's own package, preserving
    /// flags and the same ActivityThread resource-package construction authority.
    pub fn create_context_as_user(&self, user: i32, flags: i32) -> Result<Self, Error> {
        // API: M:android.content.Context#createContextAsUser(android.os.UserHandle,int)
        unsafe extern "C" fn receive(output: *mut c_void, value: *const native_application_abi::Context,
            status: StatusRef, failure: *mut c_void) {
            *output.cast::<Option<Result<Context, Error>>>() = Some(copied_error(status, failure)
                .map(|()| Context::from_borrowed(value.as_ref().expect("successful Context result"))));
        }
        let mut result = None;
        unsafe { native_context_sdk_create_context_as_user(self.base.object.as_ptr(), user, flags, receive,
            (&mut result as *mut Option<Result<Self, Error>>).cast()); }
        result.expect("synchronous Context SDK creation")
    }
    /// Original display-specific derived Context, from this same parent and Display.
    pub fn create_display_context(&self, display: Option<&native_display_client::Display>)
        -> Result<Self, Error> {
        receive_created_context(|receive, output| unsafe {
            native_context_sdk_create_display_context(self.base.object.as_ptr(),
                display.map_or(std::ptr::null(), std::ptr::from_ref),
                receive, output)
        })
    }
    /// Original DE Context over this same LoadedApk and parent attribution.
    pub fn create_device_protected_storage_context(&self) -> Result<Self, Error> {
        receive_created_context(|receive, output| unsafe {
            native_context_sdk_create_device_protected_context(self.base.object.as_ptr(), receive, output)
        })
    }
    /// Original createTokenContext retains the supplied plain Binder unchanged.
    pub fn create_token_context(&self, token: &binder::SpIBinder,
        display: Option<&native_display_client::Display>) -> Result<Self, Error> {
        receive_created_context(|receive, output| unsafe {
            native_context_sdk_create_token_context(self.base.object.as_ptr(),
                token.as_native().cast(), display.map_or(std::ptr::null(), std::ptr::from_ref), receive, output)
        })
    }
    /// Original Configuration object remains owned by Framework until its actual
    /// updateFrom/ResourcesKey copy. Null is the original IllegalArgumentException.
    pub fn create_configuration_context(&self,
        configuration: Option<&native_configuration_client::Configuration>) -> Result<Self, Error> {
        receive_created_context(|receive, output| unsafe {
            native_context_sdk_create_configuration_context(self.base.object.as_ptr(),
                configuration.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), receive, output)
        })
    }
}
extern "C" {
    fn native_context_sdk_context_application_base(context: *const c_void,
        receive: ContextObjectResult<native_application_context_sdk::ApplicationReference>, output: *mut c_void);
}
fn receive_created_context(call: impl FnOnce(ContextResult, *mut c_void)) -> Result<Context, Error> {
    // API: M:android.content.Context#createDisplayContext(android.view.Display), M:android.content.Context#createConfigurationContext(android.content.res.Configuration)
    unsafe extern "C" fn receive(output: *mut c_void, context: *const native_application_abi::Context,
        status: StatusRef, failure: *mut c_void) {
        *output.cast::<Option<Result<Context, Error>>>() = Some(copied_error(status, failure)
            .and_then(|()| context.as_ref().map(Context::from_borrowed)
                .ok_or_else(|| Error::Original(null_pointer_failure()))));
    }
    let mut result = None;
    call(receive, (&mut result as *mut Option<Result<Context, Error>>).cast());
    result.expect("synchronous derived Context completion")
}
extern "C" {
    fn native_context_sdk_create_token_context(context: *const c_void,
        token: *const c_void, display: *const native_display_client::Display, receive: ContextResult, output: *mut c_void);
    fn native_context_sdk_context_set_theme(owner: *const c_void, resource: u32) -> *mut c_void;
    fn native_context_sdk_create_package_context(context: *const c_void, package: Text, user: u32,
        receive: native_context_sdk_abi::PackageContextResult, output: *mut c_void);
    fn native_context_sdk_create_context_as_user(context: *const c_void, user: i32, flags: i32,
        receive: ContextResult, output: *mut c_void);
    fn native_context_sdk_create_display_context(context: *const c_void, display: *const native_display_client::Display,
        receive: ContextResult, output: *mut c_void);
    fn native_context_sdk_create_configuration_context(context: *const c_void,
        configuration: *const Reference, receive: ContextResult, output: *mut c_void);
}

extern "C" {
    fn native_context_sdk_package_manager(context: *const c_void, receive: ContextObjectResult<PackageManager>, output: *mut c_void);
    fn native_context_sdk_wallpaper_manager(context: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void,
            *const native_wallpaper_manager_client::WallpaperManagerSdkView, StatusRef, *mut c_void),
        output: *mut c_void);
    fn native_context_sdk_appops_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_user_manager(context: *const c_void, receive: ContextObjectResult<UserManager>, output: *mut c_void);
    fn native_context_sdk_system_config_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_power_manager(context: *const c_void, receive: ContextObjectResult<PowerManager>, output: *mut c_void);
    fn native_context_sdk_alarm_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_pac_proxy_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_telephony_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_subscription_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_notification_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_dropbox_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_stats_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_app_prediction_manager(context:*const c_void,receive:ReferenceResult,output:*mut c_void);
    fn native_context_sdk_activity_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_device_policy_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_tethering_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_network_policy_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_network_stats_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_connectivity_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_dns_resolver_service_manager(context: *const c_void, receive: ReferenceResult, output: *mut c_void);
}

fn shared_manager(reference: Reference, class: ReferenceClass) -> Option<SharedReference> {
    // Callers name the exact Context manager class issued with synchronized retain and release.
    reference.has_class(class).then(|| unsafe { SharedReference::from_owned(reference) })
}

impl Context {
    fn read_context_object<T: Clone>(&self, call: unsafe extern "C" fn(*const c_void,
        ContextObjectResult<T>, *mut c_void)) -> Result<Option<T>, Error> {
        // API: M:android.content.Context#getSystemService(Class<T>), M:android.content.Context#getPackageManager()
        unsafe extern "C" fn receive<T: Clone>(out: *mut c_void, manager: *const T,
            status: StatusRef, failure: *mut c_void) {
            let result = copied_error(status, failure).map(|()| unsafe { manager.as_ref().cloned() });
            unsafe { *out.cast::<Option<Result<Option<T>, Error>>>() = Some(result) };
        }
        let mut result: Option<Result<Option<T>, Error>> = None;
        unsafe { call(self.base.object.as_ptr(), receive::<T>, (&mut result as *mut Option<Result<Option<T>, Error>>).cast()) };
        result.expect("synchronous Context object getter")
    }

    /// Same original WallpaperManager; this does not construct an APP cache.
    pub fn wallpaper_manager(&self) -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, Error> {
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn receive(out: *mut c_void,
            view: *const native_wallpaper_manager_client::WallpaperManagerSdkView,
            status: StatusRef, failure: *mut c_void) {
            *out.cast::<Option<Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, Error>>>() =
                Some(copied_error(status, failure).map(|()| view.as_ref().map(|view|
                    native_wallpaper_manager_client::ContextWallpaperManager::from_sdk_view(view.clone()))));
        }
        let mut result: Option<Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, Error>> = None;
        unsafe { native_context_sdk_wallpaper_manager(self.base.object.as_ptr(), receive,
            (&mut result as *mut Option<Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, Error>>).cast()); }
        result.expect("synchronous Context WallpaperManager")
    }
    /// Original package_manager, preserving the original nullable manager result.
    pub fn package_manager(&self) -> Result<Option<PackageManager>, Error> {
        self.read_context_object(native_context_sdk_package_manager)
    }
    /// Original appops_manager, preserving the original nullable manager result.
    pub fn appops_manager(&self) -> Result<Option<AppOpsManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_appops_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context appops_manager result")?;
        Ok(result.map(|owner| AppOpsManager(unsafe { native_application_abi::SharedReference::from_owned(owner) })))
    }
    /// Original user_manager, preserving the original nullable manager result.
    pub fn user_manager(&self) -> Result<Option<UserManager>, Error> {
        self.read_context_object(native_context_sdk_user_manager)
    }
    /// Original system_config_manager, preserving the original non-null manager result.
    pub fn system_config_manager(&self) -> Result<SystemConfigManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_system_config_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context system_config_manager result")?;
        Ok(SystemConfigManager(unsafe { native_application_abi::SharedReference::from_owned(
            result.expect("original non-null SystemConfigManager"),
        ) }))
    }
    /// Original power_manager, preserving the original nullable manager result.
    pub fn power_manager(&self) -> Result<Option<PowerManager>, Error> {
        self.read_context_object(native_context_sdk_power_manager)
    }
    /// Original alarm_manager, preserving the original nullable manager result.
    pub fn alarm_manager(&self) -> Result<Option<AlarmManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_alarm_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context alarm_manager result")?;
        Ok(result.map(|owner| AlarmManager(unsafe { native_application_abi::SharedReference::from_owned(owner) })))
    }
    /// Original pac_proxy_manager, preserving the original nullable manager result.
    pub fn pac_proxy_manager(&self) -> Result<Option<PacProxyManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_pac_proxy_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context pac_proxy_manager result")?;
        Ok(result.map(|owner| PacProxyManager(unsafe { native_application_abi::SharedReference::from_owned(owner) })))
    }
    /// Original telephony_manager, preserving the original nullable manager result.
    pub fn telephony_manager(&self) -> Result<Option<TelephonyManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_telephony_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context telephony_manager result")?;
        Ok(result.map(|owner| TelephonyManager(unsafe { native_application_abi::SharedReference::from_owned(owner) })))
    }
    /// Original subscription_manager, preserving the original non-null manager result.
    pub fn subscription_manager(&self) -> Result<SubscriptionManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_subscription_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context subscription_manager result")?;
        Ok(SubscriptionManager(unsafe { native_application_abi::SharedReference::from_owned(
            result.expect("original non-null SubscriptionManager"),
        ) }))
    }
    /// Original notification_manager, preserving the original nullable manager result.
    pub fn notification_manager(&self) -> Result<Option<NotificationManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_notification_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context notification_manager result")?;
        Ok(result.map(|reference| NotificationManager(unsafe { native_application_abi::SharedReference::from_owned(reference) })))
    }
    /// Original dropbox_manager, preserving the original nullable manager result.
    pub fn dropbox_manager(&self) -> Result<Option<DropBoxManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_dropbox_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context dropbox_manager result")?;
        Ok(result.map(|owner| DropBoxManager(unsafe { native_application_abi::SharedReference::from_owned(owner) })))
    }
    /// Original stats_manager, preserving the original non-null manager result.
    pub fn stats_manager(&self) -> Result<StatsManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_stats_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context stats_manager result")?;
        let manager = result.expect("original non-null StatsManager");
        Ok(StatsManager(unsafe { native_application_abi::SharedReference::from_owned(manager) }, self.clone()))
    }
    /// Same original cached manager lookup; a missing service remains null.
    pub fn app_prediction_manager(&self)->Result<Option<AppPredictionManager>,Error>{
        let mut result:Option<Result<Option<Reference>,Error>>=None;
        unsafe{native_context_sdk_app_prediction_manager(self.base.object.as_ptr(),receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>,Error>>).cast());}
        Ok(result.expect("synchronous Context AppPredictionManager result")?.map(AppPredictionManager))
    }
    /// Original activity_manager, preserving the original non-null manager result.
    pub fn activity_manager(&self) -> Result<ActivityManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_activity_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context activity_manager result")?;
        Ok(ActivityManager(result.expect("original non-null ActivityManager")))
    }
    /// Original device_policy_manager, preserving the original nullable manager result.
    pub fn device_policy_manager(&self) -> Result<Option<DevicePolicyManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_device_policy_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context device_policy_manager result")?;
        Ok(result.map(|reference| DevicePolicyManager(unsafe { native_application_abi::SharedReference::from_owned(reference) })))
    }
    /// Original tethering_manager, preserving the original non-null manager result.
    pub fn tethering_manager(&self) -> Result<TetheringManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_tethering_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context tethering_manager result")?;
        Ok(TetheringManager(result.expect("original non-null TetheringManager"), self.clone()))
    }
    /// Original network_policy_manager, preserving the original nullable manager result.
    pub fn network_policy_manager(&self) -> Result<Option<NetworkPolicyManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_network_policy_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context network_policy_manager result")?;
        Ok(result.map(|reference| NetworkPolicyManager(
            unsafe { native_application_abi::SharedReference::from_owned(reference) }, self.clone(),
        )))
    }
    /// Original network_stats_manager, preserving the original nullable manager result.
    pub fn network_stats_manager(&self) -> Result<Option<NetworkStatsManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_network_stats_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context network_stats_manager result")?;
        Ok(result.map(|reference| NetworkStatsManager(unsafe { native_application_abi::SharedReference::from_owned(reference) }, self.clone())))
    }
    /// Original connectivity_manager, preserving the original nullable manager result.
    pub fn connectivity_manager(&self) -> Result<Option<ConnectivityManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_connectivity_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context connectivity_manager result")?;
        Ok(result.map(|reference| ConnectivityManager(reference, self.clone())))
    }
    /// Original dns_resolver_service_manager, preserving the original nullable manager result.
    pub fn dns_resolver_service_manager(&self) -> Result<Option<DnsResolverServiceManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_dns_resolver_service_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let result = result.expect("synchronous Context dns_resolver_service_manager result")?;
        Ok(result.map(DnsResolverServiceManager))
    }
}

/// Opaque original Context-cached TextServicesManager lease, not a spell-checker authority.
#[derive(Clone)]
pub struct TextServicesManager(Reference);
impl TextServicesManager {
    /// Borrow of the same original class root, with no access to private fields.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}

impl Context {
    /// Original display IMM getter; the returned lease is the same full cached instance.
    pub fn input_method_manager(&self)
        -> Result<Option<native_input_method_manager_client::InputMethodManager>, Error> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_context_sdk_context_input_method_manager(
            self.base.object.as_ptr(), output.as_mut_ptr(), &mut present) };
        if !failure.is_null() {
            return Err(Error::Original(unsafe { CallbackFailure::from_owned_handle(failure) }));
        }
        Ok(if present { Some(unsafe { output.assume_init() }) } else { None })
    }

    /// Original cached TSM getter; null is only the actual Registry's caught
    /// ServiceNotFound outcome, never a constructor with a missing service.
    pub fn text_services_manager(&self) -> Result<Option<TextServicesManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_context_text_services_manager(self.base.object.as_ptr(),
            receive_reference, (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        Ok(result.expect("synchronous Context TSM result")?.map(TextServicesManager))
    }
}
extern "C" {
    fn native_context_sdk_context_input_method_manager(context: *const c_void,
        output: *mut native_input_method_manager_client::InputMethodManager, present: *mut bool)
        -> *mut c_void;
    fn native_context_sdk_context_text_services_manager(context: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
}

/// Opaque view of the same Context-selected PackageManager; no manager state lives in this facade.
#[repr(transparent)]
#[derive(Clone)]
pub struct PackageManager(SharedReference);
impl PackageManager {
    fn as_reference(&self) -> &Reference { self.0.as_reference() }
}

/// Opaque lease of the same cached SliceManager; no SliceService state lives in the APP.
#[derive(Clone)]
pub struct SliceManager(Reference);
impl Context {
    /// Original SliceManager getter. An actual missing service may return null, with SSR's
    /// logging/finally/retry preserved; it is not an unimplemented-manager fallback.
    pub fn slice_manager(&self) -> Result<Option<SliceManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_slice_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        Ok(result.expect("synchronous original SliceManager getter")?.map(SliceManager))
    }
}
extern "C" {
    fn native_context_sdk_slice_manager(context: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
}

/// Opaque view of the same Context-selected AppOpsManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct AppOpsManager(native_application_abi::SharedReference);

/// Opaque view of the same Context-selected UserManager; no manager state lives in this facade.
#[repr(transparent)]
#[derive(Clone)]
pub struct UserManager(SharedReference);
/// Same service-returned UserInfo snapshot representation. This AIDL value
/// contains no UserManager/UserController owner or registry state.
pub use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRecord::NativeUserRecord as UserProfile;
/// Same User Binder interface underlying the profile results exposed here.
pub use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::INativeUser::INativeUser as NativeUserService;
/// Original UserInfo.isManagedProfile delegates to UserManager's userType predicate,
/// not the legacy flag bit. The actual User service snapshot owns the string value.
pub fn user_info_is_managed_profile(info: &UserProfile) -> bool {
    info.userType == "android.os.usertype.profile.MANAGED"
}

/// Opaque view of the same Context-selected SystemConfigManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct SystemConfigManager(native_application_abi::SharedReference);

/// Opaque view of the same Context-selected PowerManager; no manager state lives in this facade.
#[repr(transparent)]
#[derive(Clone)]
pub struct PowerManager(SharedReference);

impl UserManager {
    /// Admits a lease issued by the original UserManager provider.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        shared_manager(reference, ReferenceClass::CONTEXT_USER_MANAGER).map(Self)
    }
    /// Original no-argument Context-user selection and same UserManager unlocked cache.
    pub fn is_user_unlocked(&self) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_user_manager_is_user_unlocked(self.0.as_ptr(), parcel, receive, output)
        })
    }
    /// Original no-argument Context-user selection and the shared profile-type cache.
    pub fn is_managed_profile(&self) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_user_manager_is_managed_profile(self.0.as_ptr(), parcel, receive, output)
        })
    }
}
impl UserManager {
    /// Original getProfiles(user): one shared User service query, including its
    /// disabled profiles, copied only when the actual UserTracker saves them.
    pub fn profiles(&self, user: i32) -> Result<Vec<UserProfile>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_user_manager_profiles(self.0.as_ptr(), user, parcel, receive, output)
        })
    }
}
impl ActivityManager {
    /// Original same-manager isLowRamDevice delegates to the shared static Build decision.
    pub fn is_low_ram_device(&self) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_activity_manager_is_low_ram_device(self.0.as_ptr(), parcel, receive, output)
        })
    }
}
extern "C" {
    fn native_context_sdk_user_manager_profiles(owner: *const c_void, user: i32,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_user_manager_is_managed_profile(owner: *const c_void,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_activity_manager_is_low_ram_device(owner: *const c_void,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
}
impl PowerManager {
    /// Admits a lease issued by the original PowerManager provider.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        shared_manager(reference, ReferenceClass::CONTEXT_POWER_MANAGER).map(Self)
    }
    /// Original deprecated boolean overload: event OTHER and only NO_CHANGE_LIGHTS.
    pub fn user_activity(&self, when: i64, no_change_lights: bool) -> Result<(), Error> {
        self.user_activity_with_event(when, 0, i32::from(no_change_lights))
    }
    /// Original System API operation; display and all authority remain Framework-owned.
    pub fn user_activity_with_event(&self, when: i64, event: i32, flags: i32) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_power_user_activity(self.0.as_ptr(), when, event, flags, receive, output)
        })
    }
}
impl PackageManager {
    /// Admits a lease issued by the original PackageManager provider.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        shared_manager(reference, ReferenceClass::CONTEXT_PACKAGE_MANAGER).map(Self)
    }
}
extern "C" {
    fn native_context_sdk_user_manager_is_user_unlocked(owner: *const c_void,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_power_user_activity(owner: *const c_void, when: i64,
        event: i32, flags: i32, receive: Complete, output: *mut c_void);
}

/// Opaque view of the same Context-selected AlarmManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct AlarmManager(native_application_abi::SharedReference);

/// Opaque view of the same Context-selected PacProxyManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct PacProxyManager(native_application_abi::SharedReference);

/// Opaque view of the same Context-selected TelephonyManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct TelephonyManager(native_application_abi::SharedReference);

/// Opaque view of the same Context-selected SubscriptionManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct SubscriptionManager(native_application_abi::SharedReference);

/// Opaque same Context-cached TelecomManager; its Binder/death cache stays in Framework.
#[derive(Clone)]
pub struct TelecomManager(Reference);
impl Context {
    /// Original TELECOM_SERVICE CachedServiceFetcher, even when the Binder is absent.
    pub fn telecom_manager(&self) -> Result<Option<TelecomManager>, Error> {
        extern "C" { fn native_context_sdk_telecom_manager(context: *const c_void,
            receive: ReferenceResult, output: *mut c_void); }
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_telecom_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous original TelecomManager result").map(|value| value.map(TelecomManager))
    }
}
impl TelecomManager {
    fn dialer_package(&self, system: bool) -> Result<Option<Vec<u16>>, Error> {
        extern "C" { fn native_context_sdk_telecom_dialer_package(manager: *const c_void,
            system: bool, parcel: *mut c_void, receive: Complete, output: *mut c_void); }
        let mut parcel = Parcel::new();
        void_call(|receive, output| unsafe { native_context_sdk_telecom_dialer_package(self.0.as_ptr(),
            system, parcel.as_native_mut().cast(), receive, output) })?;
        unsafe { parcel.set_data_position(0).map_err(Error::Parcel)?; }
        parcel.read().map_err(Error::Parcel)
    }
    /// Original nullable default dialer package; only RemoteException is logged and returns null.
    pub fn default_dialer_package(&self) -> Result<Option<Vec<u16>>, Error> { self.dialer_package(false) }
    /// Original nullable system dialer package through the same process-shared service cache.
    pub fn system_dialer_package(&self) -> Result<Option<Vec<u16>>, Error> { self.dialer_package(true) }
}

/// Opaque view of the same Context-selected NotificationManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct NotificationManager(native_application_abi::SharedReference);
/// Snapshot returned by getZenModeConfig. The allocating Framework owns its fields and equality.
pub struct ZenModeConfig(native_application_abi::SharedReference);
impl PartialEq for ZenModeConfig {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_context_sdk_zen_mode_config_equals(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl NotificationManager {
    /// Original authorized configuration read using the shared NotificationManager Binder.
    pub fn zen_mode_config(&self) -> Result<Option<ZenModeConfig>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        owned_callback_result(unsafe { native_context_sdk_notification_zen_mode_config(
            self.0.as_ptr(), &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| ZenModeConfig(unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) })))
    }
    /// Original single ordered create call; genuine Channel objects remain in Frame.
    pub fn create_notification_channels(&self, channels: &[native_notification_channel_sdk::NotificationChannel])
        -> Result<(), CallbackFailure> {
        let references: Vec<_> = channels.iter().map(|channel| *channel.as_reference()).collect();
        owned_callback_result(unsafe { native_context_sdk_notification_create_channels(self.0.as_ptr(),
            references.as_ptr(), references.len()) })
    }
    /// Original one-channel overload delegates to that same create-list API.
    pub fn create_notification_channel(&self, channel: &native_notification_channel_sdk::NotificationChannel)
        -> Result<(), CallbackFailure> {
        self.create_notification_channels(std::slice::from_ref(channel))
    }
    /// Original delete invocation, without a client cache or policy substitute.
    pub fn delete_notification_channel(&self, id: &str) -> Result<(), CallbackFailure> {
        owned_callback_result(unsafe { native_context_sdk_notification_delete_channel(self.0.as_ptr(),
            id.as_ptr(), id.len()) })
    }
}
fn owned_callback_result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

impl Context {
    /// Original getApplicationInfo().processName, not the currently bound process name.
    /// The nullable field belongs to the same package's original ApplicationInfo snapshot.
    pub fn application_info_process_name(&self) -> Result<Option<Vec<u16>>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_application_info_process_name(self.base.object.as_ptr(), parcel, receive, output)
        })
    }
}
extern "C" {
    fn native_context_sdk_notification_zen_mode_config(owner: *const c_void,
        present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_context_sdk_zen_mode_config_equals(first: *const c_void, second: *const c_void) -> bool;
    fn native_context_sdk_notification_create_channels(owner: *const c_void,
        channels: *const native_notification_channel_sdk::ChannelReference, length: usize) -> *mut c_void;
    fn native_context_sdk_notification_delete_channel(owner: *const c_void, id: *const u8, length: usize) -> *mut c_void;
    fn native_context_sdk_application_info_process_name(context: *const c_void,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
}

/// Opaque view of the same Context-selected DropBoxManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct DropBoxManager(native_application_abi::SharedReference);
impl DropBoxManager {
    /// Borrows the original getter-issued manager lease for same-build platform
    /// owner calls. The payload layout remains private to its allocating owner.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}

/// Opaque view of the same Context-selected StatsManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct StatsManager(native_application_abi::SharedReference, Context);

/// Same original nullable AppPredictionManager object. Prediction sessions are
/// outside this selected lookup and have no fabricated successful SDK method.
#[derive(Clone)]
pub struct AppPredictionManager(Reference);
impl StatsManager {
    /// Same original queued pull API, with independent complete declaring
    /// source metadata retained by the original resident Provider.
    pub fn set_pull_atom_callback_queued_with_source(&self,atom:i32,
        metadata:Option<&native_stats_manager_client::PullAtomMetadata>,
        executor:std::sync::Arc<dyn native_stats_manager_client::StatsPullExecutor>,
        callback:std::sync::Arc<dyn native_stats_manager_client::StatsPullAtomCallback>,source:&Reference)
        ->Result<(),CallbackFailure>{
        native_stats_manager_client::StatsManager::from_reference(self.0.as_reference())
            .set_pull_atom_callback_queued_with_source(atom,metadata,executor,callback,source)
            .map_err(native_stats_manager_client::Error::into_callback_failure)
    }
    /// Same Context-selected StatsManager object, not a new manager or service
    /// lookup. The existing StatsD API SDK retains the original allocation.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original clearPullAtomCallback on this same manager; its existing SDK
    /// preserves RuntimeException/RemoteException wrapping in the shared owner.
    pub fn clear_pull_atom_callback(&self, atom: i32) -> Result<(), CallbackFailure> {
        native_stats_manager_client::StatsManager::from_reference(self.0.as_reference())
            .clear_pull_atom_callback(atom)
            .map_err(native_stats_manager_client::Error::into_callback_failure)
    }
}

/// Opaque view of the same Context-selected ActivityManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct ActivityManager(Reference);

/// Opaque view of the same Context-selected DevicePolicyManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct DevicePolicyManager(native_application_abi::SharedReference);

impl DevicePolicyManager {
    /// Original credential-attempt reporting on the retained DevicePolicyManager.
    pub fn report_password_attempt(&self, user: i32, matched: bool) -> Result<(), Error> {
        extern "C" {
            fn native_context_sdk_device_policy_report_password_attempt(owner: *const c_void, user: i32,
                matched: bool, receive: Complete, output: *mut c_void);
        }
        void_call(|receive, output| unsafe {
            native_context_sdk_device_policy_report_password_attempt(self.0.as_ptr(), user, matched, receive, output)
        })
    }
    /// Original Keyguard secured/dismissed reporting.
    pub fn report_keyguard_event(&self, user: i32, secured: bool) -> Result<(), Error> {
        extern "C" {
            fn native_context_sdk_device_policy_report_keyguard_event(owner: *const c_void, user: i32,
                secured: bool, receive: Complete, output: *mut c_void);
        }
        void_call(|receive, output| unsafe {
            native_context_sdk_device_policy_report_keyguard_event(self.0.as_ptr(), user, secured, receive, output)
        })
    }
    /// Original administrator secondary lockscreen requirement for this user.
    pub fn is_secondary_lockscreen_enabled(&self, user: i32) -> Result<bool, Error> {
        extern "C" {
            fn native_context_sdk_device_policy_is_secondary_lockscreen_enabled(owner: *const c_void, user: i32,
                parcel: *mut c_void, receive: Complete, output: *mut c_void);
        }
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_device_policy_is_secondary_lockscreen_enabled(self.0.as_ptr(), user, parcel, receive, output)
        })
    }

    /// The original maximum lock time for the aggregate policy and selected user.
    pub fn maximum_time_to_lock(&self, user: i32) -> Result<i64, Error> {
        extern "C" {
            fn native_context_sdk_device_policy_maximum_time_to_lock(owner: *const c_void, user: i32,
                parcel: *mut c_void, receive: Complete, output: *mut c_void);
        }
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_device_policy_maximum_time_to_lock(self.0.as_ptr(), user, parcel, receive, output)
        })
    }
}

/// Opaque view of the same Context-selected TetheringManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct TetheringManager(Reference, Context);

/// Opaque view of the same Context-selected NetworkPolicyManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct NetworkPolicyManager(native_application_abi::SharedReference, Context);

/// Opaque view of the same Context-selected NetworkStatsManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct NetworkStatsManager(native_application_abi::SharedReference, Context);

/// Opaque view of the same Context-selected ConnectivityManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct ConnectivityManager(Reference, Context);

/// Opaque view of the same Context-selected DnsResolverServiceManager; no manager state lives in this facade.
#[derive(Clone)]
pub struct DnsResolverServiceManager(Reference);

impl NetworkStatsManager {
    /// Actual API object view; only its original same-APEX owner may operate on private fields.
    pub fn as_abi(&self) -> &Reference { let _context = &self.1; self.0.as_reference() }
}
impl ConnectivityManager {
    /// Original module-lib API, invoked through the existing CM SDK producer/Binder transaction.
    pub fn system_ready(&self) -> Result<(), Error> {
        let _context = &self.1;
        native_connectivity_manager_client::ConnectivityManager::from_reference(&self.0)
            .system_ready().map_err(Error::Framework)
    }
}
impl DnsResolverServiceManager {
    /// Actual module-created API object view, not a private Binder getter.
    pub fn as_abi(&self) -> &Reference { &self.0 }
}
impl TetheringManager {
    /// Pure SDK lease of the actual same Context-cached manager.
    pub fn client(&self) -> std::sync::Arc<native_tethering_manager_client::TetheringManager> {
        native_tethering_manager_client::TetheringManager::from_reference_with_context(
            &self.0, self.1.as_abi().object.as_reference())
    }
}

extern "C" {
    fn native_context_sdk_context_check_permission(owner: *const c_void, permission: Text, pid: i32, uid: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_context_check_calling_or_self_permission(owner: *const c_void, permission: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_context_enforce_calling_or_self_permission(owner: *const c_void, permission: Text, message: Text, receive: Complete, output: *mut c_void);
    fn native_context_sdk_context_enforce_calling_permission(owner: *const c_void, permission: Text, message: Text, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_installed_package_permissions_as_user(owner: *const c_void, flags: i64, user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_package_permissions_as_user(owner: *const c_void, package: Text, user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_connectivity_resource_activities(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_package_info_match_apex(owner: *const c_void,
        package: Text, parcel: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, bool, StatusRef, *mut c_void), output: *mut c_void);
    fn native_context_sdk_package_manager_packages_for_uid(owner: *const c_void, uid: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_name_for_uid(owner: *const c_void, uid: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_package_manager_has_system_feature(owner: *const c_void, name: Text, version: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_app_ops_manager_check_package(owner: *const c_void, uid: i32, package: Text, receive: Complete, output: *mut c_void);
    fn native_context_sdk_user_manager_user_handles(owner: *const c_void, exclude_dying: bool, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_system_config_manager_system_permission_uids(owner: *const c_void, permission: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_device_policy_manager_is_device_owner_app(owner: *const c_void, package: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void);
}

impl Context {
    /// Original check_permission; nullable replies and the actual exception lease are preserved.
    pub fn check_permission(&self, permission: Option<&str>, pid: i32, uid: i32) -> Result<i32, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_context_check_permission(self.base.object.as_ptr(), Text::optional(permission), pid, uid, parcel, receive, output)
        })
    }
}

impl Context {
    /// Original check_calling_or_self_permission; nullable replies and the actual exception lease are preserved.
    pub fn check_calling_or_self_permission(&self, permission: &str) -> Result<i32, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_context_check_calling_or_self_permission(self.base.object.as_ptr(), Text::required(permission), parcel, receive, output)
        })
    }
}

impl Context {
    /// Original caller-only enforcement on the inbound Binder thread.
    pub fn enforce_calling_permission(&self, permission: &str, message: Option<&str>) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_context_enforce_calling_permission(self.base.object.as_ptr(),
                Text::required(permission), Text::optional(message), receive, output)
        })
    }

    /// Original enforce_calling_or_self_permission; nullable replies and the actual exception lease are preserved.
    pub fn enforce_calling_or_self_permission(&self, permission: &str, message: Option<&str>) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_context_enforce_calling_or_self_permission(self.base.object.as_ptr(), Text::required(permission), Text::optional(message), receive, output)
        })
    }
}

impl PackageManager {
    /// Original installed_package_permissions_as_user; nullable replies and the actual exception lease are preserved.
    pub fn installed_package_permissions_as_user(&self, flags: i64, user: i32) -> Result<Vec<InstalledPackageInfo>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_installed_package_permissions_as_user(self.0.as_ptr(), flags, user, parcel, receive, output)
        })
    }
}

impl PackageManager {
    /// Original package_permissions_as_user; nullable replies and the actual exception lease are preserved.
    pub fn package_permissions_as_user(&self, package: &str, user: i32) -> Result<Option<InstalledPackageInfo>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_package_permissions_as_user(self.0.as_ptr(), Text::required(package), user, parcel, receive, output)
        })
    }
}

impl PackageManager {
    /// Original connectivity_resource_activities; nullable replies and the actual exception lease are preserved.
    pub fn connectivity_resource_activities(&self) -> Result<Vec<ResourceActivity>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_connectivity_resource_activities(self.0.as_ptr(), parcel, receive, output)
        })
    }
}

impl PackageManager {
    /// Original getPackageInfo(MATCH_APEX), including its producer-declared checked failure.
    pub fn package_info_match_apex(&self, package: &str) -> Result<PackageInfo, Error> {
        // API: M:android.content.pm.PackageManager#getPackageInfo(String,int)
        unsafe extern "C" fn receive(output: *mut c_void, missing: bool, status: StatusRef,
            failure: *mut c_void) {
            *output.cast::<Option<Result<(), Error>>>() = Some(if missing {
                Err(Error::NameNotFound(CallbackFailure::from_owned_handle(failure)))
            } else { copied_error(status, failure) });
        }
        let mut parcel = Parcel::new();
        let mut result = None;
        unsafe { native_context_sdk_package_manager_package_info_match_apex(self.0.as_ptr(),
            Text::required(package), parcel.as_native_mut().cast(), receive,
            (&mut result as *mut Option<Result<(), Error>>).cast()); }
        result.expect("synchronous getPackageInfo SDK completion")?;
        unsafe { parcel.set_data_position(0).map_err(Error::Parcel)?; }
        parcel.read().map_err(Error::Parcel)
    }
}

impl PackageManager {
    /// Original packages_for_uid; nullable replies and the actual exception lease are preserved.
    pub fn packages_for_uid(&self, uid: i32) -> Result<Option<Vec<String>>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_packages_for_uid(self.0.as_ptr(), uid, parcel, receive, output)
        })
    }
}

impl PackageManager {
    /// Original name_for_uid; nullable replies and the actual exception lease are preserved.
    pub fn name_for_uid(&self, uid: i32) -> Result<Option<String>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_name_for_uid(self.0.as_ptr(), uid, parcel, receive, output)
        })
    }
}

impl PackageManager {
    /// Original has_system_feature; nullable replies and the actual exception lease are preserved.
    pub fn has_system_feature(&self, name: Option<&str>, version: i32) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_package_manager_has_system_feature(self.0.as_ptr(), Text::optional(name), version, parcel, receive, output)
        })
    }

    /// Original cached ApplicationPackageManager safe-mode read, preserving its
    /// actual Throwable rather than introducing an intermediate value Parcel.
    pub fn is_safe_mode(&self) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_context_sdk_package_manager_is_safe_mode(owner: *const c_void,
            output: *mut bool) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        owned_callback_result(unsafe {
            native_context_sdk_package_manager_is_safe_mode(self.0.as_ptr(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
}

impl AppOpsManager {
    /// Original check_package; nullable replies and the actual exception lease are preserved.
    pub fn check_package(&self, uid: i32, package: &str) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_app_ops_manager_check_package(self.0.as_ptr(), uid, Text::required(package), receive, output)
        })
    }
}

impl UserManager {
    /// Original user_handles; nullable replies and the actual exception lease are preserved.
    pub fn user_handles(&self, exclude_dying: bool) -> Result<Vec<i32>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_user_manager_user_handles(self.0.as_ptr(), exclude_dying, parcel, receive, output)
        })
    }
}

impl SystemConfigManager {
    /// Original system_permission_uids; nullable replies and the actual exception lease are preserved.
    pub fn system_permission_uids(&self, permission: Option<&str>) -> Result<Option<Vec<i32>>, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_system_config_manager_system_permission_uids(self.0.as_ptr(), Text::optional(permission), parcel, receive, output)
        })
    }
}

impl DevicePolicyManager {
    /// Original is_device_owner_app; nullable replies and the actual exception lease are preserved.
    pub fn is_device_owner_app(&self, package: Option<&str>) -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_device_policy_manager_is_device_owner_app(self.0.as_ptr(), Text::optional(package), parcel, receive, output)
        })
    }
}

extern "C" {
    fn native_condition_variable_sdk_new() -> Reference;
    fn native_condition_variable_sdk_open(owner: *const c_void);
    fn native_condition_variable_sdk_block(owner: *const c_void);
    fn native_remote_callback_list_sdk_new() -> Reference;
    fn native_remote_callback_list_sdk_begin(owner: *const c_void, count: *mut usize,
        snapshot: *mut *mut c_void) -> *mut c_void;
    fn native_remote_callback_list_sdk_finish(snapshot: *mut c_void) -> *mut c_void;
    fn native_remote_callback_list_sdk_snapshot_release(snapshot: *mut c_void);
}
/// One original sticky ConditionVariable, with no local condition/monitor/interrupt state.
pub struct ConditionVariable(native_application_abi::SharedReference);
impl ConditionVariable {
    /// Original default constructor, initially closed.
    pub fn new() -> Self { Self(unsafe { native_application_abi::SharedReference::from_owned(native_condition_variable_sdk_new()) }) }
    /// Original synchronized open on this same object.
    pub fn open(&self) { unsafe { native_condition_variable_sdk_open(self.0.as_ptr()); } }
    /// Original indefinite block; no extra waiter, queue or thread is created here.
    pub fn block(&self) { unsafe { native_condition_variable_sdk_block(self.0.as_ptr()); } }
}
impl Default for ConditionVariable { fn default() -> Self { Self::new() } }
/// One original RemoteCallbackList; membership/death/active-broadcast state is opaque.
pub struct RemoteCallbackList(native_application_abi::SharedReference);
impl RemoteCallbackList {
    /// Original constructor, returning an owner-local list lease without registration.
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self(unsafe { native_application_abi::SharedReference::from_owned(native_remote_callback_list_sdk_new()) }))
    }
    /// Original beginBroadcast with its existing native finally lease behavior.
    pub fn begin_broadcast(&self) -> Result<CallbackSnapshot, Error> {
        let mut count = 0;
        let mut snapshot = std::ptr::null_mut();
        let failure = unsafe { native_remote_callback_list_sdk_begin(self.0.as_ptr(), &mut count, &mut snapshot) };
        unsafe { copied_error(StatusRef::OK, failure)?; }
        Ok(CallbackSnapshot { original: snapshot, count })
    }
}
/// Original active-broadcast lease, not a local copy of the registration list.
pub struct CallbackSnapshot { original: *mut c_void, count: usize }
impl CallbackSnapshot {
    /// Reads the count returned at beginBroadcast, exactly as the original snapshot length.
    pub fn is_empty(&self) -> bool { self.count == 0 }
    /// Consumes this lease at the existing finishBroadcast point; errors are not swallowed.
    pub fn finish(mut self) -> Result<(), Error> {
        let original = std::mem::replace(&mut self.original, std::ptr::null_mut());
        let failure = unsafe { native_remote_callback_list_sdk_finish(original) };
        unsafe { copied_error(StatusRef::OK, failure) }
    }
}
impl Drop for CallbackSnapshot {
    fn drop(&mut self) {
        if !self.original.is_null() {
            unsafe { native_remote_callback_list_sdk_snapshot_release(self.original); }
        }
    }
}

use native_drawable_client::Drawable;
impl Context{
    /// Original Context.getDrawable with this same Context's Resources and Theme.
    pub fn drawable(&self,id:u32)->Result<Option<Drawable>,CallbackFailure>{
        extern "C" {
            fn native_context_sdk_context_drawable(
                context: *const c_void, id: u32, output: *mut native_drawable_client::class_abi::DrawableValue, present: *mut bool,
            ) -> *mut c_void;
        }
        let mut result = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe {
            native_context_sdk_context_drawable(
                self.base.object.as_ptr(), id, result.as_mut_ptr(), &mut present,
            )
        };
        if failure.is_null() {
            Ok(present.then(|| unsafe { Drawable::from_value(result.assume_init()) }))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
impl DevicePolicyManager{
    /// Original selected getResources/getDrawable chain; a null Supplier result stays null.
    pub fn resource_drawable<F>(&self,id:&str,style:&str,drawable_source:&str,
        source:&native_application_abi::SourceBinding,default:F)->Result<Option<Drawable>,CallbackFailure>
        where F:FnOnce()->Result<Option<Drawable>,CallbackFailure>{
        // API: M:android.app.admin.DevicePolicyResourcesManager#getDrawable(String,String,String,java.util.function.Supplier<android.graphics.drawable.Drawable>)
        unsafe extern "C" fn load<F>(data:*mut c_void,output:*mut Reference,present:*mut bool)->*mut c_void
            where F:FnOnce()->Result<Option<Drawable>,CallbackFailure>{
            match (*data.cast::<Option<F>>()).take().expect("original synchronous Supplier evaluated once")(){
                Ok(value)=>{present.write(value.is_some());if let Some(value)=value{output.write(value.as_reference().clone());}std::ptr::null_mut()},
                Err(original)=>original.into_owned_handle()}
        }
        extern "C"{fn native_context_sdk_device_policy_resources_drawable(manager:*const c_void,id:Text,style:Text,drawable_source:Text,
            default:unsafe extern "C" fn(*mut c_void,*mut Reference,*mut bool)->*mut c_void,default_object:*mut c_void,
            source:*const Reference,output:*mut native_drawable_client::class_abi::DrawableValue,present:*mut bool)->*mut c_void;}
        let root=source.rooted().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotConnected,"DPM drawable Supplier source retired")))?;
        let mut default=Some(default);let mut result=std::mem::MaybeUninit::uninit();let mut present=false;
        let failure=unsafe{native_context_sdk_device_policy_resources_drawable(self.0.as_ptr(),Text::required(id),Text::required(style),
            Text::required(drawable_source),load::<F>,(&mut default as *mut Option<F>).cast(),&root,result.as_mut_ptr(),&mut present)};
        if failure.is_null(){Ok(present.then(|| unsafe { Drawable::from_value(result.assume_init()) }))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}

pub use native_context_sdk_abi::PowerSaveState;

impl PowerManager {
    /// Original uncached service-specific state, including all fields and a nullable reply.
    pub fn power_save_state(&self, service_type: i32) -> Result<Option<PowerSaveState>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_power_get_power_save_state(owner: *const c_void,
                service_type: i32, present: *mut bool, output: *mut PowerSaveState) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::<PowerSaveState>::uninit();
        let mut present = false;
        let failure = unsafe {
            native_context_sdk_power_get_power_save_state(self.0.as_ptr(), service_type,
                &mut present, output.as_mut_ptr())
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(present.then(|| unsafe { output.assume_init() }))
    }
}

/// The original Framework AmbientDisplayConfiguration whose resource defaults are captured
/// in the constructor. The SDK retains only the allocating Framework object.
pub struct AmbientDisplayConfiguration(native_application_abi::SharedReference);

impl AmbientDisplayConfiguration {
    /// Original constructor using this same Context and its effective Resources.
    pub fn new(context: &Context) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_ambient_display_configuration_sdk_new(context: *const c_void,
                output: *mut Reference) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::<Reference>::uninit();
        let failure = unsafe {
            native_ambient_display_configuration_sdk_new(context.as_abi().object.as_ptr(), output.as_mut_ptr())
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Self(unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) }))
    }

    /// Queries the original Settings and configuration for the selected user.
    pub fn always_on_enabled(&self, user: i32) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_ambient_display_configuration_sdk_always_on(owner: *const c_void,
                user: i32, enabled: *mut bool) -> *mut c_void;
        }
        let mut enabled = false;
        let failure = unsafe {
            native_ambient_display_configuration_sdk_always_on(self.0.as_ptr(), user, &mut enabled)
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(enabled)
    }
}
