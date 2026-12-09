// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Application.java
// Copyright (C) 2006 The Android Open Source Project

//! Narrow references used by Application.attach; allocating Context/LoadedApk owns each payload.
#![allow(missing_docs)]
use std::ffi::c_void;
/// Pure lifetime metadata layout; no field authority or Android object lives here.
pub mod fields;
#[path = "image_abi.rs"]
pub mod image;
pub use native_content_resolver_abi::{Resolver as ContentResolver, ResolverReceiver as ContentResolverReceiver};

// One pure reference declaration below Application/ContentResolver dependency
// edges. The same repr(C) object/retain/release and Clone/Drop live only once
// in the existing constructor ABI leaf; no allocator/authority moved there.
pub use native_binder_constructor_abi::{
    DeclaredReferenceClass, Reference, ReferenceClass, ReferenceTransfer, SharedReference,
};

/// Original JobSchedulerImpl API operations, not a copied Binder/namespace/cache.
#[repr(C)]
pub struct JobSchedulerReference {
    /// SAME Context-selected Framework manager.
    pub object: Reference,
    /// Synchronously borrows the nullable original JobInfo for its SDK receiver.
    pub get_pending_job: unsafe extern "C" fn(*const c_void, i32, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const c_void)) -> *mut c_void,
    /// Borrows the same JobInfo owner; returns the original scheduling result or owned failure.
    pub schedule: unsafe extern "C" fn(*const c_void, *const c_void, *mut i32) -> *mut c_void,
}
/// Constructor-issued lifetime metadata for one actual MAIN-local field value.
/// The resident owner transports ownership only: it neither changes the
/// original Reference.data/identity nor authorizes a foreign-thread APP borrow.
/// Core ThreadLocal keeps this same value through the original Thread's final
/// field retirement; it does not own a second map or a Frame Rust lease.
#[repr(C)]
#[derive(Clone)]
pub struct LocalFieldValue {
    owner: SharedReference,
    /// Synchronous owner-checked original-object loan. On failure output is
    /// untouched. Caller also holds the complete source/member or the actual
    /// constructor responsibility; physical metadata alone is not field support.
    borrow: unsafe extern "C" fn(*const c_void, *mut *const Reference) -> *mut c_void,
    /// Upgrades this value's weak binding into an owning carrier.
    upgrade: unsafe extern "C" fn(*const c_void, *mut LocalFieldValue) -> *mut c_void,
    /// Weak metadata for this SAME constructor-issued local value. It never
    /// retains the target. The original root operation may admit it only while
    /// an actual constructor/field/outward holder still owns that value.
    binding: SharedReference,
}
impl LocalFieldValue {
    /// Issues the transport for one original local object.
    ///
    /// # Safety
    /// The owner must keep the borrowed object and issuing code live through
    /// the loan. The borrow operation checks the actual owner thread before
    /// returning a pointer. The binding and upgrade operation must name this
    /// same owner. Upgrading may retain the object, but may not invoke APP code
    /// or access local data on a transporting thread.
    pub unsafe fn from_owner_parts(
        owner: SharedReference,
        borrow: unsafe extern "C" fn(*const c_void, *mut *const Reference) -> *mut c_void,
        upgrade: unsafe extern "C" fn(*const c_void, *mut LocalFieldValue) -> *mut c_void,
        binding: SharedReference,
    ) -> Self {
        Self { owner, borrow, upgrade, binding }
    }

    pub fn owner(&self) -> &SharedReference { &self.owner }
    pub fn binding(&self) -> &SharedReference { &self.binding }
    pub fn borrow_operation(&self) -> unsafe extern "C" fn(*const c_void, *mut *const Reference) -> *mut c_void {
        self.borrow
    }
    pub fn upgrade_operation(&self) -> unsafe extern "C" fn(*const c_void, *mut Self) -> *mut c_void {
        self.upgrade
    }

    /// The same local object, borrowed only after the issuer checks its thread.
    /// An error transfers the original owned failure through the ABI.
    ///
    /// # Safety
    /// Any independent reference taken from this loan must retain the original
    /// owner and issuing image through its final release.
    pub unsafe fn borrow_reference(&self) -> Result<Option<&Reference>, *mut c_void> {
        let mut output = std::ptr::null();
        let failure = unsafe { (self.borrow)(self.owner.as_ptr(), &mut output) };
        if failure.is_null() { Ok(unsafe { output.as_ref() }) } else { Err(failure) }
    }

}

/// Actual data retained by an escaping in-platform operation. Rust consumers
/// retain the owner allocation directly, without a new C callback. The SDK's
/// Foreign form retains the same data through the existing Reference ABI;
/// process-resident code is the loader's responsibility.
#[derive(Clone)]
pub enum SourceLease {
    Foreign(SharedReference),
    Rust(std::sync::Arc<dyn std::any::Any + Send + Sync>),
}
impl SourceLease {
    /// Adopts an existing source supplied through the C SDK.
    ///
    /// # Safety
    /// The source's original retain and release operations are valid on any
    /// consuming thread, including final release, through the supplying image.
    pub unsafe fn from_reference(reference: Reference) -> Self {
        Self::Foreign(unsafe { SharedReference::from_owned(reference) })
    }
}

/// An inward binding to the original enclosing Application/code source.
/// Its resident owner keeps a weak edge to that SAME allocation and an independent
/// lease of its declaring image's code. object may protect an inward member's
/// foreign dispatch/release code, but never roots the enclosing Application. Queued or
/// otherwise escaping work must acquire a strong Reference before acceptance;
/// this binding is never a substitute for the complete escaping enclosing-object lease.
#[repr(C)]
#[derive(Clone)]
pub struct SourceBinding {
    object: SharedReference,
    acquire: unsafe extern "C" fn(*const c_void, *mut SharedReference) -> bool,
    allocation_identity: usize,
}
impl SourceBinding {
    /// Issues a weak binding for the original source or its declaring code.
    ///
    /// # Safety
    /// The weak object and acquire operation belong to the same source and
    /// keep its code live through release. Acquire is valid on transporting
    /// threads and writes one owned source only on success. Only the original
    /// Application publisher supplies a nonzero Application identity.
    pub unsafe fn from_owner_parts(
        object: SharedReference,
        acquire: unsafe extern "C" fn(*const c_void, *mut SharedReference) -> bool,
        allocation_identity: usize,
    ) -> Self {
        Self { object, acquire, allocation_identity }
    }

    /// Retains weak source metadata and its declaring code.
    pub fn weak_owner(&self) -> &SharedReference { &self.object }

    /// Original Application identity, or zero for code-only/member bindings.
    pub fn allocation_identity(&self) -> usize { self.allocation_identity }

    /// The acquisition operation for the same weak owner at an FFI boundary.
    pub fn acquire_operation(&self) -> unsafe extern "C" fn(*const c_void, *mut SharedReference) -> bool {
        self.acquire
    }
    /// Borrows the ABI reference of the same owner-issued binding.
    pub fn reference(&self) -> &Reference {
        self.object.as_reference()
    }

    /// Pure Frame API-adapter capture of this SAME published Application source.
    /// No APP callback, Fields traversal or currentApplication lookup is made.
    pub fn capture_payload(&self) -> fields::PayloadCapture {
        let mut allocation = Vec::<ApplicationPayloadCapture>::new();
        if allocation.try_reserve_exact(1).is_err() {
            return fields::PayloadCapture { status: fields::PayloadCaptureStatus::OutOfMemory,
                pin: fields::PhysicalPayloadPin::absent() };
        }
        let Some(source) = self.rooted_shared() else {
            return fields::PayloadCapture { status: fields::PayloadCaptureStatus::TargetRetired,
                pin: fields::PhysicalPayloadPin::absent() };
        };
        let capacity = allocation.capacity();
        allocation.push(ApplicationPayloadCapture { source, capacity });
        let data = allocation.as_mut_ptr();
        std::mem::forget(allocation);
        fields::PayloadCapture { status: fields::PayloadCaptureStatus::Captured,
            pin: unsafe { fields::PhysicalPayloadPin::from_raw(data.cast(),
                complete_application_payload, release_application_payload) } }
    }

    /// Upgrades the captured original source, without a current-Application lookup.
    /// Retirement does not select a replacement generation or silently drop work.
    pub fn rooted(&self) -> Option<Reference> {
        self.rooted_shared().map(SharedReference::into_reference)
    }

    /// Upgrades the same published source for a cross-thread consumer.
    pub fn rooted_shared(&self) -> Option<SharedReference> {
        let mut output = std::mem::MaybeUninit::uninit();
        if unsafe { (self.acquire)(self.reference().as_ptr(), output.as_mut_ptr()) } {
            Some(unsafe { output.assume_init() })
        } else { None }
    }
}

/// A synchronous argument issued by the original Context owner.
#[repr(transparent)]
pub struct ContextArgument(Reference);

impl ContextArgument {
    /// Borrows the exact owner-issued Context and its existing lifetime operations.
    ///
    /// # Safety
    /// The issuer supplied this live Context reference for the synchronous call.
    pub unsafe fn borrow_from_owner(reference: &Reference) -> &Self {
        // Both transparent layouts describe the same borrowed reference.
        unsafe { &*(reference as *const Reference).cast::<Self>() }
    }

    /// Borrows the same original Context lease for its SDK call.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}

/// The completed original Activity borrowed throughout its lifecycle callback.
#[repr(transparent)]
pub struct ActivityCallbackArgument(Reference);

impl ActivityCallbackArgument {
    /// Adopts the original component reference for synchronous lifecycle dispatch.
    ///
    /// # Safety
    /// The Activity owner must issue the completed root for this callback's
    /// actual derived receiver, on its original thread.
    #[inline]
    pub unsafe fn from_owner_reference(reference: Reference) -> Self {
        Self(reference)
    }

    /// Borrows the completed original component lease.
    #[inline]
    pub fn as_reference(&self) -> &Reference {
        &self.0
    }
}

/// The same nullable saved-instance Bundle is passed through Activity lifecycle methods.
#[repr(transparent)]
pub struct ActivitySavedState(Reference);

impl ActivitySavedState {
    /// # Safety
    /// The original Bundle owner must supply this owned, live Bundle reference.
    pub unsafe fn from_owner_reference(reference: Reference) -> Self { Self(reference) }

    pub fn as_reference(&self) -> &Reference { &self.0 }
}

/// The original PersistableBundle for the persistable Activity lifecycle overloads.
#[repr(transparent)]
pub struct ActivityPersistentState(Reference);

impl ActivityPersistentState {
    /// # Safety
    /// The original PersistableBundle owner must supply this owned, live reference.
    pub unsafe fn from_owner_reference(reference: Reference) -> Self { Self(reference) }

    pub fn as_reference(&self) -> &Reference { &self.0 }
}

/// The paired Application and Context returned by the original getApplicationContext.
#[repr(C)]
#[derive(Clone)]
pub struct ApplicationContextResult {
    application: SharedReference,
    context: Context,
}
impl ApplicationContextResult {
    /// Receives one complete resident Application and its attached Context table.
    ///
    /// # Safety
    /// The original Context issuer supplied both owned values together. The Application
    /// lease supports cross-thread retirement through the resident owner's transport.
    pub unsafe fn from_owner_parts(application: Reference, context: Context) -> Self {
        Self { application: unsafe { SharedReference::from_owned(application) }, context }
    }

    /// Borrows the same attached Context while the Application lease stays live.
    pub fn as_abi(&self) -> &Context {
        &self.context
    }

    /// Transfers the two paired, owned values to the Application SDK.
    pub fn into_parts(self) -> (SharedReference, Context) {
        (self.application, self.context)
    }

    /// Collects one synchronous original getApplicationContext callback.
    /// The inner option preserves the nullable Application result.
    ///
    /// # Safety
    /// The call must use the supplied output only while it is live. A nonnull
    /// callback result must be a complete borrowed pair from the original owner.
    pub unsafe fn collect(call: impl FnOnce(ApplicationContextReceiver, *mut c_void))
        -> Option<Option<Self>> {
        // API: M:android.content.Context#getApplicationContext()
        unsafe extern "C" fn receive(output: *mut c_void, value: *const ApplicationContextResult) {
            unsafe { *output.cast::<Option<Option<ApplicationContextResult>>>() = Some(value.as_ref().cloned()) };
        }
        let mut value: Option<Option<Self>> = None;
        call(receive, (&mut value as *mut Option<Option<Self>>).cast());
        value
    }
}

/// Synchronous borrowed result from the original getApplicationContext, null when absent.
pub type ApplicationContextReceiver = unsafe extern "C" fn(*mut c_void, *const ApplicationContextResult);

/// Original attached Context API table. Slots with an owned-failure output require
/// that writable output initialized to null. A nonzero status transfers exactly one
/// CallbackFailure there; output callbacks borrow values synchronously, never errors.
#[repr(transparent)]
#[derive(Clone)]
pub struct Context(ContextParts);

impl Context {
    /// Receives the original Context object and the operations issued for that same object.
    ///
    /// # Safety
    /// The original owner must pair the retained Context with all its callback
    /// slots. Retain and release must keep the object and issuing code live
    /// throughout every callback and retirement.
    pub unsafe fn from_owner_parts(parts: ContextParts) -> Self {
        Self(parts)
    }

    /// Original nullable getApplicationContext on this retained Context.
    pub fn application_context(&self) -> Option<ApplicationContextResult> {
        let value = unsafe { ApplicationContextResult::collect(|receive, output| {
            (self.0.application_context)(self.0.object.as_ptr(), output, receive);
        }) };
        value.expect("synchronous original Application Context lookup")
    }

    /// Original getPackageName on the retained Context.
    pub fn package_name(&self) -> String {
        // API: M:android.content.Context#getPackageName()
        unsafe extern "C" fn receive(output: *mut c_void, data: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else {
                unsafe { std::slice::from_raw_parts(data, length) }
            };
            unsafe { *output.cast::<String>() = std::str::from_utf8_unchecked(bytes).to_owned(); }
        }
        let mut package = String::new();
        unsafe {
            (self.0.package_name)(self.0.object.as_ptr(),
                (&mut package as *mut String).cast(), receive);
        }
        package
    }
}

impl std::ops::Deref for Context {
    type Target = ContextParts;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Raw C layout used by the actual Context owner. A part can only become an
/// accepted Context through the owner's constructor.
#[repr(C)]
#[derive(Clone)]
pub struct ContextParts {
    pub object: SharedReference,
    /// Nullable original LoadedApk.mApplication plus its original attached Context view.
    /// Callback borrows the original pair synchronously; a consumer can retain it by cloning.
    pub application_context: unsafe extern "C" fn(*const c_void, *mut c_void, ApplicationContextReceiver),
    /// Context.getSharedPreferences(name, MODE_PRIVATE); transfers one existing shared-owner
    /// reference on success, null with an error on failure. UTF-8 name is borrowed synchronously.
    pub shared_preferences_named: unsafe extern "C" fn(*const c_void, *const u8, usize,
        *mut *mut c_void) -> *mut c_void,
    // Returns one owned reference to this ContextImpl's actual LoadedApk, not a new snapshot.
    pub loaded_apk: unsafe extern "C" fn(*const c_void) -> Reference,
    // ContextWrapper.getResources().getXml: transfers one original Resources parser cursor.
    pub xml: unsafe extern "C" fn(*const c_void, u32, *mut c_void, ErrorReceiver) -> *mut c_void,
    // Resources calls borrow the same Context; 0 success, 1 NotFound, 2 other failure.
    pub boolean: unsafe extern "C" fn(*const c_void, u32, *mut bool, *mut c_void, ErrorReceiver) -> i32,
    pub named_identifier: unsafe extern "C" fn(*const c_void, *const std::ffi::c_char,
        *const std::ffi::c_char, *const std::ffi::c_char, *mut u32, *mut c_void, ErrorReceiver) -> i32,
    // Current-process UserManager profile type; emit only a non-null result (empty stays present).
    pub process_profile_type: unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver,
        *mut *mut c_void) -> i32,
    // Original Context PackageManager; nullable feature name and signed minimum version.
    pub has_system_feature: unsafe extern "C" fn(*const c_void, *const std::ffi::c_char, i32,
        *mut bool, *mut *mut c_void) -> i32,
    pub enforce_permission: unsafe extern "C" fn(*const c_void, *const std::ffi::c_char,
        *const std::ffi::c_char, *mut *mut c_void) -> i32,
    pub subscription_manager: unsafe extern "C" fn(*const c_void, *mut c_void, ReferenceReceiver,
        *mut c_void, ErrorReceiver) -> i32,
    pub accessibility_manager: unsafe extern "C" fn(*const c_void, *mut c_void, ReferenceReceiver,
        *mut *mut c_void) -> i32,
    // TelephonyManager capability selector: 0 voice, 1 SMS, 2 emergency assistance.
    pub telephony_capability: unsafe extern "C" fn(*const c_void, u32, *mut bool,
        *mut *mut c_void) -> i32,
    pub is_restricted_profile: unsafe extern "C" fn(*const c_void, i32, *mut bool,
        *mut *mut c_void) -> i32,
    pub managed_subscriptions_policy: unsafe extern "C" fn(*const c_void, *mut i32,
        *mut *mut c_void) -> i32,
    pub string: unsafe extern "C" fn(*const c_void, u32, *mut c_void, ErrorReceiver,
        *mut c_void, ErrorReceiver) -> i32,
    // -1 is ApplicationInfo NameNotFound, 0 non-system, 1 system. Errors are separate.
    pub application_info_system_app: unsafe extern "C" fn(*const c_void, *const u8, usize,
        *mut i32, *mut *mut c_void) -> i32,
    // Decode Signature first, then get this Context's PackageManager and query SHA-256.
    // Status 3 identifies only Signature's IllegalArgumentException, not remote query errors.
    pub signing_certificate: unsafe extern "C" fn(*const c_void, *const u8, usize,
        *const u8, usize, *mut bool, *mut *mut c_void) -> i32,
    // Context-user component operation; package/class are borrowed UTF-8, not C strings.
    pub set_component_enabled_setting: unsafe extern "C" fn(*const c_void, *const u8, usize,
        *const u8, usize, i32, i32, *mut *mut c_void) -> i32,
    // Emits each Health permission only on success; owner retains its original shared cache.
    pub health_permissions: unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver,
        *mut *mut c_void) -> i32,
    // ContextImpl.getPackageManager: live ProviderInfo, not AMS launch or a cached package fact.
    pub resolve_content_provider: unsafe extern "C" fn(*const c_void, *const u8, usize, i64,
        *mut c_void, ProviderInfoReceiver, *mut c_void, ErrorReceiver) -> i32,
    pub provider_info: unsafe extern "C" fn(*const c_void, *const u8, usize, *const u8, usize, i64,
        *mut c_void, ProviderInfoReceiver, *mut c_void, ErrorReceiver) -> i32,
    pub component_enabled_setting: unsafe extern "C" fn(*const c_void, *const u8, usize,
        *const u8, usize, *mut i32, *mut c_void, ErrorReceiver) -> i32,
    // ContextImpl.getContentResolver returns its existing process-local resolver reference;
    // nonzero status transfers one owned original CallbackFailure through error.
    pub content_resolver: unsafe extern "C" fn(*const c_void, *mut c_void, ContentResolverReceiver,
        *mut *mut c_void) -> i32,
    // ContextWrapper delegates to its actual base Context. Null and empty tags differ.
    pub attribution_tag: unsafe extern "C" fn(*const c_void, *mut c_void, NullableStringReceiver),
    // Returns the newly constructed Context through the synchronous receiver. A non-null
    // return is one owned CallbackFailure; failure never emits a partial Context.
    pub create_attribution_context: unsafe extern "C" fn(*const c_void, *const u8, usize, bool,
        *mut c_void, ContextReceiver) -> *mut c_void,
    // TelephonyManager's selected Context cache, including an attributed Application context.
    // No reference is emitted on a successful actual null manager.
    pub telephony_registry_manager: unsafe extern "C" fn(*const c_void, *mut c_void,
        ReferenceReceiver) -> *mut c_void,
    pub op_package_name: unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver) -> *mut c_void,
    // Context.getPackageName, distinct from the AppOps attribution package above.
    pub package_name: unsafe extern "C" fn(*const c_void, *mut c_void, ErrorReceiver),
    // Context.getUser().getIdentifier: preserve signed UserHandle values, not process user.
    pub user_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Application Context dynamic receiver registration on this Context's LoadedApk and
    /// ActivityThread main Handler; the result must be explicitly unregistered by its owner.
    pub new_action_receiver: unsafe extern "C" fn(*const c_void, *const u8, usize,
        ReceiverCallback, RegisteredReceiverResult, *mut c_void) -> *mut c_void,
    /// Same ContextImpl/ApplicationPackageManager and SystemServiceRegistry CachedServiceFetcher
    /// instances, selected at the original getSystemService/getPackageManager call sites.
    pub sms_package_manager: unsafe extern "C" fn(*const c_void, SmsPackageManagerResult,
        *mut c_void) -> *mut c_void,
    pub sms_role_manager: unsafe extern "C" fn(*const c_void, SmsRoleManagerResult,
        *mut c_void) -> *mut c_void,
    pub sms_appops_manager: unsafe extern "C" fn(*const c_void, SmsAppOpsManagerResult,
        *mut c_void) -> *mut c_void,
    pub sms_telephony_manager: unsafe extern "C" fn(*const c_void, SmsTelephonyManagerResult,
        *mut c_void) -> *mut c_void,
    /// TelephonyManager.isSmsCapable reads this selected Context's config_sms_capable resource.
    /// The returned shared failure retains Resources' original LocalException when available.
    pub boolean_classified: unsafe extern "C" fn(*const c_void, u32, *mut bool) -> *mut c_void,
    /// Same selected Context's allocating constructor facet. The output is the
    /// paired View ConstructorContext (opaque here to avoid an ABI-crate cycle),
    /// not a new Context or a substitution with its Application/base Context.
    pub constructor_context: unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void,
}

/// UTF-8 bytes borrowed for one synchronous Context call. `present=false` is Java null.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceStringView {
    pub bytes: *const u8,
    pub len: usize,
    pub present: bool,
}
impl ResourceStringView {
    pub fn required(value: &str) -> Self {
        Self { bytes: value.as_ptr(), len: value.len(), present: true }
    }
    pub fn optional(value: Option<&str>) -> Self {
        value.map_or(Self { bytes: std::ptr::null(), len: 0, present: false }, Self::required)
    }
}

/// Borrowed owner-specific facts from Notification's embedded ApplicationInfo. This is an
/// in-process C view, never a serialized Java ApplicationInfo or a fresh Package query.
#[repr(C)]
pub struct ApplicationResourceInfoView {
    pub package_name: ResourceStringView,
    pub uid: i32,
    pub target_sdk: i32,
    pub debuggable: bool,
    pub create_timestamp: i64,
    pub package_generation: i64,
    pub data_dir: ResourceStringView,
    pub credential_protected_data_dir: ResourceStringView,
    pub device_protected_data_dir: ResourceStringView,
    pub default_to_device_protected_storage: bool,
    pub base_resource_path: ResourceStringView,
    pub split_resource_paths: *const ResourceStringView,
    pub split_resource_paths_len: usize,
    pub shared_library_files: *const ResourceStringView,
    pub shared_library_files_len: usize,
    pub overlay_paths: *const ResourceStringView,
    pub overlay_paths_len: usize,
    pub overlay_paths_present: bool,
    pub base_configuration_splits: *const i32,
    pub base_configuration_splits_len: usize,
    pub base_configuration_splits_present: bool,
}

/// Same ContextImpl returned by createApplicationContext, retained by the recovered Builder.
#[repr(transparent)]
#[derive(Clone)]
pub struct NotificationBuilderContext(NotificationBuilderContextParts);

impl NotificationBuilderContext {
    /// Receives the retained Context and its original Builder operations.
    ///
    /// # Safety
    /// The original Context owner issued all parts for this same allocation.
    pub unsafe fn from_owner_parts(parts: NotificationBuilderContextParts) -> Self {
        Self(parts)
    }
}

impl std::ops::Deref for NotificationBuilderContext {
    type Target = NotificationBuilderContextParts;

    fn deref(&self) -> &Self::Target { &self.0 }
}

/// C layout issued by the Context that supplies Notification.Builder resources.
#[repr(C)]
#[derive(Clone)]
pub struct NotificationBuilderContextParts {
    pub object: SharedReference,
    pub tint_notification_action_buttons: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    pub enable_night_mode: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    pub configuration_ui_mode: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    pub with_application_info: unsafe extern "C" fn(*const c_void,
        ApplicationResourceInfoResult, *mut c_void) -> *mut c_void,
}
pub type BuilderContextResult = unsafe extern "C" fn(*mut c_void, *const NotificationBuilderContext);
pub type ApplicationResourceInfoResult = unsafe extern "C" fn(*mut c_void, *const ApplicationResourceInfoView);

/// One ordered ResolveInfo component; this view is borrowed only until the query callback ends.
#[repr(C)]
pub struct SmsComponentView {
    pub package: *const u8, pub package_len: usize,
    pub class: *const u8, pub class_len: usize,
    pub uid: i32,
    pub permission: *const u8, pub permission_len: usize, pub has_permission: bool,
}
pub type SmsComponentResult = unsafe extern "C" fn(*mut c_void, *const SmsComponentView);

#[repr(C)]
#[derive(Clone)]
pub struct SmsPackageManager {
    pub object: Reference,
    pub query: unsafe extern "C" fn(*const c_void, *const u8, usize, i32,
        *const u8, usize, bool, *const u8, usize, bool, i64, i32,
        SmsComponentResult, *mut c_void) -> *mut c_void,
}
pub type SmsPackageManagerResult = unsafe extern "C" fn(*mut c_void, *const SmsPackageManager);

#[repr(C)]
#[derive(Clone)]
pub struct SmsRoleManager {
    pub object: Reference,
    pub is_available: unsafe extern "C" fn(*const c_void, *const u8, usize, *mut bool) -> *mut c_void,
    pub sms_holder: unsafe extern "C" fn(*const c_void, i32, NullableStringReceiver,
        *mut c_void) -> *mut c_void,
}
pub type SmsRoleManagerResult = unsafe extern "C" fn(*mut c_void, *const SmsRoleManager);

#[repr(C)]
#[derive(Clone)]
pub struct SmsAppOpsManager {
    pub object: Reference,
    pub unsafe_check: unsafe extern "C" fn(*const c_void, i32, i32, *const u8, usize,
        *mut i32) -> *mut c_void,
}
pub type SmsAppOpsManagerResult = unsafe extern "C" fn(*mut c_void, *const SmsAppOpsManager);

#[repr(C)]
#[derive(Clone)]
pub struct SmsTelephonyManager {
    pub object: Reference,
    pub is_sms_capable: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
}
pub type SmsTelephonyManagerResult = unsafe extern "C" fn(*mut c_void, *const SmsTelephonyManager);

/// App-image callback retained by LoadedApk. Action is nullable UTF-16 borrowed only until
/// this main-Handler invocation returns; failure transfers the original CallbackFailure.
#[repr(C)]
pub struct ReceiverCallback {
    pub object: SharedReference,
    pub on_receive: unsafe extern "C" fn(*const c_void, *const u16, usize, bool) -> *mut c_void,
}

/// Same Context/LoadedApk receiver object registered with AMS. Dropping is not unregistering.
#[repr(C)]
#[derive(Clone)]
pub struct RegisteredReceiver {
    pub object: SharedReference,
    pub register: unsafe extern "C" fn(*const c_void, *const u16, usize) -> *mut c_void,
    pub unregister: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}
pub type RegisteredReceiverResult = unsafe extern "C" fn(*mut c_void, *const RegisteredReceiver);

pub type ErrorReceiver = unsafe extern "C" fn(*mut c_void, *const u8, usize);
pub type ReferenceReceiver = unsafe extern "C" fn(*mut c_void, Reference);
pub type NullableStringReceiver = unsafe extern "C" fn(*mut c_void, *const u8, usize, bool);
pub type ContextReceiver = unsafe extern "C" fn(*mut c_void, Context);

/// Borrowed only during one synchronous PackageManager result callback.
#[repr(C)]
pub struct ProviderMetaData {
    pub name: *const u8,
    pub name_len: usize,
    pub kind: i32,
    pub text: *const u8,
    pub text_len: usize,
    pub bits: i64,
}

#[repr(C)]
pub struct ProviderInfo {
    pub package: *const u8,
    pub package_len: usize,
    pub class: *const u8,
    pub class_len: usize,
    pub enabled: bool,
    pub metadata: *const ProviderMetaData,
    pub metadata_len: usize,
}

pub type ProviderInfoReceiver = unsafe extern "C" fn(*mut c_void, *const ProviderInfo);

/// API-34 Application.ActivityLifecycleCallbacks event names in the original dispatch order.
/// Activity and Bundle references are supplied by their owners only during synchronous dispatch.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityEvent {
    PreCreated = 0,
    Created = 1,
    PostCreated = 2,
    PreStarted = 3,
    Started = 4,
    PostStarted = 5,
    PreResumed = 6,
    Resumed = 7,
    PostResumed = 8,
    PrePaused = 9,
    Paused = 10,
    PostPaused = 11,
    PreStopped = 12,
    Stopped = 13,
    PostStopped = 14,
    PreSaveInstanceState = 15,
    SaveInstanceState = 16,
    PostSaveInstanceState = 17,
    PreDestroyed = 18,
    Destroyed = 19,
    PostDestroyed = 20,
    ConfigurationChanged = 21,
}

// Framework-only physical data, never interpreted by SharedPreferences or APP.
struct ApplicationPayloadCapture { source: SharedReference, capacity: usize }
unsafe fn take_application_payload(data: *mut c_void) -> Vec<ApplicationPayloadCapture> {
    let data = data.cast::<ApplicationPayloadCapture>();
    let capacity = (*data).capacity;
    Vec::from_raw_parts(data, 1, capacity)
}
unsafe fn complete_application_payload(data: *mut c_void, output: *mut Reference) -> *mut c_void {
    let data = take_application_payload(data);
    output.write(data[0].source.as_reference().clone());
    drop(data);
    std::ptr::null_mut()
}
unsafe fn release_application_payload(data: *mut c_void) { drop(take_application_payload(data)); }
