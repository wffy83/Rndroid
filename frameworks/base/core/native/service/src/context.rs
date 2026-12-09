// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! In-process C references, not another Context cache or AppOps authority.
use native_application_abi::{Reference, SharedReference};
pub use native_application_abi::{ApplicationResourceInfoView, ResourceStringView};
use native_context_abi::StatusRef;
use std::ffi::c_void;

/// The shared SDK constructor and callbacks for Native Service images.
pub mod image;

pub use native_configuration_client::Configuration;

/// Original concrete Class name and simple name, carried by the allocating owner.
/// This is a constructor fact, not a reflection/class-loading compatibility layer.
#[derive(Clone)]
pub struct ServiceClassIdentity {
    /// Original getClass().getName(), retaining its UTF-16 code units.
    pub name: Vec<u16>,
    /// Original getClass().getSimpleName(), used by ContextImpl.destroy.
    pub simple_name: Vec<u16>,
}

/// Existing typed Service image dispatcher operation reading constructor facts.
pub const SERVICE_CONSTRUCTOR_FIELDS: u32 = 13;

/// Existing image dispatcher operation for the actual virtual callback. Its
/// synchronous payload borrows the original mutable Configuration SDK reference.
pub const SERVICE_CONFIGURATION_CHANGED: u32 = 14;

/// Original concrete IME subclass virtual onInitializeInterface, invoked by the
/// constructor-issued Framework InputMethodService, never by a class-name query.
pub const SERVICE_ON_INITIALIZE_INTERFACE: u32 = 15;
/// Original IME subclass virtual onBindInput.
pub const SERVICE_ON_BIND_INPUT: u32 = 16;
/// Original IME subclass virtual onUnbindInput.
pub const SERVICE_ON_UNBIND_INPUT: u32 = 17;
/// Original IME subclass virtual onFinishInput.
pub const SERVICE_ON_FINISH_INPUT: u32 = 18;
/// Original IME subclass virtual onFinishInputView; one strict boolean payload.
pub const SERVICE_ON_FINISH_INPUT_VIEW: u32 = 19;
/// Original IME subclass virtual onFinishCandidatesView; same boolean payload.
pub const SERVICE_ON_FINISH_CANDIDATES_VIEW: u32 = 20;
/// Original public onComputeInsets; synchronous payload borrows the same Insets
/// SDK capability, not a copy of its values or a Framework Rust object layout.
pub const SERVICE_ON_COMPUTE_INSETS: u32 = 21;
/// Original allocating-class method-table fact; no reflection/VM class is transported.
pub const SERVICE_INPUT_METHOD_SESSION_FACTORY_OVERRIDDEN: u32 = 22;

/// Borrowed constructor result. Every pointer is valid only during receive;
/// retain the superclass through its original SDK operations before returning.
#[repr(C)]
pub struct ServiceConstructorFields {
    /// Exact-sized same-cohort receipt; validate before any pointer is borrowed.
    pub struct_size: u32,
    /// Reserved representation bits, always zero.
    pub reserved: u32,
    /// Actual class name, not the manifest/factory-request name.
    pub class_name: *const u16,
    /// UTF-16 code-unit count.
    pub class_name_size: usize,
    /// Actual simple class name, not a split of the requested component string.
    pub simple_class_name: *const u16,
    /// UTF-16 code-unit count.
    pub simple_class_name_size: usize,
    /// Null means this actual class does not inherit AbstractInputMethodService.
    /// A non-null capability is issued by the resident Framework constructor.
    pub abstract_input_method_service: *const Reference,
    /// Null only when this actual constructed class has no WallpaperService
    /// superclass. A non-null value is issued by that same Framework constructor,
    /// not a class-name test or an APP Rust-layout cast.
    pub wallpaper_service: *const Reference,
    /// The actual subclass's worker-safe virtuals. Non-null exactly with the
    /// constructor-issued WallpaperService superclass; this weak binding is
    /// separate from the existing main-thread Service lifecycle envelope.
    pub wallpaper_virtual: *const native_wallpaper_service_sdk::ServiceVirtualReference,
    /// Immutable identity of this actual allocating Service object. Native VM
    /// representation only; not the Framework adapter or requested manifest class.
    pub identity_hash_code: i32,
}

/// Synchronous constructor-result consumer, sent through the existing image
/// dispatcher. No output/callback pointer may escape or be retained by an image.
#[repr(C)]
pub struct ServiceConstructorRequest {
    /// Borrowed receiving storage, live to synchronous receive return.
    pub output: *mut c_void,
    /// Receives the actual constructed object's fields once, before attach.
    pub receive: Option<unsafe extern "C" fn(*mut c_void, *const ServiceConstructorFields)>,
}

/// Service reverse-capability operation returning its nullable attached base Context.
pub const SERVICE_HOST_BASE_CONTEXT: u32 = 4;

/// Synchronous reverse-capability request; no callback/output pointer is retained.
#[repr(C)]
pub struct BaseContextRequest {
    /// Borrowed consumer storage, live until the synchronous callback returns.
    pub output: *mut c_void,
    /// Receives a borrowed view; retain by cloning before returning. Null means no base.
    pub receive: Option<unsafe extern "C" fn(*mut c_void, *const ServiceContext)>,
}

/// One borrowed manager/status reply. Nonempty pending bytes identify an unfinished producer
/// branch, never a successful null manager; all pointers remain live through this callback.
pub type ManagerResult = unsafe extern "C" fn(
    *mut c_void, *const AppOpsManager, StatusRef, *const u8, usize);
/// Raw mode and borrowed status; kind is Framework=0, DeadSystem=1, other remote=2.
pub type ModeResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef, u8);
/// Synchronous permission result, preserving the original Context exception.
pub type PermissionResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef);

/// One original Context reference. Cloning retains it; it never creates a ContextImpl.
#[repr(transparent)]
#[derive(Clone)]
pub struct ServiceContext(ServiceContextParts);

impl ServiceContext {
    /// Receives the same Context and its original service lookup and permission operations.
    ///
    /// # Safety
    /// The allocating owner must issue the retained object and all operations
    /// for that same instance, keeping them live through every call and release.
    pub unsafe fn from_owner_parts(parts: ServiceContextParts) -> Self {
        Self(parts)
    }
}

impl std::ops::Deref for ServiceContext {
    type Target = ServiceContextParts;

    fn deref(&self) -> &Self::Target { &self.0 }
}

/// C layout filled by the original allocating owner.
#[repr(C)]
#[derive(Clone)]
pub struct ServiceContextParts {
    /// Owned reference released by its original Context allocator.
    pub reference: SharedReference,
    /// Original Context query. Code and data must remain live through every retained view.
    pub get_app_ops: unsafe extern "C" fn(*const c_void, ManagerResult, *mut c_void),
    /// Original Context.getPackageManager lookup, retaining its actual per-Context instance.
    pub get_package_manager: unsafe extern "C" fn(*const c_void, PackageManagerResult, *mut c_void),
    /// ContextImpl.checkPermission; borrowed nonnull UTF-8 permission.
    pub check_permission: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, i32, PermissionResult, *mut c_void),
    /// ContextImpl.enforcePermission, retaining its original message and denial exception.
    pub enforce_permission: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, i32, *const u8, usize, PermissionResult, *mut c_void),
    /// Original Context CachedServiceFetcher lookup of this same Context's StorageManager.
    /// Appended to preserve the older C ABI prefix used by other installed images.
    pub get_storage_manager: unsafe extern "C" fn(*const c_void, StorageManagerResult, *mut c_void),
    /// ContextImpl's same-instance CachedServiceFetcher for TextClassificationManager.
    /// Construction retains this Context and does not query the classification service.
    pub get_text_classification_manager: unsafe extern "C" fn(*const c_void,
        TextClassificationManagerResult, *mut c_void) -> *mut c_void,
    /// Notification.Builder.recoverBuilder enters createApplicationContext on this exact
    /// Assistant Service Context, not its Application Context or a fresh PackageManager.
    pub create_resource_application_context: unsafe extern "C" fn(*const c_void,
        *const ApplicationResourceInfoView, i32,
        native_application_abi::BuilderContextResult, *mut c_void) -> *mut c_void,
    /// The unchanged Service Context used when the embedded info is null or NameNotFound.
    pub notification_builder_base_context: unsafe extern "C" fn(*const c_void,
        native_application_abi::BuilderContextResult, *mut c_void) -> *mut c_void,
}

/// Retained original ContextImpl selected by Notification.Builder.recoverBuilder.
#[derive(Clone)]
pub struct BuilderContext(native_application_abi::NotificationBuilderContext);

fn callback_result(error: *mut c_void) -> Result<(), native_handler_runtime::CallbackFailure> {
    if error.is_null() { Ok(()) } else {
        Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
    }
}

impl BuilderContext {
    /// Adopts the original selected Context lease without allocating another Context owner.
    pub fn from_lease(context: native_application_abi::NotificationBuilderContext) -> Self {
        Self(context)
    }

    /// First original Builder Resources.getBoolean, on the retained ContextImpl.
    pub fn tint_notification_action_buttons(&self)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut value = false;
        callback_result(unsafe { (self.0.tint_notification_action_buttons)(
            self.0.object.as_ptr(), &mut value) })?;
        Ok(value)
    }
    /// Second original Builder Resources.getBoolean, before conditional uiMode.
    pub fn enable_night_mode(&self)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut value = false;
        callback_result(unsafe { (self.0.enable_night_mode)(
            self.0.object.as_ptr(), &mut value) })?;
        Ok(value)
    }
    /// Read only when enable_night_mode returned true in the Builder constructor.
    pub fn configuration_ui_mode(&self)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut value = 0;
        callback_result(unsafe { (self.0.configuration_ui_mode)(self.0.object.as_ptr(), &mut value) })?;
        Ok(value)
    }
    /// Borrow the ApplicationInfo of this selected Context's LoadedApk, including cache hits.
    pub fn with_application_info<R, F>(&self, read: F)
        -> Result<R, native_handler_runtime::CallbackFailure>
    where F: FnOnce(&ApplicationResourceInfoView) -> R {
        struct Slot<F, R> { read: Option<F>, result: Option<R> }
        unsafe extern "C" fn receive<F, R>(output: *mut c_void,
            view: *const ApplicationResourceInfoView)
        where F: FnOnce(&ApplicationResourceInfoView) -> R {
            let slot = &mut *output.cast::<Slot<F, R>>();
            if let (Some(read), Some(view)) = (slot.read.take(), view.as_ref()) {
                slot.result = Some(read(view));
            }
        }
        let mut slot: Slot<F, R> = Slot { read: Some(read), result: None };
        callback_result(unsafe { (self.0.with_application_info)(self.0.object.as_ptr(),
            receive::<F, R>, (&mut slot as *mut Slot<F, R>).cast()) })?;
        slot.result.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "LoadedApk omitted its ApplicationInfo callback")))
    }
}

/// Borrowed manager reference; the consumer clones to retain the exact cached instance.
pub type TextClassificationManagerResult = unsafe extern "C" fn(*mut c_void,
    *const native_application_abi::Reference);

/// Constructor-only manager view reached by Assistant SmartSuggestionsHelper.
#[derive(Clone)]
pub struct TextClassificationManager {
    /// Retains the Context-cached manager and its constructor Context without starting service.
    pub reference: SharedReference,
}
impl ServiceContext {
    /// ContextImpl.createApplicationContext with the actual embedded ApplicationInfo.
    /// None is only the checked NameNotFound branch; all other failures remain typed.
    pub fn create_application_context_for_notification_builder(&self,
        info: &ApplicationResourceInfoView, flags: i32)
        -> Result<Option<BuilderContext>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            context: *const native_application_abi::NotificationBuilderContext) {
            *output.cast::<Option<Option<BuilderContext>>>() = Some(context.as_ref().cloned()
                .map(BuilderContext));
        }
        let mut result: Option<Option<BuilderContext>> = None;
        callback_result(unsafe { (self.create_resource_application_context)(self.reference.as_ptr(),
            info, flags, receive, (&mut result as *mut Option<Option<BuilderContext>>).cast()) })?;
        result.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Service Context omitted its application-Context result")))
    }
    /// Borrow the same original Service Context after a null-info or NameNotFound fallback.
    pub fn notification_builder_base_context(&self)
        -> Result<BuilderContext, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            context: *const native_application_abi::NotificationBuilderContext) {
            *output.cast::<Option<BuilderContext>>() = context.as_ref().cloned()
                .map(BuilderContext);
        }
        let mut result: Option<BuilderContext> = None;
        callback_result(unsafe { (self.notification_builder_base_context)(self.reference.as_ptr(),
            receive, (&mut result as *mut Option<BuilderContext>).cast()) })?;
        result.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Service Context omitted its own Builder view")))
    }
    /// Retrieves the original per-Context cached manager, preserving nullable lookup/error.
    pub fn text_classification_manager(&self)
        -> Result<Option<TextClassificationManager>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void,
            manager: *const native_application_abi::Reference) {
            *output.cast::<Option<Reference>>() = manager.as_ref().cloned();
        }
        let mut manager: Option<Reference> = None;
        let error = unsafe { (self.get_text_classification_manager)(self.reference.as_ptr(),
            receive, (&mut manager as *mut Option<Reference>).cast()) };
        if error.is_null() { Ok(manager.map(|reference| TextClassificationManager {
            reference: unsafe { SharedReference::from_owned(reference) },
        })) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
}

/// Borrowed same-Context StorageManager or its original construction error.
pub type StorageManagerResult = unsafe extern "C" fn(
    *mut c_void, *const StorageManager, *const u8, usize);

/// Borrowed Settings view or original Context resolver construction error.
pub type StorageThresholdSettingsResult = unsafe extern "C" fn(
    *mut c_void, *const StorageThresholdSettings, *const u8, usize);

/// One Service-lifetime view of Settings.Global over this Service's actual base Context.
#[repr(C)]
#[derive(Clone)]
pub struct StorageThresholdSettings {
    /// Retains the Context resolver and original Settings provider holder.
    pub reference: Reference,
    /// Settings.Global.getInt(SYS_STORAGE_THRESHOLD_PERCENTAGE, 5).
    pub percentage: unsafe extern "C" fn(*const c_void, *mut i32) -> *mut c_void,
    /// Settings.Global.getLong(SYS_STORAGE_THRESHOLD_MAX_BYTES, 500 MiB).
    pub max_bytes: unsafe extern "C" fn(*const c_void, *mut i64) -> *mut c_void,
}
impl StorageThresholdSettings {
    /// Reads the current percentage without caching its scalar value.
    pub fn percentage(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut value = 0;
        let error = unsafe { (self.percentage)(self.reference.as_ptr(), &mut value) };
        if error.is_null() { Ok(value) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
    }
    /// Reads the current upper limit without caching its scalar value.
    pub fn max_bytes(&self) -> Result<i64, native_handler_runtime::CallbackFailure> {
        let mut value = 0;
        let error = unsafe { (self.max_bytes)(self.reference.as_ptr(), &mut value) };
        if error.is_null() { Ok(value) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
    }
}

/// Retained view of the original Context-cached Framework StorageManager.
#[repr(transparent)]
#[derive(Clone)]
pub struct StorageManager(StorageManagerParts);

impl StorageManager {
    /// Receives the same StorageManager and its original Context operations.
    ///
    /// # Safety
    /// The allocating owner must issue the retained object and all operations
    /// for that same instance, keeping them live through every call and release.
    pub unsafe fn from_owner_parts(parts: StorageManagerParts) -> Self {
        Self(parts)
    }
}

impl std::ops::Deref for StorageManager {
    type Target = StorageManagerParts;

    fn deref(&self) -> &Self::Target { &self.0 }
}

/// C layout filled by the original allocating owner.
#[repr(C)]
#[derive(Clone)]
pub struct StorageManagerParts {
    /// Retains the allocating Context and its single cached StorageManager instance.
    pub reference: Reference,
    /// Reads the same cached manager's live Context user ID at the static caller's invocation.
    pub context_user_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Uses this manager's original mResolver for the two Settings.Global reads.
    pub get_threshold_settings: unsafe extern "C" fn(
        *const c_void, StorageThresholdSettingsResult, *mut c_void),
}

impl StorageManager {
    /// Original instance `StorageManager.getStorageVolumes`: evaluate `mContext.getUserId`,
    /// then enter the Framework static helper with REAL_STATE | INCLUDE_INVISIBLE.
    pub fn storage_volumes(&self)
        -> Result<Vec<Option<native_storage_manager_client::StorageVolume>>,
            native_handler_runtime::CallbackFailure> {
        let user_id = unsafe { (self.context_user_id)(self.reference.as_ptr()) };
        // Collections.addAll dereferences the returned array here; null elements remain elements.
        native_storage_manager_client::get_volume_list(user_id, 1536)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Lazily reaches Settings.Global through this cached manager's original mResolver.
    pub fn threshold_settings(&self) -> Result<StorageThresholdSettings, String> {
        unsafe extern "C" fn receive(output: *mut c_void,
            settings: *const StorageThresholdSettings, error: *const u8, length: usize) {
            let result = if error.is_null() {
                settings.as_ref().cloned().ok_or_else(||
                    "StorageManager supplied no threshold Settings view".to_owned())
            } else {
                Err(std::str::from_utf8_unchecked(std::slice::from_raw_parts(error, length)).to_owned())
            };
            *output.cast::<Option<Result<StorageThresholdSettings, String>>>() = Some(result);
        }
        let mut result = None;
        unsafe { (self.get_threshold_settings)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<Result<StorageThresholdSettings, String>>).cast()); }
        result.expect("synchronous StorageManager threshold Settings result")
    }
}

/// Borrowed manager/status response; a null manager represents only original Context absence.
pub type PackageManagerResult = unsafe extern "C" fn(*mut c_void, *const PackageManager, StatusRef);
/// Borrowed successful nonnull String. An error never supplies a fabricated controller name.
pub type PackageNameResult = unsafe extern "C" fn(*mut c_void, *const u8, usize, StatusRef);
/// UID=-1 on successful NameNotFound; all other failures retain their original status.
pub type PackageUidResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef);
/// Borrowed target SDK from one ApplicationInfo query; `found=false` is only NameNotFound.
pub type ApplicationTargetSdkResult = unsafe extern "C" fn(*mut c_void, bool, i32, StatusRef);
/// Original ApplicationPackageManager view; no new owner state or package cache.
#[repr(transparent)]
#[derive(Clone)]
pub struct PackageManager(PackageManagerParts);

impl PackageManager {
    /// Receives the same ApplicationPackageManager and its original Context operations.
    ///
    /// # Safety
    /// The allocating owner must issue the retained object and all operations
    /// for that same instance, keeping them live through every call and release.
    pub unsafe fn from_owner_parts(parts: PackageManagerParts) -> Self {
        Self(parts)
    }
}

impl std::ops::Deref for PackageManager {
    type Target = PackageManagerParts;

    fn deref(&self) -> &Self::Target { &self.0 }
}

/// C layout filled by the original allocating owner.
#[repr(C)]
#[derive(Clone)]
pub struct PackageManagerParts {
    /// Strong reference retained/released in the Context allocating image.
    pub reference: SharedReference,
    /// Per-instance cached getPermissionControllerPackageName.
    pub permission_controller_name: unsafe extern "C" fn(*const c_void, PackageNameResult, *mut c_void),
    /// flags=0 public package UID query, with explicit target user and nullable package name.
    pub uid_for_user: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, PackageUidResult, *mut c_void),
    /// Uncached nullable SDK sandbox package selected by PMS; null differs from empty bytes.
    pub sdk_sandbox_name: unsafe extern "C" fn(*const c_void, PackageNameResult, *mut c_void),
    /// ExplicitHealthCheckServiceImpl's fixed action query using this Context's user and APP UID.
    pub network_stack_services: unsafe extern "C" fn(*const c_void, NetworkStackServicesResult, *mut c_void),
    /// `getApplicationInfoAsUser(pkg, flags, user).targetSdkVersion` on this same cached PM.
    pub application_target_sdk_as_user: unsafe extern "C" fn(*const c_void,
        *const u8, usize, i64, i32, ApplicationTargetSdkResult, *mut c_void),
}

/// Borrowed original ResolveInfo fields used by the one admitted service query.
#[repr(C)]
pub struct NetworkStackServiceCandidateView {
    /// Borrowed manifest package UTF-8 bytes.
    pub package_name: *const u8,
    /// Manifest package byte length.
    pub package_name_length: usize,
    /// Borrowed manifest class UTF-8 bytes.
    pub class_name: *const u8,
    /// Manifest class byte length.
    pub class_name_length: usize,
    /// Original ApplicationInfo.FLAG_SYSTEM bit, not the ServiceInfo flags.
    pub system: bool,
}
/// One synchronous borrowed list/status from the Context's cached PackageManager.
pub type NetworkStackServicesResult = unsafe extern "C" fn(*mut c_void,
    *const NetworkStackServiceCandidateView, usize, StatusRef);
/// Owned facts from the original Package resolver, in its result order.
pub struct NetworkStackServiceCandidate {
    /// Original ServiceInfo.applicationInfo.packageName.
    pub package_name: String,
    /// Original ServiceInfo.name.
    pub class_name: String,
    /// Original ApplicationInfo.FLAG_SYSTEM bit.
    pub system: bool,
}
impl PackageManager {
    /// Runs the fixed flags=0 action query, preserving the actual APP's Binder exception.
    pub fn network_stack_services(&self) -> binder::Result<Vec<NetworkStackServiceCandidate>> {
        unsafe extern "C" fn receive(output: *mut c_void, rows: *const NetworkStackServiceCandidateView,
            count: usize, status: StatusRef) {
            let result = status.copy_result().map(|()| {
                let rows = if count == 0 { &[][..] } else { std::slice::from_raw_parts(rows, count) };
                rows.iter().map(|row| NetworkStackServiceCandidate {
                    package_name: std::str::from_utf8_unchecked(std::slice::from_raw_parts(row.package_name,
                        row.package_name_length)).to_owned(),
                    class_name: std::str::from_utf8_unchecked(std::slice::from_raw_parts(row.class_name,
                        row.class_name_length)).to_owned(), system: row.system,
                }).collect()
            });
            *output.cast::<Option<binder::Result<Vec<NetworkStackServiceCandidate>>>>() = Some(result);
        }
        let mut result = None;
        unsafe { (self.network_stack_services)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<binder::Result<Vec<NetworkStackServiceCandidate>>>).cast()); }
        result.expect("synchronous Context PackageManager service-query result")
    }
}

/// Context pins the same cached manager until the consumer releases this view.
#[repr(transparent)]
#[derive(Clone)]
pub struct AppOpsManager(AppOpsManagerParts);

impl AppOpsManager {
    /// Receives the same AppOpsManager and its original Context operations.
    ///
    /// # Safety
    /// The allocating owner must issue the retained object and all operations
    /// for that same instance, keeping them live through every call and release.
    pub unsafe fn from_owner_parts(parts: AppOpsManagerParts) -> Self {
        Self(parts)
    }
}

impl std::ops::Deref for AppOpsManager {
    type Target = AppOpsManagerParts;

    fn deref(&self) -> &Self::Target { &self.0 }
}

/// C layout filled by the original allocating owner.
#[repr(C)]
#[derive(Clone)]
pub struct AppOpsManagerParts {
    /// Owned view retaining the actual Context and its cached Manager, not another cache.
    pub reference: Reference,
    /// Synchronous query; package bytes and reply storage are borrowed only for this call.
    pub check_raw: unsafe extern "C" fn(
        *const c_void, i32, i32, *const u8, usize, ModeResult, *mut c_void),
    /// Original cached AppOpsManager historical query; request/listener borrowed for the call.
    pub historical: native_appops_framework_client::HistoricalQuery,
}

#[derive(Debug)]
/// Distinguishes an original Framework exception from an explicitly unfinished producer branch.
pub enum ConstructionError {
    /// Retains the original Binder status, including its LocalException lease.
    Framework(binder::Status),
    /// Existing Context construction gap; cannot be treated as a successful absent service.
    Incomplete(String),
}

impl std::fmt::Display for ConstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(status) => std::fmt::Display::fmt(status, f),
            Self::Incomplete(reason) => write!(f, "AppOpsManager construction incomplete: {reason}"),
        }
    }
}
impl std::error::Error for ConstructionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Framework(status) => Some(status), Self::Incomplete(_) => None }
    }
}

impl ServiceContext {
    /// Original Context check with explicit calling identity, including the shared Framework cache.
    pub fn check_permission(&self, permission: &str, pid: i32, uid: i32) -> binder::Result<i32> {
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { (self.check_permission)(self.reference.as_ptr(), permission.as_ptr(), permission.len(),
            pid, uid, permission_result, (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("synchronous Context permission result")
    }
    /// Executes the original Context enforcement body, not a consumer-local denial formatter.
    pub fn enforce_permission(&self, permission: &str, pid: i32, uid: i32, message: &str) -> binder::Result<()> {
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { (self.enforce_permission)(self.reference.as_ptr(), permission.as_ptr(), permission.len(),
            pid, uid, message.as_ptr(), message.len(), permission_result,
            (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("synchronous Context enforcement result").map(|_| ())
    }
    /// Selects this Context's actual ApplicationPackageManager before later argument evaluation.
    pub fn package_manager(&self) -> binder::Result<Option<PackageManager>> {
        unsafe extern "C" fn receive(output: *mut c_void, manager: *const PackageManager, status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<PackageManager>>>>() =
                Some(status.copy_result().map(|()| manager.as_ref().cloned()));
        }
        let mut result = None;
        unsafe { (self.get_package_manager)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<binder::Result<Option<PackageManager>>>).cast()); }
        result.expect("synchronous Context PackageManager result")
    }
    /// Fetches this Service base Context's cached manager at the original call site.
    pub fn storage_manager(&self) -> Result<Option<StorageManager>, String> {
        unsafe extern "C" fn receive(output: *mut c_void, manager: *const StorageManager,
            error: *const u8, length: usize) {
            let result = if error.is_null() {
                Ok(manager.as_ref().cloned())
            } else {
                Err(std::str::from_utf8_unchecked(std::slice::from_raw_parts(error, length)).to_owned())
            };
            *output.cast::<Option<Result<Option<StorageManager>, String>>>() = Some(result);
        }
        let mut result = None;
        unsafe { (self.get_storage_manager)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<Result<Option<StorageManager>, String>>).cast()); }
        result.expect("synchronous Context StorageManager result")
    }
    /// The original Context.getSystemService call, including a nullable result.
    pub fn app_ops(&self) -> Result<Option<AppOpsManager>, ConstructionError> {
        unsafe extern "C" fn receive(output: *mut c_void, manager: *const AppOpsManager,
            status: StatusRef, pending: *const u8, length: usize) {
            let result = if length != 0 {
                Err(ConstructionError::Incomplete(std::str::from_utf8_unchecked(
                    std::slice::from_raw_parts(pending, length)).to_owned()))
            } else {
                status.copy_result().map(|()| manager.as_ref().cloned())
                    .map_err(ConstructionError::Framework)
            };
            *output.cast::<Option<Result<Option<AppOpsManager>, ConstructionError>>>() = Some(result);
        }
        let mut result = None;
        unsafe { (self.get_app_ops)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<Result<Option<AppOpsManager>, ConstructionError>>).cast()); }
        result.expect("synchronous Context AppOps result")
    }
}

unsafe extern "C" fn permission_result(output: *mut c_void, result: i32, status: StatusRef) {
    *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| result));
}

impl PackageManager {
    /// PRE_BOOT NotificationEntry's one MATCH_ALL ApplicationInfo lookup. None is the checked
    /// NameNotFound branch; all other Binder/RemoteException statuses remain typed errors.
    pub fn application_target_sdk_as_user(&self, package: &str, flags: i64, user: i32)
        -> binder::Result<Option<i32>> {
        unsafe extern "C" fn receive(output: *mut c_void, found: bool, target_sdk: i32,
            status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<i32>>>>() = Some(status.copy_result()
                .map(|()| found.then_some(target_sdk)));
        }
        let mut result: Option<binder::Result<Option<i32>>> = None;
        unsafe { (self.application_target_sdk_as_user)(self.reference.as_ptr(),
            package.as_ptr(), package.len(), flags, user, receive,
            (&mut result as *mut Option<binder::Result<Option<i32>>>).cast()); }
        result.expect("synchronous Context ApplicationInfo target SDK reply")
    }
    /// Original uncached getSdkSandboxPackageName on the Context's retained manager.
    pub fn sdk_sandbox_package_name(&self) -> binder::Result<Option<String>> {
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, len: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<String>>>>() = Some(status.copy_result().map(|()|
                if bytes.is_null() { None } else {
                    Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len)).to_owned())
                }));
        }
        let mut result = None;
        unsafe { (self.sdk_sandbox_name)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<binder::Result<Option<String>>>).cast()); }
        result.expect("synchronous Context sandbox name reply")
    }
    /// Uses the retained manager's existing controller-name cache.
    pub fn permission_controller_package_name(&self) -> binder::Result<String> {
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, len: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<String>>>() = Some(status.copy_result().map(|()|
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len)).to_owned()));
        }
        let mut result = None;
        unsafe { (self.permission_controller_name)(self.reference.as_ptr(), receive,
            (&mut result as *mut Option<binder::Result<String>>).cast()); }
        result.expect("synchronous PermissionController name")
    }
    /// None matches only the original checked NameNotFoundException branch.
    pub fn package_uid_for_user(&self, package: Option<&str>, user: i32) -> binder::Result<Option<i32>> {
        unsafe extern "C" fn receive(output: *mut c_void, uid: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<i32>>>>() = Some(status.copy_result()
                .map(|()| (uid >= 0).then_some(uid)));
        }
        let mut result = None;
        unsafe { (self.uid_for_user)(self.reference.as_ptr(), package.map_or(std::ptr::null(), str::as_ptr),
            package.map_or(0, str::len), user, receive,
            (&mut result as *mut Option<binder::Result<Option<i32>>>).cast()); }
        result.expect("synchronous Package UID")
    }
}

impl AppOpsManager {
    /// Original Context-cached Manager; no direct HistoricalRegistry access or extra cache.
    pub fn get_historical_ops(&self, request: &native_appops_framework_client::HistoricalRequest,
        executor: &native_appops_framework_client::HistoricalExecutor)
        -> Result<(), native_appops_framework_client::QueryError> {
        unsafe { native_appops_framework_client::query_historical(
            self.reference.as_ptr(), self.historical, request, executor) }
    }
    /// AppOpsManager.unsafeCheckOpRaw's numeric delegate: no mode conversion or identity change.
    pub fn unsafe_check_op_raw(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, native_appops_framework_client::QueryError> {
        type Error = native_appops_framework_client::QueryError;
        unsafe extern "C" fn receive(output: *mut c_void, mode: i32, status: StatusRef, kind: u8) {
            *output.cast::<Option<Result<i32, Error>>>() = Some(status.copy_result()
                .map(|()| mode).map_err(|status| match kind {
                    0 => Error::Framework(status),
                    1 => Error::DeadSystem(status),
                    2 => Error::RemoteFromSystemServer(status),
                    _ => unreachable!("AppOps producer failure classification"),
                }));
        }
        let mut result = None;
        unsafe { (self.check_raw)(self.reference.as_ptr(), code, uid, package.as_ptr(), package.len(),
            receive, (&mut result as *mut Option<Result<i32, Error>>).cast()); }
        result.expect("synchronous AppOps raw result")
    }
}
