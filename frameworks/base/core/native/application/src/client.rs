// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless client for the shared Framework default Application, never a package-local copy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod image_facts;
pub mod image_factory;
use std::ffi::c_void;
use native_application_context_sdk::ApplicationReference;
pub use native_application_abi::{ActivityEvent, Context, Reference, SharedReference};
use native_application_abi::RegisteredReceiver;
/// Pre-created Context receiver object. Dropping it does not unregister an AMS registration.
#[derive(Clone)]
pub struct ActionReceiverLease(RegisteredReceiver);
/// One original ordered ResolveInfo component, with nullable manifest permission.
#[derive(Clone, Debug)]
pub struct SmsComponent {
    /// Manifest package for this ResolveInfo entry.
    pub package_name: String,
    /// Fully qualified component class.
    pub class_name: String,
    /// ApplicationInfo UID for the requested user.
    pub uid: i32,
    /// ActivityInfo/ServiceInfo permission, including explicit null.
    pub permission: Option<String>,
}
/// Retained view of this Application Context's original ApplicationPackageManager.
#[derive(Clone)]
pub struct SmsPackageManager(native_application_abi::SmsPackageManager);
/// Retained view of this Application Context's cached RoleManager.
#[derive(Clone)]
pub struct SmsRoleManager(native_application_abi::SmsRoleManager);
/// Retained view of this Application Context's cached AppOpsManager.
#[derive(Clone)]
pub struct SmsAppOpsManager(native_application_abi::SmsAppOpsManager);
/// Retained view of this Application Context's cached TelephonyManager.
#[derive(Clone)]
pub struct SmsTelephonyManager(native_application_abi::SmsTelephonyManager);
mod component_callbacks;
pub use component_callbacks::{
    ActivityLifecycleCallbacks, ActivityLifecycleObserver, ComponentCallbacks, MemoryCallbacks,
};
#[doc(hidden)]
pub use component_callbacks::MemoryCallbackParts;
extern "C" {
    fn native_application_get_resources(application: *mut c_void,
        output: *mut native_system_resources_client::ResourcesSdkView, present: *mut bool)
        -> *mut c_void;
    fn native_application_register_activity_lifecycle_callbacks(application: *mut c_void, callback: ActivityLifecycleCallbacks);
    fn native_application_unregister_activity_lifecycle_callbacks(application: *mut c_void, observer: *const ActivityLifecycleCallbacks);
    fn native_application_register_memory_callbacks(application: *mut c_void, callback: MemoryCallbacks<'_>)->*mut c_void;
    fn native_application_unregister_memory_callbacks(application: *mut c_void, identity: u64)->*mut c_void;
    fn native_application_on_low_memory(application: *mut c_void) -> *mut c_void;
    fn native_application_on_trim_memory(application: *mut c_void, level: i32) -> *mut c_void;
    fn native_application_new(issue: *mut native_application_abi::fields::LocalValueIssue,
        application: *mut ApplicationReference);
}
const UNATTACHED_CONTEXT: &str = "Application base context is not attached";

/// A reference to an Application base, shared by its package instance and Framework adapter.
pub struct Application(ApplicationReference, Option<native_view_client::MainValueFactory>);

impl From<Application> for ApplicationReference {
    fn from(application: Application) -> Self {
        application.0
    }
}

/// Retained actual LoadedApk Application and its attached Context operations. No client-side
/// Application, service cache, provider cache or preferences instance is constructed here.
#[derive(Clone)]
pub struct ApplicationContext {
    application: native_application_abi::SharedReference,
    context: native_application_abi::Context,
}
/// An inward field for a component owned by this SAME published Application.
/// The Context table still belongs to its original resident owner; the reverse
/// Application/code edge is weak. Use `rooted` BEFORE calling or publishing work.
#[derive(Clone)]
pub struct InwardApplicationContext {
    source: native_application_abi::SourceBinding,
    context: native_application_abi::Context,
}
impl InwardApplicationContext {
    /// Acquire this same published object, not currentApplication/a new Context.
    /// Keep the returned lease through calls and any callback/release RETURN;
    /// queue/registration consumers must retain it before accepting the work.
    pub fn rooted(&self) -> Result<ApplicationContext, native_handler_runtime::CallbackFailure> {
        let application = self.source.rooted_shared().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: original inward Application source was retired")))?;
        Ok(ApplicationContext { application, context: self.context.clone() })
    }
    /// Borrow only the same inward issuer, never an accepted-work strong lease.
    pub fn source_binding(&self) -> &native_application_abi::SourceBinding { &self.source }
}
impl From<native_application_abi::ApplicationContextResult> for ApplicationContext {
    fn from(result: native_application_abi::ApplicationContextResult) -> Self {
        let (application, context) = result.into_parts();
        Self { application, context }
    }
}
impl ApplicationContext {
    /// Original getApplicationContext lookup on a selected Provider/base Context.
    /// This issues the same resident Application plus its actual attached Context;
    /// it does not select ActivityThread.currentApplication or interpret APP data.
    pub fn from_context(context: &native_application_abi::Context) -> Option<Self> {
        context.application_context().map(Self::from)
    }
    /// Transfer this lookup into an inward field of its own published Application.
    /// Both strong handles are live while checking the resident allocation identity;
    /// no erased payload/vtable is read and no old strong Application is stored.
    pub fn into_inward(self, source: &native_application_abi::SourceBinding)
        -> Result<InwardApplicationContext, native_handler_runtime::CallbackFailure> {
        let original = source.rooted().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: original Application issuer was retired")))?;
        if self.application.as_ptr() != original.as_ptr() {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "NativeBoundary: inward Context and issuer are different published Applications")));
        }
        let Self { application, context } = self;
        let inward = InwardApplicationContext { source: source.clone(), context };
        drop(application);
        drop(original);
        Ok(inward)
    }
    /// Retains the actual Application reference already issued by getApplicationContext.
    /// It is receipt/object-code metadata, not another Context lookup or class query.
    /// A caller keeps this resident-owner lease outside foreign callbacks/releases so
    /// their allocating image cannot unload before the callback has returned.
    pub fn application_reference(&self) -> native_application_abi::Reference {
        self.shared_application_reference().into_reference()
    }
    /// Retains the resident Application receipt for transport or final release on another thread.
    pub fn shared_application_reference(&self) -> native_application_abi::SharedReference {
        self.application.clone()
    }
    /// Borrows the same attached Context API table; no Context or cache is constructed.
    pub fn as_abi(&self) -> &native_application_abi::Context { &self.context }
    /// Uses PackageManager from this retained Application Context and its original user.
    pub fn set_component_enabled_setting(&self, package: &str, class: &str,
        new_state: i32, flags: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        set_component_enabled_setting(&self.context, package, class, new_state, flags)
    }
    /// Repeats the original Application's ContextWrapper lookup; does not substitute `self`.
    pub fn application_context(&self) -> Result<Option<Self>, String> {
        Ok(Self::from_context(&self.context))
    }
    /// Identity of the original published Application, not a newly allocated Context envelope.
    pub fn is_same_instance(&self, other: &Self) -> bool {
        self.application.as_ptr() == other.application.as_ptr()
    }
    /// Original signed Context user, including explicit UserHandle values.
    pub fn user_id(&self) -> i32 {
        unsafe { (self.context.user_id)(self.context.object.as_ptr()) }
    }
    /// ContextImpl's named MODE_PRIVATE getter and original shared preferences cache.
    pub fn get_shared_preferences_named(&self, name: &str)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, native_handler_runtime::CallbackFailure> {
        let mut error = std::ptr::null_mut();
        let handle = unsafe { (self.context.shared_preferences_named)(self.context.object.as_ptr(),
            name.as_ptr(), name.len(), &mut error) };
        if !error.is_null() {
            // Rejecting a malformed simultaneous result also releases its independent lease.
            if !handle.is_null() { drop(unsafe {
                native_shared_preferences_client::NativeSharedPreferences::from_raw(handle)
            }); }
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
        else if handle.is_null() {
            Err(native_handler_runtime::CallbackFailure::new(NullPreferencesResult))
        }
        else { Ok(unsafe { native_shared_preferences_client::NativeSharedPreferences::from_raw(handle) }) }
    }
}
#[derive(Debug)]
struct NullPreferencesResult;
impl std::fmt::Display for NullPreferencesResult {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: Context preferences lookup returned null without an original failure")
    }
}
impl std::error::Error for NullPreferencesResult {}
impl Clone for Application {
    fn clone(&self) -> Self { Self(self.0.clone(), None) }
}
/// Resource failure forwarded through the Application's original Context.
#[derive(Debug)]
pub struct ResourceError {
    /// Whether the original Resources.NotFoundException catch applies.
    pub not_found: bool,
    /// Diagnostic supplied by the Context/Resources owner.
    pub message: String,
}
unsafe extern "C" fn receive_error(context: *mut c_void, data: *const u8, len: usize) {
    *context.cast::<String>() = std::str::from_utf8_unchecked(
        std::slice::from_raw_parts(data, len)).to_owned();
}

// Each changed Context API transfers exactly one original failure on nonzero status.
// Adopt it once; the numeric status alone never creates an Android Throwable class.
fn application_result(status: i32, failure: *mut c_void)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    if !failure.is_null() {
        Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
    } else if status == 0 {
        Ok(())
    } else {
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("NativeBoundary: Application operation status {status} has no original failure"))))
    }
}

impl Default for Application {
    fn default() -> Self { Self::new() }
}

impl Application {
    /// One inherited ContextWrapper.getResources evaluation, returning the original
    /// owned SDK object and its borrowed C handle without a second virtual getter.
    pub fn resources_sdk_view(&self)
        -> Result<Option<native_system_resources_client::ResourcesSdkView>, native_handler_runtime::CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_application_get_resources(self.0.as_ptr(),
            output.as_mut_ptr(), &mut present) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        Ok(if present { Some(unsafe { output.assume_init() }) } else { None })
    }

    /// Reads that same return as the ordinary opaque Resources SDK client. The APP
    /// neither resolves a System supplier nor imports the allocating Resources owner.
    pub fn resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, native_handler_runtime::CallbackFailure> {
        self.resources_sdk_view().map(|view|
            view.map(native_system_resources_client::Resources::from_sdk_view))
    }

    /// Same Application lease for the original platform owner.
    #[doc(hidden)]
    pub fn owner_reference(&self) -> &ApplicationReference { &self.0 }
}

impl From<ApplicationReference> for Application {
    fn from(reference: ApplicationReference) -> Self { Self(reference, None) }
}
/// Distinguishes Signature(String)'s argument rejection from Package/Binder query failures.
#[derive(Debug)]
pub struct SignatureQueryError {
    /// Only the decoder's IllegalArgumentException is caught by Role.
    pub invalid_signature: bool,
    /// The original owned failure, including its Throwable class/cause and code lease.
    pub original: native_handler_runtime::CallbackFailure,
}
impl SignatureQueryError {
    /// Transfers the same original failure when Role's Signature-only catch does not apply.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure { self.original }
}

/// The current APP's live PackageManager ProviderInfo projection.
#[derive(Clone, Debug)]
pub struct PackageProviderInfo {
    /// Manifest package name.
    pub package: String,
    /// Fully qualified Provider class name.
    pub class: String,
    /// Manifest ProviderInfo.enabled before per-user component overrides.
    pub enabled: bool,
    /// GET_META_DATA values, empty when that flag was not requested.
    pub metadata: Vec<PackageProviderMetaData>,
}

/// One typed manifest metadata value from Package's live result.
#[derive(Clone, Debug)]
pub struct PackageProviderMetaData {
    /// Metadata key.
    pub name: String,
    /// Package's original typed-value tag.
    pub kind: i32,
    /// String content for kind zero.
    pub text: String,
    /// Boolean, integer, float bits, or resource ID for non-string kinds.
    pub bits: i64,
}

unsafe extern "C" fn receive_provider_info(output: *mut c_void,
    info: *const native_application_abi::ProviderInfo) {
    let info = &*info;
    let read = |data, len| std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned();
    let metadata = std::slice::from_raw_parts(info.metadata, info.metadata_len).iter()
        .map(|entry| PackageProviderMetaData {
            name: read(entry.name, entry.name_len), kind: entry.kind,
            text: read(entry.text, entry.text_len), bits: entry.bits,
        }).collect();
    *output.cast::<Option<PackageProviderInfo>>() = Some(PackageProviderInfo {
        package: read(info.package, info.package_len),
        class: read(info.class, info.class_len), enabled: info.enabled, metadata,
    });
}

mod string_collector {
    use std::ffi::c_void;
    pub(super) unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, len: usize) {
        let value = if len == 0 { String::new() } else {
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len)).to_owned()
        };
        *output.cast::<Option<String>>() = Some(value);
    }
}

mod nullable_string_collector {
    use std::ffi::c_void;
    pub(super) unsafe extern "C" fn receive(output: *mut c_void, data: *const u8,
        len: usize, present: bool) {
        *output.cast::<Option<String>>() = present.then(||
            std::str::from_utf8_unchecked(if len == 0 { &[] }
                else { std::slice::from_raw_parts(data, len) }).to_owned());
    }
}

/// Reads getOpPackageName on this live selected Context through its original callback.
pub fn context_op_package_name(context: &Context)
    -> Result<String, native_handler_runtime::CallbackFailure> {
    let mut package: Option<String> = None;
    callback_result(unsafe { (context.op_package_name)(context.object.as_ptr(),
        (&mut package as *mut Option<String>).cast(), string_collector::receive) })?;
    package.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other,
            "Context returned no operation package name")))
}

/// Reads the selected Context's nullable attribution tag, preserving null versus empty.
pub fn context_attribution_tag(context: &Context) -> Option<String> {
    let mut tag = None;
    unsafe { (context.attribution_tag)(context.object.as_ptr(),
        (&mut tag as *mut Option<String>).cast(), nullable_string_collector::receive) };
    tag
}

impl Application {
    /// `ContextWrapper.getOpPackageName` on this Application's attached base Context.
    /// NotificationAssistantService reads it when setting the adjustment issuer, after bind;
    /// no package value is cached or substituted with the manifest package name.
    pub fn op_package_name(&self) -> Result<String, native_handler_runtime::CallbackFailure> {
        let mut package: Option<String> = None;
        let base = self.attached_context()?;
        callback_result(unsafe { (base.op_package_name)(base.object.as_ptr(),
            (&mut package as *mut Option<String>).cast(), string_collector::receive) })?;
        package.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Application Context returned no operation package name")))
    }
    /// Gets the original Context PackageManager without collecting SMS candidates yet.
    pub fn sms_package_manager(&self)
        -> Result<Option<SmsPackageManager>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            manager: *const native_application_abi::SmsPackageManager) {
            *output.cast::<Option<SmsPackageManager>>() = manager.as_ref().cloned()
                .map(SmsPackageManager);
        }
        let mut manager = None;
        let base = self.attached_context()?;
        let failure = unsafe { (base.sms_package_manager)(base.object.as_ptr(), receive,
            (&mut manager as *mut Option<SmsPackageManager>).cast()) };
        callback_result(failure)?;
        Ok(manager)
    }
    /// Gets the same Context CachedServiceFetcher RoleManager before reading Telephony config.
    pub fn sms_role_manager(&self)
        -> Result<Option<SmsRoleManager>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            manager: *const native_application_abi::SmsRoleManager) {
            *output.cast::<Option<SmsRoleManager>>() = manager.as_ref().cloned()
                .map(SmsRoleManager);
        }
        let mut manager = None;
        let base = self.attached_context()?;
        let failure = unsafe { (base.sms_role_manager)(base.object.as_ptr(), receive,
            (&mut manager as *mut Option<SmsRoleManager>).cast()) };
        callback_result(failure)?;
        Ok(manager)
    }
    /// Gets the Context CachedServiceFetcher AppOpsManager only at the selected-UID branch.
    pub fn sms_appops_manager(&self)
        -> Result<Option<SmsAppOpsManager>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            manager: *const native_application_abi::SmsAppOpsManager) {
            *output.cast::<Option<SmsAppOpsManager>>() = manager.as_ref().cloned()
                .map(SmsAppOpsManager);
        }
        let mut manager = None;
        let base = self.attached_context()?;
        let failure = unsafe { (base.sms_appops_manager)(base.object.as_ptr(), receive,
            (&mut manager as *mut Option<SmsAppOpsManager>).cast()) };
        callback_result(failure)?;
        Ok(manager)
    }
    /// Gets TelephonyManager before RoleManager, matching SmsApplication.getApplication order.
    pub fn sms_telephony_manager(&self)
        -> Result<Option<SmsTelephonyManager>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            manager: *const native_application_abi::SmsTelephonyManager) {
            *output.cast::<Option<SmsTelephonyManager>>() = manager.as_ref().cloned()
                .map(SmsTelephonyManager);
        }
        let mut manager = None;
        let base = self.attached_context()?;
        let failure = unsafe { (base.sms_telephony_manager)(base.object.as_ptr(), receive,
            (&mut manager as *mut Option<SmsTelephonyManager>).cast()) };
        callback_result(failure)?;
        Ok(manager)
    }
    /// ContextImpl.registerReceiver on this Application's actual base Context. The callback is
    /// invoked on ActivityThread's existing main Handler; dropping the lease does not unregister.
    pub fn new_action_receiver<F>(&self, receiver_class_name: &str,
        callback: F) -> Result<ActionReceiverLease, native_handler_runtime::CallbackFailure>
    where F: Fn(Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure>
        + Send + Sync + 'static {
        unsafe extern "C" fn retain<F>(data: *const c_void) {
            std::sync::Arc::increment_strong_count(data.cast::<F>());
        }
        unsafe extern "C" fn release<F>(data: *const c_void) {
            drop(std::sync::Arc::from_raw(data.cast::<F>()));
        }
        unsafe extern "C" fn on_receive<F>(data: *const c_void,
            action: *const u16, len: usize, present: bool) -> *mut c_void
        where F: Fn(Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> {
            let action = present.then(|| if len == 0 { &[][..] } else {
                std::slice::from_raw_parts(action, len)
            });
            match (*data.cast::<F>())(action) {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        unsafe extern "C" fn receive(output: *mut c_void,
            registered: *const RegisteredReceiver) {
            *output.cast::<Option<RegisteredReceiver>>() = registered.as_ref().cloned();
        }
        let callback = native_application_abi::ReceiverCallback {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                std::sync::Arc::into_raw(std::sync::Arc::new(callback)).cast(), retain::<F>, release::<F>,
            )) },
            on_receive: on_receive::<F>,
        };
        let mut registered: Option<RegisteredReceiver> = None;
        let base = self.attached_context()?;
        let failure = unsafe { (base.new_action_receiver)(base.object.as_ptr(),
            receiver_class_name.as_ptr(), receiver_class_name.len(),
            callback, receive, (&mut registered as *mut Option<RegisteredReceiver>).cast()) };
        callback_result(failure)?;
        registered.map(ActionReceiverLease).ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Context registered receiver without a lease")))
    }
    /// Original Application object identity, for Java collections using default equals/hashCode.
    pub fn is_same_instance(&self, other: &Self) -> bool { self.0.as_ptr() == other.0.as_ptr() }

    /// ApplicationPackageManager.resolveContentProvider using this Context's user and Binder.
    pub fn resolve_content_provider(&self, authority: &str, flags: i64)
        -> Result<Option<PackageProviderInfo>, String> {
        let mut info: Option<PackageProviderInfo> = None;
        let mut error = String::new();
        let base = self.base_context().ok_or_else(|| UNATTACHED_CONTEXT.to_owned())?;
        let status = unsafe { (base.resolve_content_provider)(base.object.as_ptr(),
            authority.as_ptr(), authority.len(), flags,
            (&mut info as *mut Option<PackageProviderInfo>).cast(),
            receive_provider_info, (&mut error as *mut String).cast(), receive_error) };
        if status == 0 { Ok(info) } else { Err(error) }
    }

    /// ApplicationPackageManager.getProviderInfo using this Context's user and Binder.
    pub fn provider_info(&self, package: &str, class: &str, flags: i64)
        -> Result<Option<PackageProviderInfo>, String> {
        let mut info: Option<PackageProviderInfo> = None;
        let mut error = String::new();
        let base = self.base_context().ok_or_else(|| UNATTACHED_CONTEXT.to_owned())?;
        let status = unsafe { (base.provider_info)(base.object.as_ptr(),
            package.as_ptr(), package.len(), class.as_ptr(), class.len(), flags,
            (&mut info as *mut Option<PackageProviderInfo>).cast(), receive_provider_info,
            (&mut error as *mut String).cast(), receive_error) };
        if status == 0 { Ok(info) } else { Err(error) }
    }

    /// Original explicit component-state getter, distinct from effective enabled state.
    pub fn component_enabled_setting(&self, package: &str, class: &str)
        -> Result<i32, String> {
        let mut state = 0;
        let mut error = String::new();
        let base = self.base_context().ok_or_else(|| UNATTACHED_CONTEXT.to_owned())?;
        let status = unsafe { (base.component_enabled_setting)(base.object.as_ptr(),
            package.as_ptr(), package.len(), class.as_ptr(), class.len(), &mut state,
            (&mut error as *mut String).cast(), receive_error) };
        if status == 0 { Ok(state) } else { Err(error) }
    }

    /// Registers the same original observer, preserving duplicate registrations.
    pub fn register_activity_lifecycle_callbacks(&self, observer: ActivityLifecycleCallbacks) {
        unsafe { native_application_register_activity_lifecycle_callbacks(self.0.as_ptr(), observer) };
    }
    /// Removes the first matching registration. Snapshots already in dispatch stay live.
    pub fn unregister_activity_lifecycle_callbacks(&self, observer: &ActivityLifecycleCallbacks) {
        unsafe { native_application_unregister_activity_lifecycle_callbacks(self.0.as_ptr(), observer) };
    }
    /// Registers this original callback on the Application's own controller.
    pub fn register_memory_callbacks<T: ComponentCallbacks>(&self, callback: std::sync::Arc<T>,
        source: &InwardApplicationContext) -> Result<(), native_handler_runtime::CallbackFailure> {
        let callback = MemoryCallbacks::for_application(callback, source);
        callback_result(unsafe { native_application_register_memory_callbacks(self.0.as_ptr(), callback) })
    }
    /// Removes the first matching registration; in-progress snapshots are unaffected.
    pub fn unregister_memory_callbacks(&self, callback: &impl ComponentCallbacks)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        callback_result(unsafe {
            native_application_unregister_memory_callbacks(self.0.as_ptr(), callback.identity().as_raw())
        })
    }
    /// The inherited Application.onLowMemory dispatch, with the original retained failure.
    pub fn on_low_memory(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        callback_result(unsafe { native_application_on_low_memory(self.0.as_ptr()) })
    }
    /// The inherited Application.onTrimMemory dispatch, not an APP-specific override.
    pub fn on_trim_memory(&self, level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        callback_result(unsafe { native_application_on_trim_memory(self.0.as_ptr(), level) })
    }
    /// This Application's Context cache, retaining the original process AccessibilityManager.
    pub fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn emit(output: *mut c_void, reference: Reference) {
            *output.cast::<Option<Reference>>() = Some(reference);
        }
        let mut reference: Option<Reference> = None;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.accessibility_manager)(base.object.as_ptr(),
            (&mut reference as *mut Option<Reference>).cast(), emit,
            &mut error) };
        application_result(status, error)?;
        Ok(reference.map(|reference| unsafe {
            native_accessibility_manager_client::AccessibilityManager::from_reference(reference)
        }))
    }
    /// Returns the same ContextImpl ContentResolver constructed by ActivityThread.
    pub fn content_resolver(&self) -> Result<native_content_resolver_sdk::ContentResolverClient,
        native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn emit(output: *mut c_void, reference: native_application_abi::ContentResolver) {
            *output.cast::<Option<native_content_resolver_sdk::ContentResolverClient>>() =
                Some(native_content_resolver_sdk::ContentResolverClient::from_owned(reference));
        }
        let mut reference: Option<native_content_resolver_sdk::ContentResolverClient> = None;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.content_resolver)(base.object.as_ptr(),
            (&mut reference as *mut Option<native_content_resolver_sdk::ContentResolverClient>).cast(), emit,
            &mut error) };
        // On a malformed simultaneous reference/failure, normal scope exit releases the
        // independent resolver lease after adopting the original error exactly once.
        application_result(status, error)?;
        reference.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "NativeBoundary: Context emitted no ContentResolver without an original failure")))
    }

    /// ContextWrapper.getApplicationContext retains the actual nullable LoadedApk value.
    pub fn application_context(&self) -> Result<Option<ApplicationContext>, String> {
        self.0.application_context().map(|result| result.map(ApplicationContext::from))
    }

    /// Original attached Context user for Settings.Global/Secure reads; no process-user shortcut.
    pub fn user_id(&self) -> Result<i32, String> {
        let base = self.base_context().ok_or_else(|| UNATTACHED_CONTEXT.to_owned())?;
        Ok(unsafe { (base.user_id)(base.object.as_ptr()) })
    }
    /// ContextImpl.enforceCallingOrSelfPermission on this Application's original base Context.
    pub fn enforce_permission(&self, permission: &str, message: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        let permission = std::ffi::CString::new(permission).map_err(native_handler_runtime::CallbackFailure::new)?;
        let message = std::ffi::CString::new(message).map_err(native_handler_runtime::CallbackFailure::new)?;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.enforce_permission)(base.object.as_ptr(),
            permission.as_ptr(), message.as_ptr(), &mut error) };
        application_result(status, error)
    }

    /// HealthConnectManager's shared permission set, queried with this Application Context.
    pub fn health_permissions(&self) -> Result<Vec<String>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn emit(output: *mut c_void, bytes: *const u8, length: usize) {
            (*output.cast::<Vec<String>>()).push(std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(bytes, length)).to_owned());
        }
        let mut result = Vec::<String>::new();
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.health_permissions)(base.object.as_ptr(),
            (&mut result as *mut Vec<String>).cast(), emit,
            &mut error) };
        application_result(status, error)?;
        Ok(result)
    }

    /// This Application Context's PackageManager; does not infer the user from the caller UID.
    pub fn set_component_enabled_setting(&self, package: &str, class: &str,
        new_state: i32, flags: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        set_component_enabled_setting(&base, package, class, new_state, flags)
    }

    /// Actual Context Resources.getString, with only NotFound eligible for Role's fallback.
    pub fn string(&self, id: u32) -> Result<String, ResourceError> {
        let mut value = String::new();
        let mut message = String::new();
        let base = self.base_context().ok_or_else(|| ResourceError {
            not_found: false, message: UNATTACHED_CONTEXT.to_owned(),
        })?;
        match unsafe { (base.string)(base.object.as_ptr(), id,
            (&mut value as *mut String).cast(), receive_error,
            (&mut message as *mut String).cast(), receive_error) } {
            0 => Ok(value), code => Err(ResourceError { not_found: code == 1, message }),
        }
    }
    /// ApplicationInfo's current FLAG_SYSTEM projection; None is the original NameNotFound.
    pub fn application_info_system_app(&self, package: &str) -> Result<Option<bool>, native_handler_runtime::CallbackFailure> {
        let mut value = -1;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.application_info_system_app)(base.object.as_ptr(),
            package.as_ptr(), package.len(), &mut value, &mut error) };
        application_result(status, error)?;
        match value {
            -1 => Ok(None), 0 => Ok(Some(false)), 1 => Ok(Some(true)),
            _ => Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "NativeBoundary: ApplicationInfo result protocol error"))),
        }
    }
    /// Signature(String), then this Context PackageManager's SHA-256 certificate query.
    pub fn signing_certificate(&self, package: &str, text: &str) -> Result<bool, SignatureQueryError> {
        let mut value = false;
        let mut failure = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(|| SignatureQueryError {
            invalid_signature: false, original: native_throwable_sdk::null_pointer_failure(),
        })?;
        let status = unsafe { (base.signing_certificate)(base.object.as_ptr(),
            package.as_ptr(), package.len(), text.as_ptr(), text.len(), &mut value, &mut failure) };
        application_result(status, failure).map_err(|original| SignatureQueryError {
            invalid_signature: status == 3, original,
        })?;
        Ok(value)
    }
    /// Explicit-user UserManager query through this Application's original Context.
    pub fn is_restricted_profile(&self, user: i32) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut value = false;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.is_restricted_profile)(base.object.as_ptr(), user, &mut value,
            &mut error) };
        application_result(status, error)?;
        Ok(value)
    }
    /// Context's non-parent DevicePolicyManager; no local policy default or connection retry.
    pub fn managed_subscriptions_policy(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut value = 0;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.managed_subscriptions_policy)(base.object.as_ptr(), &mut value,
            &mut error) };
        application_result(status, error)?;
        Ok(value)
    }
    fn telephony_capability(&self, kind: u32) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut value = false;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.telephony_capability)(base.object.as_ptr(), kind, &mut value,
            &mut error) };
        application_result(status, error)?;
        Ok(value)
    }
    /// Original Context TelephonyManager.isVoiceCapable.
    pub fn telephony_voice_capable(&self) -> Result<bool, native_handler_runtime::CallbackFailure> { self.telephony_capability(0) }
    /// Original Context TelephonyManager.isSmsCapable.
    pub fn telephony_sms_capable(&self) -> Result<bool, native_handler_runtime::CallbackFailure> { self.telephony_capability(1) }
    /// Original permission-enforcing TelephonyManager.isEmergencyAssistanceEnabled.
    pub fn telephony_emergency_assistance_enabled(&self) -> Result<bool, native_handler_runtime::CallbackFailure> { self.telephony_capability(2) }
    /// Context PackageManager query through its original shared Framework cache and Package Binder.
    pub fn has_system_feature(&self, name: Option<&str>, version: i32) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let name = name.map(std::ffi::CString::new).transpose().map_err(native_handler_runtime::CallbackFailure::new)?;
        let mut value = false;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.has_system_feature)(base.object.as_ptr(),
            name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()), version, &mut value,
            &mut error) };
        application_result(status, error)?;
        Ok(value)
    }
    /// Queries the Context's actual UserManager for the process user; null differs from empty.
    pub fn process_profile_type(&self) -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn emit(output: *mut c_void, data: *const u8, len: usize) {
            *output.cast::<Option<String>>() = Some(std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(data, len)).to_owned());
        }
        let mut value: Option<String> = None;
        let mut error = std::ptr::null_mut();
        let base = self.base_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let status = unsafe { (base.process_profile_type)(base.object.as_ptr(),
            (&mut value as *mut Option<String>).cast(), emit,
            &mut error) };
        application_result(status, error)?;
        Ok(value)
    }
    /// Reads this Application's actual Resources, preserving NotFound versus other errors.
    pub fn boolean(&self, id: u32) -> Result<bool, ResourceError> {
        let mut value = false;
        let mut message = String::new();
        let base = self.base_context().ok_or_else(|| ResourceError {
            not_found: false, message: UNATTACHED_CONTEXT.to_owned(),
        })?;
        match unsafe { (base.boolean)(base.object.as_ptr(), id, &mut value,
            (&mut message as *mut String).cast(), receive_error) } {
            0 => Ok(value), code => Err(ResourceError { not_found: code == 1, message }),
        }
    }
    /// Named resource lookup; no system-Resources substitution or client cache.
    pub fn named_identifier(&self, name: &str, kind: &str, package: &str) -> Result<u32, String> {
        let text = |value: &str| std::ffi::CString::new(value).map_err(|e| e.to_string());
        let (name, kind, package) = (text(name)?, text(kind)?, text(package)?);
        let mut value = 0;
        let mut message = String::new();
        let base = self.base_context().ok_or_else(|| UNATTACHED_CONTEXT.to_owned())?;
        match unsafe { (base.named_identifier)(base.object.as_ptr(),
            name.as_ptr(), kind.as_ptr(), package.as_ptr(), &mut value,
            (&mut message as *mut String).cast(), receive_error) } {
            0 => Ok(value), _ => Err(message),
        }
    }
    /// Original default Application constructor, before Context attachment/publication.
    pub fn new() -> Self {
        let mut issue = std::mem::MaybeUninit::uninit();
        let mut application = std::mem::MaybeUninit::uninit();
        unsafe { native_application_new(issue.as_mut_ptr(), application.as_mut_ptr()) };
        let application = unsafe { application.assume_init() };
        let factory = unsafe { native_view_client::MainValueFactory::from_issue(issue.assume_init()) };
        Self(application, Some(factory))
    }

    /// The Framework operation for this APP's self-owned MAIN data values.
    pub fn main_value_factory(&self) -> Option<native_view_client::MainValueFactory> { self.1 }

    /// Original empty default Application.onCreate.
    pub fn on_create(&self) {}
    /// Original nullable ContextWrapper.getBaseContext on this Application.
    /// Returns its same owner-issued Context table, not the published Application
    /// Context or an erased pointer interpreted using another owner layout.
    pub fn base_context(&self) -> Option<Context> { self.0.base_context() }

    fn attached_context(&self) -> Result<Context, native_handler_runtime::CallbackFailure> {
        self.base_context().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::other(UNATTACHED_CONTEXT)))
    }
    /// Original empty default Application.onTerminate.
    pub fn on_terminate(&self) {}
    /// Opens XML through this Application's attached Context and retained ResourcesImpl.
    pub fn xml(&self, id: u32) -> Result<native_system_resources_client::XmlResourceParser, String> {
        unsafe extern "C" fn receive(context: *mut c_void, data: *const u8, len: usize) {
            *context.cast::<String>() = std::str::from_utf8_unchecked(
                std::slice::from_raw_parts(data, len)).to_owned();
        }
        let mut error = String::new();
        let base = self.base_context().ok_or_else(|| UNATTACHED_CONTEXT.to_owned())?;
        let parser = unsafe { (base.xml)(base.object.as_ptr(), id,
            (&mut error as *mut String).cast(), receive) };
        unsafe { native_system_resources_client::XmlResourceParser::adopt(parser) }
            .ok_or(error)
    }
}

fn set_component_enabled_setting(base: &native_application_abi::Context, package: &str, class: &str,
    new_state: i32, flags: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
    let mut error = std::ptr::null_mut();
    let status = unsafe { (base.set_component_enabled_setting)(base.object.as_ptr(),
        package.as_ptr(), package.len(), class.as_ptr(), class.len(), new_state, flags, &mut error) };
    application_result(status, error)
}

impl ActionReceiverLease {
    /// ContextImpl.registerReceiver uses the pre-existing receiver object stored in the APP.
    pub fn register(&self, action: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        let action: Vec<u16> = action.to_utf16_vec();
        callback_result(unsafe { (self.0.register)(self.0.object.as_ptr(), action.as_ptr(), action.len()) })
    }
    /// ContextImpl.unregisterReceiver: LoadedApk forgets first, then AMS unregisters.
    pub fn unregister(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        callback_result(unsafe { (self.0.unregister)(self.0.object.as_ptr()) })
    }
}

impl SmsPackageManager {
    /// Each call performs a fresh public PackageManager component query with the retained
    /// Binder and this Application Context's original caller identity.
    pub fn query_components(&self, action: &str, kind: i32, data_uri: Option<&str>,
        mime_type: Option<&str>, flags: i64, user: i32)
        -> Result<Vec<SmsComponent>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            row: *const native_application_abi::SmsComponentView) {
            let row = &*row;
            let read = |data, len| std::str::from_utf8_unchecked(if len == 0 { &[] }
                else { std::slice::from_raw_parts(data, len) }).to_owned();
            (*output.cast::<Vec<SmsComponent>>()).push(SmsComponent {
                package_name: read(row.package, row.package_len),
                class_name: read(row.class, row.class_len), uid: row.uid,
                permission: row.has_permission.then(|| read(row.permission, row.permission_len)),
            });
        }
        let mut rows = Vec::new();
        let failure = unsafe { (self.0.query)(self.0.object.as_ptr(), action.as_ptr(), action.len(),
            kind, data_uri.map_or(std::ptr::null(), str::as_ptr),
            data_uri.map_or(0, str::len), data_uri.is_some(),
            mime_type.map_or(std::ptr::null(), str::as_ptr), mime_type.map_or(0, str::len),
            mime_type.is_some(), flags, user, receive,
            (&mut rows as *mut Vec<SmsComponent>).cast()) };
        callback_result(failure)?;
        Ok(rows)
    }
}
impl SmsRoleManager {
    /// Role availability gate after Telephony's SMS-capability Resources read.
    pub fn is_role_available(&self, role: &str)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut available = false;
        callback_result(unsafe { (self.0.is_available)(self.0.object.as_ptr(),
            role.as_ptr(), role.len(), &mut available) })?;
        Ok(available)
    }
    /// Original RoleManager.getSmsRoleHolder for the explicit incoming user.
    pub fn sms_role_holder(&self, user: i32)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        let mut holder = None;
        callback_result(unsafe { (self.0.sms_holder)(self.0.object.as_ptr(), user, nullable_string_collector::receive,
            (&mut holder as *mut Option<String>).cast()) })?;
        Ok(holder)
    }
}
impl SmsAppOpsManager {
    /// Ordinary AppOpsManager.unsafeCheckOp, including MODE_ERRORED SecurityException.
    pub fn unsafe_check_op(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut mode = 0;
        callback_result(unsafe { (self.0.unsafe_check)(self.0.object.as_ptr(), code, uid,
            package.as_ptr(), package.len(), &mut mode) })?;
        Ok(mode)
    }
}
impl SmsTelephonyManager {
    /// Reads config_sms_capable through the manager's constructor-selected Context resources.
    pub fn is_sms_capable(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut capable = false;
        callback_result(unsafe { (self.0.is_sms_capable)(self.0.object.as_ptr(), &mut capable) })?;
        Ok(capable)
    }
}

fn callback_result(error: *mut c_void) -> Result<(), native_handler_runtime::CallbackFailure> {
    if error.is_null() { Ok(()) }
    else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
}
