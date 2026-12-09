// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread consumer for API-34 local ContentProvider package contexts.
//!
//! Package and Storage facts arrive in the frozen provider carrier.  This module only validates
//! and consumes that snapshot through ActivityThread's one process-local LoadedPackage registry.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::app_image_components::{
    NativeImageCrashOrigin, NativeImageExceptionTarget, NativeImageUncaughtCrashSink,
};
use super::loaded_package::{
    LoadedPackageFacts, LoadedPackageIdentity, LoadedPackageRegistry, ProcessLoadedPackage,
};
use super::native_image::{
    decode_exact_uncaught_crash, invoke_domain_v1, DomainDecoder, DomainEncoder,
    FfiDomainDispatchV1, FfiProviderDispatchV1, FfiDomainRequestV1, FfiDomainResponseV1, NativeAppImageComponent,
    DOMAIN_MAX_PAYLOAD_SIZE,
};
use super::{
    ApplicationStorageData, BindApplicationData, ContextFilesDirectoryFacts, ContextStorageKind,
    NativeApplicationContext, NativeContentProvider, NativeContentProviderComponentFactory,
    NativeContentProviderContext, NativeContentProviderContextAuthority,
    ActivityThreadStartupError,
};
use crate::native_content_adapter::{
    ContentProviderLoadedPackageInfo, ContentProviderMetaDataValue,
    ContentProviderPermissionPattern, ContentProviderPublicationInfo,
    ContentProviderPublicationPathPermission, ContentProviderPublicationProcessSeed,
};
use crate::native_content_runtime::{
    ContentArguments, ContentAttribution, ContentCall, ContentCallResult, ContentError,
    ContentFileDescriptor, ContentMutation, ContentMutationResult, ContentProviderEndpoint,
    ContentQuery, ContentQueryResult, ContentUri, ContentValue, ContentValues, MutationKind,
};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use native_content_provider_image_abi as provider_image;
use crate::native_database_cursor::contract::{CrossProcessCursor, CursorFailure};

const CONTENT_PROVIDER_IMAGE_INTERFACE_ABI_V1: u32 = 1;
// The same Provider transport, with the framework SearchIndexablesProvider superclass selected.
const SEARCH_INDEXABLES_IMAGE_INTERFACE_ABI_V2: u32 = 2;
const CONTENT_PROVIDER_IMAGE_DOMAIN_V1: u64 = 0x5052_4f56_4944_4552;
const PROVIDER_STATUS_OK: i32 = 0;
const PROVIDER_STATUS_ERROR: i32 = 1;
const PROVIDER_STATUS_CONTENT_ERROR: i32 = 2;
const PROVIDER_STATUS_UNCAUGHT_CRASH: i32 = 3;
const PROVIDER_ATTACH: u32 = 1;
const PROVIDER_ON_LOW_MEMORY: u32 = 3;
const PROVIDER_ON_TRIM_MEMORY: u32 = 4;
const PROVIDER_ENDPOINT_ID: u32 = 5;
const PROVIDER_IS_ALIVE: u32 = 6;
const PROVIDER_QUERY: u32 = 7;
const PROVIDER_CALL: u32 = 8;
const PROVIDER_MUTATE: u32 = 9;
const PROVIDER_OPEN_FILE: u32 = 10;
const PROVIDER_HOST_GET_FILES_DIR: u32 = 1;
const PROVIDER_HOST_GET_CACHE_DIR: u32 = 2;
const PROVIDER_HOST_RESOLVE_XML_METADATA: u32 = 3;
const PROVIDER_HOST_ACTIVITY_LOW_RAM: u32 = 4;

#[repr(C)]
struct ProviderXmlReceiver {
    struct_size: u32,
    reserved: u32,
    context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void)>,
    receive_failure: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void)>,
}

impl ProviderXmlReceiver {
    // The owned lease is transferred synchronously, before returning ERROR. No stack is
    // captured here and no exception class is inferred from the transport diagnostic.
    unsafe fn failure(&self, operation: u32,
        failure: native_handler_runtime::CallbackFailure) -> String {
        let diagnostic = failure.to_string();
        (self.receive_failure.expect("validated Provider failure receiver"))(
            self.context, operation, failure.into_owned_handle());
        diagnostic
    }

    unsafe fn status(&self, operation: u32, status: binder::Status) -> String {
        self.failure(operation, native_binder_death::failure::status_to_callback_failure(status))
    }
}

unsafe fn provider_result_receiver(request: &FfiDomainRequestV1)
    -> Result<&ProviderXmlReceiver, String> {
    let sink = request.host_context.cast::<ProviderXmlReceiver>().as_ref()
        .ok_or_else(|| "Provider result receiver is null".to_owned())?;
    if sink.struct_size != std::mem::size_of::<ProviderXmlReceiver>() as u32
        || sink.reserved != 0 || sink.receive_failure.is_none() {
        return Err("Provider result receiver failed V1 validation".to_owned());
    }
    Ok(sink)
}

/// Complete Provider V1 operation carrier at the V2 image component's `operations` field.
pub(crate) use provider_image::OperationsV1 as NativeContentProviderImageOperationsV1;

fn validate_provider_component(
    component: &NativeAppImageComponent,
) -> Result<(FfiProviderDispatchV1, bool, Option<provider_image::OperationsV3>), String> {
    let live_cursor = matches!(component.interface_abi_version(),
        provider_image::VERSION | provider_image::SEARCH_INDEXABLES_VERSION);
    let expected_size = if live_cursor { std::mem::size_of::<provider_image::OperationsV3>() }
        else { std::mem::size_of::<NativeContentProviderImageOperationsV1>() };
    let search_indexables = matches!(component.interface_abi_version(),
        SEARCH_INDEXABLES_IMAGE_INTERFACE_ABI_V2 | provider_image::SEARCH_INDEXABLES_VERSION);
    if !live_cursor && !search_indexables && component.interface_abi_version() != CONTENT_PROVIDER_IMAGE_INTERFACE_ABI_V1
        || component.interface_struct_size() as usize != expected_size
    {
        return Err(format!(
            "Native ContentProvider component interface is ABI {}/{}, expected {}/{}",
            component.interface_abi_version(),
            component.interface_struct_size(),
            CONTENT_PROVIDER_IMAGE_INTERFACE_ABI_V1,
            expected_size
        ));
    }
    let operations = component.operations().as_ptr();
    if (operations as usize) % std::mem::align_of::<NativeContentProviderImageOperationsV1>() != 0 {
        return Err("Native ContentProvider component operations are misaligned".to_owned());
    }
    let operations = unsafe { &*operations.cast::<NativeContentProviderImageOperationsV1>() };
    if operations.struct_size as usize != expected_size
        || operations.reserved != 0
        || operations.domain != CONTENT_PROVIDER_IMAGE_DOMAIN_V1
        || operations.dispatch.is_none()
    {
        return Err("Native ContentProvider component operations failed V1 validation".to_owned());
    }
    let dispatch = operations.dispatch.expect("validated Provider dispatch");
    if !component.callback_owned_by_image(dispatch as *const () as *const c_void) {
        return Err(
            "Native ContentProvider dispatch is not owned by its verified application image"
                .to_owned(),
        );
    }
    let typed = if live_cursor {
        let typed = unsafe { *component.operations().cast::<provider_image::OperationsV3>().as_ref() };
        for callback in [typed.attach as *const (), typed.provider_name as *const (),
            typed.query as *const (), typed.get_type as *const (), typed.insert as *const (),
            typed.delete as *const (), typed.superclass as *const (), typed.call as *const (),
            typed.provider_simple_name as *const ()] {
            if !component.callback_owned_by_image(callback.cast()) {
                return Err("Native ContentProvider public callback is not owned by its verified image".into());
            }
        }
        Some(typed)
    } else { None };
    Ok((dispatch, search_indexables, typed))
}

struct ProviderContextBridge {
    context: NativeApplicationContext,
}
// Original mContext and captured mTransport AppOpsManager. This outward manager
// retains the same Context cache identity; no second manager or permission table.
struct ProviderContextAccess {
    context: NativeApplicationContext,
    app_ops: Mutex<Option<Arc<super::NativeContextAppOpsManager>>>,
}
impl crate::native_content_provider::ContextAccess for ProviderContextAccess {
    fn sdk_context(&self) -> native_application_abi::Context {
        self.context.for_application_attach()
    }
    fn attach_app_ops(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let manager = self.context.appops_manager().map_err(|error| match error {
            crate::native_context_impl::NativeAppOpsConstructionError::Framework(status) =>
                native_binder_death::failure::status_to_callback_failure(status),
            boundary => native_handler_runtime::CallbackFailure::new(boundary),
        })?;
        *self.app_ops.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = manager.map(Arc::new);
        Ok(())
    }
    fn app_ops_manager(&self) -> Option<native_application_abi::Reference> {
        let manager = self.app_ops.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()?;
        // The already-captured Arc, not Arc<Arc<T>> or another Context facade.
        // API: M:android.content.ContentProvider#getAppOpsManager()
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<super::NativeContextAppOpsManager>());
        }
        // API: M:android.content.ContentProvider#getAppOpsManager()
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<super::NativeContextAppOpsManager>()));
        }
        Some(unsafe { native_application_abi::Reference::from_raw_parts(Arc::into_raw(manager).cast(), retain, release) })
    }
    fn check_package(&self, uid: i32, package: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        let manager = self.app_ops.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.check_package(uid, package)
            .map_err(|error| native_binder_death::failure::status_to_callback_failure(error.into_status()))
    }
    fn check_permission(&self, permission: &str, pid: i32, uid: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.context.check_permission(Some(permission), pid, uid)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }
    fn check_data_permission(&self, permission: &str, source: &ContentAttribution)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let context_source = self.context.attribution_source_object()?;
        let caller = source.attribution_source.as_ref().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ContentProvider caller has no original AttributionSource")))?;
        let source = crate::native_attribution_source_client::StateObject::with_next(&context_source, Some(caller));
        let manager = self.context.permission_checker_manager()
            .map_err(native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.check_permission_for_data_delivery_from_data_source(permission, &source,
            |permission, pid, uid| self.context.check_permission(Some(permission), pid, uid)
                .map_err(native_binder_death::failure::status_to_callback_failure))
    }
    fn check_data_op(&self, op_name: Option<&str>, source: &ContentAttribution)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        // Original PermissionChecker first evaluates Context.getSystemService, then
        // AppOpsManager.strOpToOp and AttributionSource.asState before invoking it.
        let manager = self.context.permission_checker_manager()
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let op = crate::native_appops_framework_metadata::str_op_to_op(op_name).ok_or_else(|| {
            let message: Vec<u16> = format!("Unknown operation string: {}",
                op_name.unwrap_or("null")).to_utf16_vec();
            native_throwable_sdk::illegal_argument_message(Some(&message))
        })?;
        let caller = source.attribution_source.as_ref().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ContentProvider caller has no original AttributionSource")))?;
        manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .check_op_for_data_delivery(op, caller, None)
    }
    fn check_uri_permission(&self, uri: &native_uri_abi::UriReference, pid: i32, uid: i32, mode: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.context.check_uri_permission(uri, pid, uid, mode)
    }
    fn type_logging(&self, authority: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = (|| {
            let authority = authority.map(String::from_utf16).transpose()
                .map_err(native_handler_runtime::CallbackFailure::new)?;
            let manager = self.context.package_manager()
                .map_err(native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let provider = manager.resolve_content_provider(authority.as_deref(), 0x80)
                .map_err(native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if provider.forceUriPermissions {
                return Err(crate::native_context_impl::context_boundary(
                    "ContentProvider forced-Uri MIME permission/stats branch is not paired"));
            }
            Ok(())
        })();
        // Original catch(Exception) ignores this diagnostic PM lookup's Android
        // failures, not Errors, opaque Native boundaries or arbitrary Rust errors.
        match result {
            Err(error) if CursorFailure::original(error.clone()).is_exception() => Ok(()),
            result => result,
        }
    }
}

enum ProviderComponent {
    Loaded(NativeAppImageComponent),
    System { instance: *mut c_void, _instance_root: Arc<dyn Send + Sync> },
}
impl ProviderComponent {
    fn instance(&self) -> *mut c_void {
        match self { Self::Loaded(component) => component.instance(),
            Self::System { instance, .. } => *instance }
    }
}

struct ProviderImageOwner {
    // Drop the image component before the retained reverse capability. Image destruction may use
    // the capability, and the generic component remains the sole application-instance owner.
    component: ProviderComponent,
    // APP instance is destroyed before its original superclass lease and Context.
    superclass: Option<Arc<crate::native_content_provider::ContentProvider>>,
    context_bridge: Mutex<Option<Box<ProviderContextBridge>>>,
    code_source: Option<Arc<ProcessLoadedPackage>>,
    dispatch: FfiProviderDispatchV1,
    typed: Option<provider_image::OperationsV3>,
    search_indexables: Option<crate::native_search_indexables_provider::SearchIndexablesProvider>,
    crash: Option<(NativeImageCrashOrigin, Arc<dyn NativeImageUncaughtCrashSink>)>,
}

// The original LoadedApk is the lifetime source itself, not a new Application,
// Provider allocation or registry. Its image remains loaded through final release.
fn provider_code_reference(loaded: &Arc<ProcessLoadedPackage>) -> native_application_abi::Reference {
    unsafe { native_application_abi::Reference::from_raw_parts(
        Arc::into_raw(loaded.clone()).cast(), retain_provider_code,
        release_provider_code,
    ) }
}
fn provider_code_binding(loaded: &Arc<ProcessLoadedPackage>) -> native_application_abi::SourceBinding {
    unsafe {
        native_application_abi::SourceBinding::from_owner_parts(
            native_application_abi::SharedReference::from_owned(
                native_application_abi::Reference::from_raw_parts(
                    Arc::into_raw(Arc::new(Arc::downgrade(loaded))).cast(),
                    retain_provider_code_binding, release_provider_code_binding,
                ),
            ),
            acquire_provider_code,
            0,
        )
    }
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn retain_provider_code(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<ProcessLoadedPackage>());
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn release_provider_code(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<ProcessLoadedPackage>()));
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn retain_provider_code_binding(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<std::sync::Weak<ProcessLoadedPackage>>());
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn release_provider_code_binding(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<std::sync::Weak<ProcessLoadedPackage>>()));
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn acquire_provider_code(raw: *const c_void,
    output: *mut native_application_abi::SharedReference) -> bool {
    let Some(source) = (*raw.cast::<std::sync::Weak<ProcessLoadedPackage>>()).upgrade()
        else { return false; };
    output.write(unsafe { native_application_abi::SharedReference::from_owned(provider_code_reference(&source)) });
    true
}

// V1 requires endpoint operations to be concurrently callable and lifecycle operations to remain
// on ActivityThread main. The opaque application instance is never dereferenced by Rust.
unsafe impl Send for ProviderImageOwner {}
unsafe impl Sync for ProviderImageOwner {}

impl ProviderImageOwner {
    fn checked(&self, failure: provider_image::Failure) -> Result<(), CursorFailure> {
        if failure.original.is_null() { return Ok(()); }
        let original = unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(
            failure.original) };
        let declared = native_sqlite_error_class::DatabaseExceptionClass::from_abi(failure.class);
        let mut failure = CursorFailure::original(original);
        if declared != native_sqlite_error_class::DatabaseExceptionClass::Unknown {
            failure.class = declared;
        }
        Err(failure)
    }
    fn superclass(&self) -> Result<Arc<crate::native_content_provider::ContentProvider>, CursorFailure> {
        self.superclass.clone().ok_or_else(|| provider_protocol_failure(
            "This live Provider lost its original ContentProvider superclass"))
    }
    fn typed(&self) -> Result<provider_image::OperationsV3, CursorFailure> {
        self.typed.ok_or_else(|| provider_protocol_failure(
            "This provider image has not paired its live Cursor API"))
    }

    fn call(
        &self,
        operation: u32,
        payload: &[u8],
    ) -> Result<super::native_image::DomainCallResult, ActivityThreadStartupError> {
        self.call_with_context(operation, payload, std::ptr::null_mut(), None)
    }

    fn call_with_context(&self, operation: u32, payload: &[u8], host_context: *mut c_void,
        host_dispatch: Option<FfiDomainDispatchV1>)
        -> Result<super::native_image::DomainCallResult, ActivityThreadStartupError> {
        invoke_domain_v1(
            self.component.instance(),
            |instance, request, response| {
                let mut status = PROVIDER_STATUS_ERROR;
                let failure = unsafe { (self.dispatch)(instance, request, response, &mut status) };
                if failure.is_null() { Ok(status) } else {
                    Err(ActivityThreadStartupError::Original(unsafe {
                        native_handler_runtime::CallbackFailure::from_owned_handle(failure)
                    }))
                }
            },
            operation,
            payload,
            &[],
            host_context,
            host_dispatch,
        )
    }

    fn lifecycle(&self, operation: u32, payload: &[u8]) -> Result<Vec<u8>, ActivityThreadStartupError> {
        let result = self.lifecycle_result(operation, self.call(operation, payload)?)?;
        if result.status != PROVIDER_STATUS_OK {
            return Err(ActivityThreadStartupError::from(if result.error.is_empty() {
                format!(
                    "Native ContentProvider operation {operation} failed with status {}",
                    result.status
                )
            } else {
                result.error
            }));
        }
        if !result.handles.is_empty() {
            close_unexpected_handles(result.handles);
            return Err("Native ContentProvider lifecycle returned descriptors".into());
        }
        Ok(result.payload)
    }

    fn lifecycle_result(
        &self,
        operation: u32,
        result: super::native_image::DomainCallResult,
    ) -> Result<super::native_image::DomainCallResult, ActivityThreadStartupError> {
        if result.status != PROVIDER_STATUS_UNCAUGHT_CRASH {
            return Ok(result);
        }
        if !result.error.is_empty() || !result.handles.is_empty() {
            close_unexpected_handles(result.handles);
            return Err(
                "Native ContentProvider exact crash returned an error or descriptor".into(),
            );
        }
        let crash = decode_exact_uncaught_crash(&result.payload)?;
        let stage = match operation {
            PROVIDER_ATTACH => "ContentProvider.attachInfo",
            PROVIDER_ON_LOW_MEMORY => "ContentProvider.onLowMemory",
            PROVIDER_ON_TRIM_MEMORY => "ContentProvider.onTrimMemory",
            _ => {
                return Err(
                    "Native ContentProvider endpoint returned a lifecycle crash outcome".into(),
                )
            }
        };
        let target = match operation {
            PROVIDER_ATTACH => NativeImageExceptionTarget::ProviderNull,
            PROVIDER_ON_LOW_MEMORY | PROVIDER_ON_TRIM_MEMORY => {
                NativeImageExceptionTarget::DirectUncaught
            }
            _ => unreachable!("validated Provider lifecycle operation"),
        };
        let (origin, sink) = self.crash.as_ref().ok_or_else(||
            ActivityThreadStartupError::from("system Provider returned an unpaired image crash".to_owned()))?;
        sink.fatal_after_exact_uncaught_crash(origin, target, stage, crash)
    }
}

/// Provider owner projected from one exact `LoadedPackage` image component.
struct NativeImageContentProvider {
    owner: Arc<ProviderImageOwner>,
}

impl NativeContentProviderContext {
    /// The original system-process Provider uses the same Framework superclass and
    /// public overrides as any image Provider. The host has already verified the
    /// callbacks' exact DSO provenance. This is a same-Framework Rust call, not a
    /// private APP export-transport operation or another Binder authority.
    ///
    /// # Safety
    /// instance is the validated live APP allocation. instance_root destroys it only
    /// after every escaped endpoint retires. Constructor entry guarantees resident code.
    pub unsafe fn image_provider_transport(&self, instance: *mut c_void,
        typed: provider_image::OperationsV3, instance_root: Arc<dyn Send + Sync>) -> Result<Arc<dyn ContentProviderEndpoint>, String> {
        if instance.is_null() || typed.legacy.struct_size != std::mem::size_of::<provider_image::OperationsV3>() as u32
            || typed.legacy.reserved != 0 || typed.legacy.domain != provider_image::DOMAIN {
            return Err("invalid system Provider public override receipt".to_owned());
        }
        let dispatch = typed.legacy.dispatch.ok_or("missing original Provider lifecycle dispatch")?;
        let superclass = crate::native_content_provider::retain_reference((typed.superclass)(instance))
            .map_err(str::to_owned)?;
        let owner = Arc::new(ProviderImageOwner {
            component: ProviderComponent::System { instance, _instance_root: instance_root },
            superclass: Some(superclass), context_bridge: Mutex::new(None),
            code_source: None,
            dispatch, typed: Some(typed), search_indexables: None, crash: None,
        });
        Ok(Arc::new(NativeImageContentProviderEndpoint { owner }))
    }

    /// Executes attachInfo's resident prefix on the SAME constructor-issued superclass.
    /// APP onCreate remains owned and invoked by the existing system-image lifecycle.
    ///
    /// # Safety
    /// The validated live allocation/table/code root remain retained through the call.
    pub unsafe fn attach_image_provider_superclass(&self, instance: *mut c_void,
        typed: &provider_image::OperationsV3, info: &ContentProviderPublicationInfo)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let base = crate::native_content_provider::retain_reference((typed.superclass)(instance))
            .map_err(|error| provider_protocol_failure(error).original)?;
        let access = Arc::new(ProviderContextAccess {
            context: self.application_context.clone(), app_ops: Mutex::new(None),
        });
        if !base.attach_info(access, crate::native_content_provider::Info {
            authorities: info.declared_authority_segments.iter()
                .map(|authority| authority.to_utf16_vec()).collect(),
            user: self.application_context.user_id() as i32,
            exported: info.exported, single_user: info.single_user,
            read_permission: info.read_permission.as_ref().map(|text| text.to_utf16_vec()),
            write_permission: info.write_permission.as_ref().map(|text| text.to_utf16_vec()),
            has_path_permissions: !info.path_permissions.is_empty(),
        })? { return Ok(false); }
            let mut output = ProviderTextResult::new();
            let failure = (typed.provider_simple_name)(instance, (&mut output as *mut ProviderTextResult).cast(),
                ProviderTextResult::receive);
            if !failure.original.is_null() {
                return Err(native_handler_runtime::CallbackFailure::from_owned_handle(failure.original));
            }
            let class = output.finish().map_err(|error| error.original)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            base.configure_logging(&class)?;
        Ok(true)
    }
}

impl NativeImageContentProvider {
    fn new(
        component: NativeAppImageComponent,
        loaded_package: Arc<ProcessLoadedPackage>,
        crash_origin: NativeImageCrashOrigin,
        crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    ) -> Result<Self, String> {
        let (dispatch, search_indexables, typed) = validate_provider_component(&component)?;
        let superclass = typed.map(|typed| unsafe {
            crate::native_content_provider::retain_reference((typed.superclass)(component.instance()))
        }).transpose().map_err(str::to_owned)?;
        Ok(Self {
            owner: Arc::new(ProviderImageOwner {
                component: ProviderComponent::Loaded(component),
                superclass,
                context_bridge: Mutex::new(None),
                code_source: Some(loaded_package),
                dispatch,
                typed,
                search_indexables: search_indexables.then(
                    crate::native_search_indexables_provider::SearchIndexablesProvider::new),
                crash: Some((crash_origin, crash_sink)),
            }),
        })
    }
}

/// One synchronous public override→super invocation. No reverse business dispatcher is
/// retained by the APP: the allocating superclass, same Context and full ProviderInfo stay
/// in their original Framework owners, and only the actual super-call position reaches here.
struct ProviderSuperclassAttachment<'a> {
    context: &'a NativeApplicationContext,
    info: &'a ContentProviderPublicationInfo,
}
/// Public ContentProvider.attachInfo for an already constructed nested APP Provider.
/// This retains the original ContextImpl and superclass, never asks AT to instantiate it.
/// # Safety
/// All arguments borrow same-cohort live API values; on_create is writable synchronously.
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_attach_info(
    reference: native_content_provider_abi::Reference,
    context: *const native_application_abi::Context,
    info: *const native_content_provider_abi::AttachmentInfo,
    simple_name: *const u16, simple_name_length: usize, on_create: *mut bool) -> *mut c_void {
    let result = (|| {
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = NativeApplicationContext::retain_api_reference(context.object.as_reference())?;
        let base = crate::native_content_provider::retain_reference(reference)
            .map_err(|error| provider_protocol_failure(error).original)?;
        unsafe fn units(text: native_content_provider_abi::Text)
            -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
            if !text.present { return Ok(None); }
            let mut value = Vec::new();
            value.try_reserve_exact(text.length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            if text.length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text.data, text.length)); }
            Ok(Some(value))
        }
        let info = info.as_ref().map(|info| {
            let authority = units(info.authority)?;
            let mut authorities = Vec::new();
            if let Some(authority) = authority {
                if authority.contains(&59) {
                    authorities.extend(authority.split(|unit| *unit == 59).map(<[u16]>::to_vec));
                    while authorities.last().map_or(false, Vec::is_empty) { authorities.pop(); }
                } else { authorities.push(authority); }
            }
            Ok::<_, native_handler_runtime::CallbackFailure>(crate::native_content_provider::Info {
                authorities, user: context.user_id() as i32, exported: info.exported,
                single_user: info.flags & 0x4000_0000 != 0,
                read_permission: units(info.read_permission)?, write_permission: units(info.write_permission)?,
                has_path_permissions: info.has_path_permissions,
            })
        }).transpose()?;
        let access = Arc::new(ProviderContextAccess { context: (*context).clone(), app_ops: Mutex::new(None) });
        *on_create = base.attach_info_optional(access, context.user_id() as i32, info)?;
        if *on_create {
            let simple = if simple_name_length == 0 { &[] } else { std::slice::from_raw_parts(simple_name, simple_name_length) };
            base.configure_logging(simple)?;
        }
        Ok::<(), native_handler_runtime::CallbackFailure>(())
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_attach_superclass(invocation: *const c_void,
    reference: native_content_provider_abi::Reference, simple_name: provider_image::Text,
    on_create: *mut bool) -> provider_image::Failure {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let invocation = invocation.cast::<ProviderSuperclassAttachment<'_>>().as_ref()
            .ok_or_else(|| provider_protocol_failure("missing public Provider super invocation").original)?;
        let on_create = on_create.as_mut()
            .ok_or_else(|| provider_protocol_failure("missing Provider onCreate block result").original)?;
        *on_create = false;
        let simple = if simple_name.length == 0 { &[] } else {
            if simple_name.data.is_null() {
                return Err(provider_protocol_failure("null Provider simple-name fact").original);
            }
            std::slice::from_raw_parts(simple_name.data, simple_name.length)
        };
        let base = crate::native_content_provider::retain_reference(reference)
            .map_err(|error| provider_protocol_failure(error).original)?;
        let info = invocation.info;
        let access = Arc::new(ProviderContextAccess {
            context: invocation.context.clone(), app_ops: Mutex::new(None),
        });
        if base.attach_info(access, crate::native_content_provider::Info {
            authorities: info.declared_authority_segments.iter()
                .map(|authority| authority.to_utf16_vec()).collect(),
            user: invocation.context.user_id() as i32, exported: info.exported,
            single_user: info.single_user,
            read_permission: info.read_permission.as_ref().map(|text| text.to_utf16_vec()),
            write_permission: info.write_permission.as_ref().map(|text| text.to_utf16_vec()),
            has_path_permissions: !info.path_permissions.is_empty(),
        })? {
            base.configure_logging(simple)?;
            *on_create = true;
        }
        Ok::<(), native_handler_runtime::CallbackFailure>(())
    }));
    match result {
        Ok(Ok(())) => provider_image::Failure::success(),
        Ok(Err(original)) => native_database_cursor_client::dispatch_failure(original),
        Err(_) => native_database_cursor_client::dispatch_failure(
            provider_protocol_failure("public Provider super invocation panicked").original),
    }
}

/// Original platform SliceProvider.attachInfo. Its derived allocation/state stays in Frame;
/// the APK borrows only the original public super-call receipt and its virtual onCreate.
/// # Safety
/// Reference, Attachment, simple-name span and callback remain live for this synchronous call.
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
#[no_mangle]
pub unsafe extern "C" fn native_slice_provider_sdk_attach_info(
    reference: *const crate::native_slice_provider::abi::SliceProviderReference,
    attachment: *const provider_image::Attachment, simple: native_uri_abi::Text,
    create_context: *mut c_void,
    create: unsafe extern "C" fn(*mut c_void, *mut bool) -> *mut c_void) -> *mut c_void {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let reference = reference.as_ref()
            .ok_or_else(|| provider_protocol_failure("missing platform SliceProvider reference").original)?;
        let attachment = attachment.as_ref()
            .ok_or_else(|| provider_protocol_failure("missing public SliceProvider attachment").original)?;
        attachment.validate()?;
        let invocation = attachment.superclass_context.cast::<ProviderSuperclassAttachment<'_>>().as_ref()
            .ok_or_else(|| provider_protocol_failure("missing original SliceProvider super invocation").original)?;
        let simple = simple.borrowed()
            .ok_or_else(|| provider_protocol_failure("missing SliceProvider simple-name fact").original)?;
        let owner = crate::native_slice_provider::retain_reference(reference)?;
        owner.attach_info(
            |base| provider_image::attach_superclass(attachment, base.as_reference(), simple),
            || {
                let mut created = false;
                let original = create(create_context, &mut created);
                if original.is_null() { Ok(created) } else {
                    Err(native_handler_runtime::CallbackFailure::from_owned_handle(original))
                }
            },
            || invocation.context.slice_manager().map(|manager|
                manager.map(|manager| manager.into_owner_lease())))
    }));
    match result {
        Ok(Ok(())) => std::ptr::null_mut(),
        Ok(Err(original)) => original.into_owned_handle(),
        Err(_) => provider_protocol_failure("platform SliceProvider attachInfo panicked")
            .original.into_owned_handle(),
    }
}

impl NativeContentProvider for NativeImageContentProvider {
    fn transport(&self) -> Arc<dyn ContentProviderEndpoint> {
        Arc::new(NativeImageContentProviderEndpoint {
            owner: Arc::clone(&self.owner),
        })
    }

    fn attach_info(
        &mut self,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        (|| {
        if let Some(prefix) = &self.owner.search_indexables {
            // SearchIndexablesProvider commits its raw authority and six Matcher
            // paths even when a subsequent validity check throws. The original
            // ContentProvider prefix and onCreate run only after this returns.
            prefix.attach_info(Some(&info.declared_raw_authority.to_utf16_vec()),
                info.exported, info.grant_uri_permissions, info.read_permission.as_deref())?;
        }
        let payload = encode_provider_attachment(context, info)?;
        if let Some(typed) = self.owner.typed {
            // installProvider creates a foreign package Context/factory, not a
            // foreign Application. Preserve an existing real publication when
            // present; otherwise root the SAME actual loaded code directly.
            let (code_source, source_binding) = if let Some(application) =
                context.application_context.cached_application(&info.package_name) {
                (application.native_reference(), unsafe {
                    crate::native_activity_thread_package_manager::application_source_binding(
                        application.as_owner_handle())
                })
            } else {
                let code = self.owner.code_source.as_ref().ok_or_else(||
                    ActivityThreadStartupError::from("Provider has no loaded code source".to_owned()))?;
                (provider_code_reference(code), provider_code_binding(code))
            };
            let actual_context = context.application_context.for_application_attach();
            let invocation = ProviderSuperclassAttachment {
                context: &context.application_context, info,
            };
            let attachment = provider_image::Attachment {
                struct_size: std::mem::size_of::<provider_image::Attachment>() as u32,
                reserved: 0, context: &actual_context,
                code_source: &code_source, info: payload.as_ptr(), info_length: payload.len(),
                authority: provider_image::bytes(info.declared_raw_authority.as_bytes()),
                exported: info.exported, grant_uri_permissions: info.grant_uri_permissions,
                superclass_context: (&invocation as *const ProviderSuperclassAttachment<'_>).cast(),
                attach_superclass: provider_attach_superclass,
                source_binding: &source_binding };
            self.owner.checked(unsafe { (typed.attach)(self.owner.component.instance(), &attachment) })
                .map_err(|error| ActivityThreadStartupError::Original(error.original))?;
            return Ok(());
        }
        // The legacy receipt alone retains its existing reverse Context pair.
        // Typed public attachInfo has no private host pair or whole-override once gate:
        // the superclass owns only its onCreate block, and override tails still run.
        let mut bridge_slot = self.owner.context_bridge.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if bridge_slot.is_some() {
            return Err("Native ContentProvider context was attached more than once".into());
        }
        let bridge = Box::new(ProviderContextBridge {
            context: context.application_context.clone(),
        });
        let bridge_pointer = &*bridge as *const ProviderContextBridge as *mut c_void;
        *bridge_slot = Some(bridge);
        drop(bridge_slot);
        let result = self.owner.call_with_context(PROVIDER_ATTACH, &payload,
            bridge_pointer, Some(provider_host_dispatch))?;
        let result = self.owner.lifecycle_result(PROVIDER_ATTACH, result)?;
        require_empty_provider_lifecycle(result, PROVIDER_ATTACH)
        })().map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_low_memory(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.owner
            .lifecycle(PROVIDER_ON_LOW_MEMORY, &[])
            .and_then(|payload| {
                if payload.is_empty() {
                    Ok(())
                } else {
                    Err("Native ContentProvider low-memory callback returned data".into())
                }
            }).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_trim_memory(&mut self, level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        (|| {
        let mut encoder = DomainEncoder::new();
        encoder.i32(level)?;
        self.owner
            .lifecycle(PROVIDER_ON_TRIM_MEMORY, &encoder.finish())
            .and_then(|payload| {
                if payload.is_empty() {
                    Ok(())
                } else {
                    Err("Native ContentProvider trim-memory callback returned data".into())
                }
            })
        })().map_err(ActivityThreadStartupError::into_callback_failure)
    }
}

fn require_empty_provider_lifecycle(
    result: super::native_image::DomainCallResult,
    operation: u32,
) -> Result<(), ActivityThreadStartupError> {
    if result.status != PROVIDER_STATUS_OK {
        return Err(ActivityThreadStartupError::from(if result.error.is_empty() {
            format!(
                "Native ContentProvider operation {operation} failed with status {}",
                result.status
            )
        } else {
            result.error
        }));
    }
    if !result.payload.is_empty() || !result.handles.is_empty() {
        close_unexpected_handles(result.handles);
        return Err(format!(
            "Native ContentProvider operation {operation} returned unexpected output"
        ).into());
    }
    Ok(())
}

fn encode_path(encoder: &mut DomainEncoder, path: &Path) -> Result<(), String> {
    encoder.bytes(path.as_os_str().as_bytes())
}

fn encode_storage_kind(
    encoder: &mut DomainEncoder,
    kind: ContextStorageKind,
) -> Result<(), String> {
    encoder.u32(match kind {
        ContextStorageKind::Default => 0,
        ContextStorageKind::CredentialProtected => 1,
        ContextStorageKind::DeviceProtected => 2,
    })
}

fn encode_string_slice(encoder: &mut DomainEncoder, values: &[String]) -> Result<(), String> {
    encoder.count(values.len())?;
    for value in values {
        encoder.string(value)?;
    }
    Ok(())
}

fn encode_string_map(
    encoder: &mut DomainEncoder,
    values: &BTreeMap<String, String>,
) -> Result<(), String> {
    encoder.count(values.len())?;
    for (key, value) in values {
        encoder.string(key)?;
        encoder.string(value)?;
    }
    Ok(())
}

fn encode_application_storage(
    encoder: &mut DomainEncoder,
    storage: &ApplicationStorageData,
) -> Result<(), String> {
    encoder.string(&storage.package_name)?;
    encoder.u32(storage.uid)?;
    encoder.u32(storage.user_id)?;
    encoder.u64(storage.package_generation)?;
    encoder.u64(storage.storage_generation)?;
    encode_path(encoder, &storage.data_dir)?;
    encode_path(encoder, &storage.credential_protected_data_dir)?;
    encode_path(encoder, &storage.device_protected_data_dir)?;
    encoder.bool(storage.default_to_device_protected_storage)?;
    encoder.bool(storage.app_data_allowed)?;
    encoder.bool(storage.app_data_paths_verified)?;
    encoder.bool(storage.credential_encrypted_storage_unlocked)?;
    encoder.bool(storage.credential_protected_data_prepared)?;
    encoder.bool(storage.device_protected_data_prepared)
}

fn encode_loaded_package(
    encoder: &mut DomainEncoder,
    loaded: &ContentProviderLoadedPackageInfo,
) -> Result<(), String> {
    encoder.u64(loaded.storage_generation)?;
    encoder.string(&loaded.base_code_path)?;
    encode_string_map(encoder, &loaded.split_code_paths)?;
    encoder.bool(loaded.shared_uid)?;
    encoder.string(&loaded.data_dir)?;
    encoder.string(&loaded.credential_protected_data_dir)?;
    encoder.string(&loaded.device_protected_data_dir)?;
    encoder.bool(loaded.default_to_device_protected_storage)?;
    encoder.bool(loaded.app_data_allowed)?;
    encoder.bool(loaded.app_data_paths_verified)?;
    encoder.bool(loaded.credential_encrypted_storage_unlocked)?;
    encoder.bool(loaded.credential_protected_data_prepared)?;
    encoder.bool(loaded.device_protected_data_prepared)
}

fn encode_process_seed(
    encoder: &mut DomainEncoder,
    process: &ContentProviderPublicationProcessSeed,
) -> Result<(), String> {
    encoder.string(&process.package_name)?;
    encoder.string(&process.process_name)?;
    encoder.u32(process.uid)?;
    encoder.u32(process.user_id)?;
    encoder.string(&process.runtime_path)?;
    encoder.i32(process.target_sdk_version)?;
    encoder.bool(process.persistent)?;
    encoder.bool(process.debuggable)?;
    encoder.bool(process.profileable_from_shell)?;
    encoder.bool(process.system_app)?;
    encoder.i32(process.gwp_asan_mode)?;
    encoder.i32(process.memtag_mode)?;
    encoder.i32(process.native_heap_zero_initialized)?;
    encode_string_slice(encoder, &process.denied_permissions)?;
    encoder.string(&process.se_info)
}

fn encode_permission_patterns(
    encoder: &mut DomainEncoder,
    patterns: &[ContentProviderPermissionPattern],
) -> Result<(), String> {
    encoder.count(patterns.len())?;
    for pattern in patterns {
        encoder.string(&pattern.pattern)?;
        encoder.i32(pattern.kind)?;
    }
    Ok(())
}

fn encode_path_permissions(
    encoder: &mut DomainEncoder,
    permissions: &[ContentProviderPublicationPathPermission],
) -> Result<(), String> {
    encoder.count(permissions.len())?;
    for permission in permissions {
        encoder.string(&permission.pattern)?;
        encoder.i32(permission.kind)?;
        encoder.optional_string(permission.read_permission.as_deref())?;
        encoder.optional_string(permission.write_permission.as_deref())?;
    }
    Ok(())
}

fn encode_meta_data(
    encoder: &mut DomainEncoder,
    values: &BTreeMap<String, ContentProviderMetaDataValue>,
) -> Result<(), String> {
    encoder.count(values.len())?;
    for (key, value) in values {
        encoder.string(key)?;
        match value {
            ContentProviderMetaDataValue::String(value) => {
                encoder.u32(0)?;
                encoder.string(value)?;
            }
            ContentProviderMetaDataValue::Boolean(value) => {
                encoder.u32(1)?;
                encoder.bool(*value)?;
            }
            ContentProviderMetaDataValue::Integer(value) => {
                encoder.u32(2)?;
                encoder.i32(*value)?;
            }
            ContentProviderMetaDataValue::FloatBits(value) => {
                encoder.u32(3)?;
                encoder.u32(*value)?;
            }
            ContentProviderMetaDataValue::Resource(value) => {
                encoder.u32(4)?;
                encoder.u32(*value)?;
            }
        }
    }
    Ok(())
}

fn encode_provider_attachment(
    context: &NativeContentProviderContext,
    info: &ContentProviderPublicationInfo,
) -> Result<Vec<u8>, String> {
    let storage = context.application_context.storage_snapshot()?;
    let mut encoder = DomainEncoder::new();
    encoder.string(&context.package_name)?;
    encoder.string(&context.process_name)?;
    encoder.u32(context.uid)?;
    encoder.u32(context.user_id)?;
    encoder.u64(context.package_generation)?;
    encoder.u64(context.resources_package_generation)?;
    encoder.optional_string(context.split_name.as_deref())?;
    encoder.optional_string(context.attribution_tag.as_deref())?;
    encoder.bool(context.direct_boot_aware)?;
    encode_application_storage(&mut encoder, &storage)?;

    encoder.u64(info.package_generation)?;
    encoder.string(&info.package_name)?;
    encoder.string(&info.class_name)?;
    encoder.string(&info.process_name)?;
    encoder.optional_string(info.split_name.as_deref())?;
    encode_string_slice(&mut encoder, &info.attribution_tags)?;
    encoder.string(&info.declared_raw_authority)?;
    encode_string_slice(&mut encoder, &info.declared_authority_segments)?;
    encoder.optional_string(info.registered_authority.as_deref())?;
    encode_string_slice(&mut encoder, &info.registered_authority_segments)?;
    encoder.i32(info.user_id)?;
    encoder.u32(info.uid)?;
    encoder.bool(info.installed)?;
    encoder.bool(info.hidden)?;
    encoder.bool(info.stopped)?;
    encoder.bool(info.instant_app)?;
    encoder.bool(info.suspended)?;
    encoder.bool(info.virtual_preload)?;
    encoder.bool(info.component_manifest_enabled)?;
    encoder.bool(info.component_effective_enabled)?;
    encoder.bool(info.application_manifest_enabled)?;
    encoder.bool(info.application_effective_enabled)?;
    encoder.bool(info.exported)?;
    encoder.bool(info.direct_boot_aware)?;
    encoder.bool(info.visible_to_instant_apps)?;
    encoder.optional_string(info.read_permission.as_deref())?;
    encoder.optional_string(info.write_permission.as_deref())?;
    encoder.bool(info.grant_uri_permissions)?;
    encoder.bool(info.force_uri_permissions)?;
    encode_permission_patterns(&mut encoder, &info.uri_permission_patterns)?;
    encode_path_permissions(&mut encoder, &info.path_permissions)?;
    encoder.bool(info.multiprocess)?;
    encoder.i32(info.init_order)?;
    encoder.u32(info.provider_flags)?;
    encoder.bool(info.single_user)?;
    encoder.bool(info.syncable)?;
    encoder.bool(info.system_app)?;
    encoder.bool(info.updated_system_app)?;
    encoder.bool(info.safe_mode_eligible)?;
    encoder.i32(info.target_sdk_version)?;
    encoder.u32(info.application_flags)?;
    encoder.u32(info.application_private_flags)?;
    encode_meta_data(&mut encoder, &info.provider_meta_data)?;
    encode_meta_data(&mut encoder, &info.application_meta_data)?;
    encoder.bool(info.loaded_package.is_some())?;
    if let Some(loaded) = &info.loaded_package {
        encode_loaded_package(&mut encoder, loaded)?;
    }
    encode_process_seed(&mut encoder, &info.process)?;
    Ok(encoder.finish())
}

fn encode_files_directory(facts: &ContextFilesDirectoryFacts) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.string(&facts.package_name)?;
    encoder.u32(facts.uid)?;
    encoder.u32(facts.user_id)?;
    encoder.u64(facts.package_generation)?;
    encode_storage_kind(&mut encoder, facts.storage_kind)?;
    encoder.bool(facts.storage_receipt.is_some())?;
    if let Some(receipt) = &facts.storage_receipt {
        encoder.u64(receipt.generation)?;
        encoder.bool(receipt.credential_encrypted_storage_unlocked)?;
        encoder.bool(receipt.app_data_prepared)?;
    }
    encode_path(&mut encoder, &facts.path)?;
    Ok(encoder.finish())
}

unsafe fn write_provider_host_response(
    response: *mut FfiDomainResponseV1,
    status: i32,
    payload: &[u8],
    error: &str,
) -> i32 {
    let response = match response.as_mut() {
        Some(response)
            if response.struct_size == std::mem::size_of::<FfiDomainResponseV1>() as u32
                && response.reserved == 0
                && response.payload_capacity <= DOMAIN_MAX_PAYLOAD_SIZE as u64
                && response.error_capacity <= 512
                && (response.payload_capacity == 0 || !response.payload.is_null())
                && (response.error_capacity == 0 || !response.error_buffer.is_null()) =>
        {
            response
        }
        _ => return PROVIDER_STATUS_ERROR,
    };
    response.payload_size = 0;
    response.handle_count = 0;
    response.error_size = 0;
    if payload.len() as u64 > response.payload_capacity
        || error.len() > response.error_capacity as usize
    {
        return PROVIDER_STATUS_ERROR;
    }
    if !payload.is_empty() {
        std::ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len());
    }
    if !error.is_empty() {
        std::ptr::copy_nonoverlapping(error.as_ptr(), response.error_buffer, error.len());
    }
    response.payload_size = payload.len() as u64;
    response.error_size = error.len() as u32;
    status
}

unsafe extern "C" fn provider_host_dispatch(
    instance: *mut c_void,
    request: *const FfiDomainRequestV1,
    response: *mut FfiDomainResponseV1,
) -> i32 {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let request = request
            .as_ref()
            .ok_or_else(|| "Provider host request is null".to_owned())?;
        if request.operation == PROVIDER_HOST_RESOLVE_XML_METADATA {
            provider_host_xml(instance, request)?;
            return Ok(Vec::new());
        }
        if request.operation == PROVIDER_HOST_ACTIVITY_LOW_RAM {
            if instance.is_null()
                || request.struct_size != std::mem::size_of::<FfiDomainRequestV1>() as u32
                || request.reserved != 0 || request.handle_count != 0
                || !request.handles.is_null() || request.payload_size != 0
                || !request.host_context.is_null() || request.host_dispatch.is_some() {
                return Err("Provider ActivityManager host request failed V1 validation".to_owned());
            }
            let context = &(*instance.cast::<ProviderContextBridge>()).context;
            let manager = context.activity_manager().map_err(|e| e.to_string())?;
            let mut encoder = DomainEncoder::new();
            // Original ActivityManager CachedServiceFetcher constructs a non-null instance;
            // any construction error stays an error, never the caller's null-manager fallback.
            encoder.bool(true)?;
            encoder.bool(manager.is_low_ram_device()?)?;
            return Ok(encoder.finish());
        }
        if instance.is_null()
            || request.struct_size != std::mem::size_of::<FfiDomainRequestV1>() as u32
            || request.reserved != 0
            || !matches!(request.operation, PROVIDER_HOST_GET_FILES_DIR | PROVIDER_HOST_GET_CACHE_DIR)
            || request.handle_count != 0
            || request.payload_size != 4
            || request.payload.is_null()
            || !request.handles.is_null()
            || request.host_dispatch.is_some()
        {
            return Err("Provider host request failed V1 validation".to_owned());
        }
        let sink = provider_result_receiver(request)?;
        let payload = std::slice::from_raw_parts(request.payload, 4);
        let kind = u32::from_le_bytes(payload.try_into().expect("four-byte payload"));
        let bridge = &*instance.cast::<ProviderContextBridge>();
        let context = match kind {
            0 => bridge.context.clone(),
            1 => bridge.context.create_credential_protected_storage_context(),
            2 => bridge.context.create_device_protected_storage_context(),
            _ => return Err("Provider requested an invalid Context storage kind".to_owned()),
        };
        if request.operation == PROVIDER_HOST_GET_CACHE_DIR {
            let mut encoder = DomainEncoder::new();
            let path = context.get_cache_dir().map_err(|failure|
                sink.failure(request.operation, failure))?;
            encode_path(&mut encoder, &path)?;
            Ok(encoder.finish())
        } else {
            let directory = context.get_files_dir().map_err(|failure|
                sink.failure(request.operation, failure))?;
            encode_files_directory(&directory)
        }
    }));
    match result {
        Ok(Ok(payload)) => write_provider_host_response(response, PROVIDER_STATUS_OK, &payload, ""),
        Ok(Err(error)) => {
            write_provider_host_response(response, PROVIDER_STATUS_ERROR, &[], &error)
        }
        Err(_) => write_provider_host_response(
            response,
            PROVIDER_STATUS_ERROR,
            &[],
            "Provider host callback panicked",
        ),
    }
}

// The callback transfers the original Resources parser handle, never a copied XML document or
// a pointer to Rust client state. ProviderInfo and both PM getter calls stay in their original order.
unsafe fn provider_host_xml(instance: *mut c_void, request: &FfiDomainRequestV1)
    -> Result<(), String> {
    if instance.is_null()
        || request.struct_size != std::mem::size_of::<FfiDomainRequestV1>() as u32
        || request.reserved != 0 || request.handle_count != 0 || !request.handles.is_null()
        || request.payload.is_null() || request.payload_size > DOMAIN_MAX_PAYLOAD_SIZE as u64
        || request.host_context.is_null() || request.host_dispatch.is_some() {
        return Err("Provider XML host request failed V1 validation".to_owned());
    }
    let sink = provider_result_receiver(request)?;
    let receive = sink.receive.ok_or_else(|| "Provider XML receiver is null".to_owned())?;
    let mut payload = DomainDecoder::new(std::slice::from_raw_parts(
        request.payload, request.payload_size as usize))?;
    let authority = payload.string()?;
    let metadata_key = payload.string()?;
    payload.finish()?;
    let context = &(*instance.cast::<ProviderContextBridge>()).context;
    let manager = context.package_manager().map_err(|e| sink.status(2, e))?
        .ok_or_else(|| "Provider Context PackageManager is null".to_owned())?;
    let Some(provider) = manager.resolve_content_provider(Some(&authority), 128)
        .map_err(|e| sink.status(3, e))? else {
        receive(sink.context, 0, std::ptr::null_mut());
        return Ok(());
    };
    // Argument evaluation of info.loadXmlMetaData(context.getPackageManager(), name) occurs
    // even when metadata is absent. Do not reuse the first getter result here.
    let manager = context.package_manager().map_err(|e| sink.status(4, e))?
        .ok_or_else(|| "Provider Context PackageManager is null".to_owned())?;
    use native_bundle_object_client::{ProjectedMetadataIntError, ProjectedMetadataScalar, Text};
    let scalar = match provider.metadata.iter().find(|entry| entry.name == metadata_key) {
        None => ProjectedMetadataScalar { present: false, kind: 0, bits: 0,
            text: Text { data: std::ptr::null(), length: 0 } },
        Some(entry) => ProjectedMetadataScalar { present: true, kind: entry.kind,
            bits: entry.bits, text: Text { data: entry.text.as_ptr(), length: entry.text.len() } },
    };
    // Package retains the metadata snapshot. BaseBundle alone performs the original boxed
    // type check, two warnings and default, without constructing another metadata map.
    let id = native_bundle_object_client::projected_metadata_get_int(&metadata_key, scalar)
        .map_err(|error| match error {
            ProjectedMetadataIntError::InvalidCarrier(status) =>
                format!("Provider metadata carrier is invalid: {status:?}"),
            ProjectedMetadataIntError::Log(failure) => sink.failure(5, failure),
        })? as u32;
    if id == 0 {
        receive(sink.context, 1, std::ptr::null_mut());
        return Ok(());
    }
    let parser = manager.xml_for_resolved_application(&provider.packageName, id,
        &provider.applicationResources).map_err(|e| sink.failure(5, e.into_callback_failure()))?;
    match parser {
        None => receive(sink.context, 1, std::ptr::null_mut()),
        Some(parser) => receive(sink.context, 2, parser.into_raw()),
    }
    Ok(())
}

fn encode_attribution(
    encoder: &mut DomainEncoder,
    attribution: &ContentAttribution,
) -> Result<(), String> {
    encoder.i32(attribution.calling_pid)?;
    encoder.u32(attribution.calling_uid)?;
    encoder.string(&attribution.calling_package)?;
    encoder.optional_string(attribution.attribution_tag.as_deref())
}

fn encode_content_value(encoder: &mut DomainEncoder, value: &ContentValue) -> Result<(), String> {
    match value {
        // SettingsProvider uses its typed INativeContentProvider Binder, not this
        // legacy byte-only image endpoint. Do not serialize a local owner pointer
        // or silently drop an ashmem descriptor into that byte stream.
        ContentValue::MemoryIntArray(_) => Err(
            "MemoryIntArray requires the typed ContentProvider transport".to_owned()),
        ContentValue::ParcelableList(_) => Err(
            "ParcelableList requires the typed ContentProvider transport".to_owned()),
        ContentValue::Parcelable(_) => Err(
            "Parcelable requires the typed ContentProvider transport".to_owned()),
        ContentValue::RemoteCallback(_) => Err(
            "RemoteCallback requires the typed ContentProvider transport".to_owned()),
        ContentValue::Binder(_) => Err(
            "IBinder requires the typed ContentProvider transport".to_owned()),
        ContentValue::Null => encoder.u32(0),
        ContentValue::String(value) => {
            encoder.u32(1)?;
            encoder.string(value)
        }
        ContentValue::Integer(value) => {
            encoder.u32(2)?;
            encoder.i64(*value)
        }
        ContentValue::Float(value) => {
            encoder.u32(3)?;
            encoder.u64(value.to_bits())
        }
        ContentValue::Boolean(value) => {
            encoder.u32(4)?;
            encoder.bool(*value)
        }
        ContentValue::Blob(value) => {
            encoder.u32(5)?;
            encoder.bytes(value)
        }
        ContentValue::IntArray(values) => {
            encoder.u32(11)?; encoder.count(values.len())?;
            for value in values { encoder.u32(*value as u32)?; }
            Ok(())
        }
        ContentValue::StringArray(values) => {
            encoder.u32(6)?;
            encoder.count(values.len())?;
            for value in values {
                encoder.bool(value.is_some())?;
                if let Some(units) = value {
                    encoder.bytes(&units.iter().flat_map(|unit| unit.to_le_bytes()).collect::<Vec<_>>())?;
                }
            }
            Ok(())
        }
    }
}

fn encode_content_values(
    encoder: &mut DomainEncoder,
    values: &ContentValues,
) -> Result<(), String> {
    encoder.count(values.len())?;
    for (key, value) in values {
        encoder.string(key)?;
        encode_content_value(encoder, value)?;
    }
    Ok(())
}

fn encode_arguments(
    encoder: &mut DomainEncoder,
    arguments: Option<&ContentArguments>,
) -> Result<(), String> {
    encoder.bool(arguments.is_some())?;
    if let Some(arguments) = arguments {
        encode_content_values(encoder, &arguments.0)?;
    }
    Ok(())
}

fn decode_content_value(decoder: &mut DomainDecoder<'_>) -> Result<ContentValue, String> {
    match decoder.u32()? {
        0 => Ok(ContentValue::Null),
        1 => Ok(ContentValue::String(decoder.string()?)),
        2 => Ok(ContentValue::Integer(decoder.i64()?)),
        3 => Ok(ContentValue::Float(f64::from_bits(decoder.u64()?))),
        4 => Ok(ContentValue::Boolean(decoder.bool()?)),
        5 => Ok(ContentValue::Blob(decoder.bytes()?)),
        6 => {
            let mut values = Vec::new();
            for _ in 0..decoder.count()? {
                values.push(if decoder.bool()? {
                    let bytes = decoder.bytes()?;
                    if bytes.len() % 2 != 0 {
                        return Err("Native ContentProvider returned odd UTF-16 byte length".into());
                    }
                    Some(bytes.chunks_exact(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect())
                } else { None });
            }
            Ok(ContentValue::StringArray(values))
        }
        11 => {
            let mut values = Vec::new();
            for _ in 0..decoder.count()? { values.push(decoder.u32()? as i32); }
            Ok(ContentValue::IntArray(values))
        }
        value => Err(format!(
            "Native ContentProvider returned unknown value tag {value}"
        )),
    }
}

fn decode_content_values(decoder: &mut DomainDecoder<'_>) -> Result<ContentValues, String> {
    let mut values = BTreeMap::new();
    for _ in 0..decoder.count()? {
        let key = decoder.string()?;
        if values.insert(key, decode_content_value(decoder)?).is_some() {
            return Err("Native ContentProvider returned duplicate value keys".to_owned());
        }
    }
    Ok(values)
}

fn decode_arguments(decoder: &mut DomainDecoder<'_>) -> Result<Option<ContentArguments>, String> {
    if decoder.bool()? {
        Ok(Some(ContentArguments(decode_content_values(decoder)?)))
    } else {
        Ok(None)
    }
}

fn decode_content_error(payload: &[u8]) -> Result<ContentError, String> {
    let mut decoder = DomainDecoder::new(payload)?;
    let error = match decoder.u32()? {
        0 => ContentError::InvalidUri(decoder.string()?),
        1 => ContentError::InvalidAttribution,
        2 => ContentError::InvalidUser(decoder.i32()?),
        3 => ContentError::ProviderNotFound {
            authority: decoder.string()?,
            user_id: decoder.i32()?,
        },
        4 => ContentError::ProviderNotReady {
            authority: decoder.string()?,
            user_id: decoder.i32()?,
        },
        5 => ContentError::ProviderDead,
        6 => ContentError::PermissionDenied(decoder.string()?),
        7 => ContentError::Operation(decoder.string()?),
        value => {
            return Err(format!(
                "Native ContentProvider returned unknown error tag {value}"
            ))
        }
    };
    decoder.finish()?;
    Ok(error)
}

fn provider_result(
    result: super::native_image::DomainCallResult,
) -> Result<(Vec<u8>, Vec<i32>), ContentError> {
    match result.status {
        PROVIDER_STATUS_OK => Ok((result.payload, result.handles)),
        PROVIDER_STATUS_CONTENT_ERROR => match decode_content_error(&result.payload) {
            Ok(error) if result.error.is_empty() => Err(error),
            Ok(_) => Err(ContentError::Operation(
                "Native ContentProvider mixed structured and text errors".to_owned(),
            )),
            Err(error) => Err(ContentError::Operation(error)),
        },
        PROVIDER_STATUS_ERROR if result.payload.is_empty() => {
            Err(ContentError::Operation(if result.error.is_empty() {
                "Native ContentProvider operation failed".to_owned()
            } else {
                result.error
            }))
        }
        PROVIDER_STATUS_ERROR => Err(ContentError::Operation(
            "Native ContentProvider mixed error payload forms".to_owned(),
        )),
        status => Err(ContentError::Operation(format!(
            "Native ContentProvider returned unknown status {status}"
        ))),
    }
}

fn close_unexpected_handles(handles: Vec<i32>) {
    for fd in handles {
        if fd >= 0 {
            drop(unsafe { OwnedFd::from_raw_fd(fd) });
        }
    }
}

fn provider_payload_only(
    result: super::native_image::DomainCallResult,
) -> Result<Vec<u8>, ContentError> {
    let (payload, handles) = provider_result(result)?;
    if !handles.is_empty() {
        close_unexpected_handles(handles);
        return Err(ContentError::Operation(
            "Native ContentProvider returned unexpected descriptors".to_owned(),
        ));
    }
    Ok(payload)
}

struct NativeImageContentProviderEndpoint {
    owner: Arc<ProviderImageOwner>,
}

fn provider_protocol_failure(detail: &'static str) -> CursorFailure {
    CursorFailure::original(native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData, detail)))
}
struct ProviderTextResult {
    received: bool,
    value: Option<Vec<u16>>,
    failure: Option<CursorFailure>,
}
impl ProviderTextResult {
    fn new() -> Self { Self { received: false, value: None, failure: None } }
    // The result is synchronously borrowed. No APP callback or byte pointer escapes.
    // API: M:android.content.ContentProvider#getType(android.net.Uri)
    unsafe extern "C" fn receive(output: *mut c_void, text: native_database_cursor_abi::Text) {
        let output = &mut *output.cast::<Self>();
        if output.received {
            output.failure = Some(provider_protocol_failure("Provider String result was emitted twice"));
            return;
        }
        output.received = true;
        output.value = if text.data.is_null() { None } else {
            Some(std::slice::from_raw_parts(text.data, text.length).to_vec())
        };
    }
    fn finish(self) -> Result<Option<Vec<u16>>, CursorFailure> {
        if let Some(failure) = self.failure { return Err(failure); }
        if !self.received { return Err(provider_protocol_failure("Provider String result was not emitted")); }
        Ok(self.value)
    }
}
struct ProviderUriResult {
    received: bool,
    value: Option<native_uri_abi::UriReference>,
    failure: Option<CursorFailure>,
}
impl ProviderUriResult {
    fn new() -> Self { Self { received: false, value: None, failure: None } }
    // Retain the issuer-owned original Uri, including its class and allocation.
    // A local insert returning its argument does not allocate/parse another Uri.
    unsafe extern "C" fn receive(output: *mut c_void, uri: *const native_uri_abi::UriReference) {
        let output = &mut *output.cast::<Self>();
        if output.received {
            output.failure = Some(provider_protocol_failure("Provider Uri result was emitted twice"));
            return;
        }
        output.received = true;
        output.value = uri.as_ref().cloned();
    }
    fn finish(self) -> Result<Option<native_uri_abi::UriReference>, CursorFailure> {
        if let Some(failure) = self.failure { return Err(failure); }
        if !self.received { return Err(provider_protocol_failure("Provider Uri result was not emitted")); }
        Ok(self.value)
    }
}
struct ProviderCursorResult {
    received: bool,
    value: Option<Arc<dyn CrossProcessCursor>>,
    failure: Option<CursorFailure>,
    generation: Option<u64>,
}
impl ProviderCursorResult {
    // A local Provider returns its actual Framework Cursor. Only the remote Binder
    // adaptor constructs BulkCursor machinery; no local rows/window copy is admitted.
    unsafe extern "C" fn receive(output: *mut c_void,
        reference: *const native_database_cursor_abi::CursorReference, generation: *const u64) {
        let output = &mut *output.cast::<Self>();
        if output.received {
            output.failure = Some(provider_protocol_failure("Provider Cursor result was emitted twice"));
            return;
        }
        output.received = true;
        output.generation = generation.as_ref().copied();
        if let Some(reference) = reference.as_ref() {
            match crate::native_database_cursor::from_sdk_reference(*reference) {
                Ok(cursor) => output.value = Some(cursor),
                Err(failure) => output.failure = Some(failure),
            }
        }
    }
    fn finish(self) -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
        if let Some(failure) = self.failure { return Err(failure); }
        if !self.received { return Err(provider_protocol_failure("Provider Cursor result was not emitted")); }
        Ok(self.value)
    }
}
fn provider_attribution(attribution: &ContentAttribution) -> provider_image::Attribution {
    let tag = attribution.attribution_tag.as_deref();
    provider_image::Attribution { pid: attribution.calling_pid, uid: attribution.calling_uid,
        package: provider_image::Bytes { data: attribution.calling_package.as_ptr(),
            len: attribution.calling_package.len() },
        tag: provider_image::Bytes { data: tag.map_or(std::ptr::null(), str::as_ptr),
            len: tag.map_or(0, str::len) }, has_tag: tag.is_some() }
}
fn provider_uri(uri: &native_uri_abi::UriReference) -> *const native_uri_abi::UriReference {
    uri
}
fn provider_text(text: Option<&[u16]>) -> native_content_resolver_abi::Utf16String {
    native_content_resolver_abi::Utf16String { data: text.map_or(std::ptr::null(), <[u16]>::as_ptr),
        len: text.map_or(0, <[u16]>::len), is_null: text.is_none() }
}
fn provider_texts(texts: Option<&[Option<Vec<u16>>]>)
    -> Vec<native_content_resolver_abi::Utf16String> {
    texts.unwrap_or_default().iter().map(|text| provider_text(text.as_deref())).collect()
}

struct NativeImageContentFileDescriptor(OwnedFd);

impl ContentFileDescriptor for NativeImageContentFileDescriptor {
    fn raw_fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
}

fn provider_remote_rethrow(error: CursorFailure) -> CursorFailure {
    if !error.is_remote() { return error; }
    let Some(cause) = native_throwable_sdk::retained_cause(&error.original) else { return error; };
    // Original RemoteException.rethrowAsRuntimeException(), not the SystemServer
    // DeadSystem conversion. The caused Throwable owns the retained producer lease.
    CursorFailure::original(native_throwable_sdk::runtime_exception_cause(cause))
}
struct ProviderCallResult {
    received: bool,
    value: Result<Option<ContentCallResult>, CursorFailure>,
}
impl ProviderCallResult {
    unsafe extern "C" fn receive(context: *mut c_void, result: *const provider_image::CallResult) {
        let output = &mut *context.cast::<Self>();
        if output.received {
            output.value = Err(provider_protocol_failure("Provider call returned more than one Bundle"));
            return;
        }
        output.received = true;
        output.value = (|| {
            let Some(result) = result.as_ref() else { return Ok(None); };
            let values = provider_image::arguments(result.values, result.values_len, result.has_values)
                .map_err(provider_protocol_failure)?;
            Ok(Some(ContentCallResult { values, generation: result.generation }))
        })();
    }
    fn finish(self) -> Result<Option<ContentCallResult>, CursorFailure> {
        if !self.received { return Err(provider_protocol_failure("Provider call omitted its nullable Bundle")); }
        self.value
    }
}
impl NativeImageContentProviderEndpoint {
    fn legacy_transport_call<T>(&self, method: &str, write: bool, attribution: &ContentAttribution,
        uri: &ContentUri, denied: impl FnOnce(&native_uri_abi::UriReference) -> Result<T, CursorFailure>,
        body: impl FnOnce(&ContentUri) -> Result<T, ContentError>)
        -> Result<T, ContentError> {
        let reference = crate::native_uri::sdk_reference(Arc::new(crate::native_uri::Uri::parse(
            &uri.encoded().to_utf16_vec())));
        self.transport_call(method, write, attribution, &reference, denied, |reference| {
            let actual = unsafe { crate::native_uri::retain_reference(reference) };
            let spelling = String::from_utf16(&actual.spelling()).map_err(|error|
                CursorFailure::original(native_handler_runtime::CallbackFailure::new(error)))?;
            let uri = ContentUri::parse(spelling).map_err(|error|
                CursorFailure::original(error.into_callback_failure()))?;
            body(&uri).map_err(|error| CursorFailure::original(error.into_callback_failure()))
        }).map_err(|error| ContentError::Original(error.original))
    }
    fn query_receipt(&self, attribution: &ContentAttribution,
        query: &crate::native_content_runtime::ContentCursorQuery)
        -> Result<(Option<Arc<dyn CrossProcessCursor>>, Option<u64>), CursorFailure> {
        let base = self.owner.superclass()?;
        let uri = base.incoming_uri(&query.uri).map_err(CursorFailure::original)?;
        let permission = base.enforce_access(false, attribution, &uri,
            || self.cursor_provider_name().map_err(|error| error.original))
            .map_err(CursorFailure::original)?;
        if permission != 0 {
            if let Some(projection) = &query.projection {
                return crate::native_database_cursor::new_matrix_cursor(Some(projection.clone()), 0)
                    .map(|cursor| (Some(cursor), None));
            }
            let (cursor, _) = base.with_call_no_trace(attribution, || {
                base.require_logging_paired().map_err(CursorFailure::original)?;
                self.query_body(attribution, query, &uri).map_err(provider_remote_rethrow)
            })?;
            let Some(cursor) = cursor else { return Ok((None, None)); };
            // Original gets the real body cursor's columns after restoring TLS,
            // and does not explicitly call close on this discarded cursor.
            let columns = cursor.columns()?;
            return crate::native_database_cursor::new_matrix_cursor(Some(columns), 0)
                .map(|cursor| (Some(cursor), None));
        }
        let value = unsafe { crate::native_uri::retain_reference(&uri) };
        let authority = value.authority().map_err(CursorFailure::original)?;
        base.with_call("query: ", authority.as_deref(), attribution, || {
            base.require_logging_paired().map_err(CursorFailure::original)?;
            self.query_body(attribution, query, &uri).map_err(provider_remote_rethrow)
        })
    }
    fn query_body(&self, attribution: &ContentAttribution,
        query: &crate::native_content_runtime::ContentCursorQuery, uri: &native_uri_abi::UriReference)
        -> Result<(Option<Arc<dyn CrossProcessCursor>>, Option<u64>), CursorFailure> {
            let typed = self.owner.typed()?;
            let projection = provider_texts(query.projection.as_deref());
            let arguments = provider_texts(query.selection_args.as_deref());
            let input = provider_image::CursorQuery { uri: provider_uri(uri),
                projection: projection.as_ptr(), projection_len: projection.len(),
                has_projection: query.projection.is_some(), selection: provider_text(query.selection.as_deref()),
                selection_args: arguments.as_ptr(), selection_args_len: arguments.len(),
                has_selection_args: query.selection_args.is_some(), sort_order: provider_text(query.sort_order.as_deref()) };
            let attribution = provider_attribution(attribution);
            let mut output = ProviderCursorResult { received: false, value: None, failure: None, generation: None };
            self.owner.checked(unsafe { (typed.query)(self.owner.component.instance(), &attribution, &input,
                (&mut output as *mut ProviderCursorResult).cast(), ProviderCursorResult::receive) })?;
            let generation = output.generation;
            Ok((output.finish()?, generation))
    }
    fn transport_call<T>(&self, method: &str, write: bool, attribution: &ContentAttribution,
        uri: &native_uri_abi::UriReference,
        denied: impl FnOnce(&native_uri_abi::UriReference) -> Result<T, CursorFailure>,
        body: impl FnOnce(&native_uri_abi::UriReference) -> Result<T, CursorFailure>)
        -> Result<T, CursorFailure> {
        let base = self.owner.superclass()?;
        let uri = base.incoming_uri(uri).map_err(CursorFailure::original)?;
        if base.enforce_access(write, attribution, &uri,
            || self.cursor_provider_name().map_err(|error| error.original))
            .map_err(CursorFailure::original)? != 0 {
            return denied(&uri);
        }
        let owner = unsafe { crate::native_uri::retain_reference(&uri) };
        let authority = owner.authority().map_err(CursorFailure::original)?;
        base.with_call(method, authority.as_deref(), attribution, || {
            base.require_logging_paired().map_err(CursorFailure::original)?;
            body(&uri).map_err(provider_remote_rethrow)
        })
    }
    fn call(&self, operation: u32, payload: Vec<u8>) -> Result<Vec<u8>, ContentError> {
        let result = self
            .owner
            .call(operation, &payload)
            .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
        provider_payload_only(result)
    }
}

impl ContentProviderEndpoint for NativeImageContentProviderEndpoint {
    fn query_cursor(&self, attribution: &ContentAttribution,
        query: &crate::native_content_runtime::ContentCursorQuery)
        -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
        self.query_receipt(attribution, query).map(|(cursor, _)| cursor)
    }
    fn cursor_provider_name(&self) -> Result<Vec<u16>, CursorFailure> {
        let typed = self.owner.typed()?;
        let mut output = ProviderTextResult::new();
        self.owner.checked(unsafe { (typed.provider_name)(self.owner.component.instance(),
            (&mut output as *mut ProviderTextResult).cast(), ProviderTextResult::receive) })?;
        output.finish()?.ok_or_else(|| CursorFailure::original(native_throwable_sdk::null_pointer_failure()))
    }
    fn get_type_utf16(&self, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference)
        -> Result<Option<Vec<u16>>, CursorFailure> {
        let base = self.owner.superclass()?;
        let uri = base.incoming_uri(uri).map_err(CursorFailure::original)?;
        let original_uri = unsafe { crate::native_uri::retain_reference(&uri) };
        let authority = original_uri.authority().map_err(CursorFailure::original)?;
        base.with_call("getType: ", authority.as_deref(), attribution, || {
            if !base.may_get_type(attribution, &uri,
                || self.cursor_provider_name().map_err(|error| error.original))
                .map_err(CursorFailure::original)? {
                // These actual concrete classes inherit ContentProvider.getTypeAnonymous,
                // whose original body returns null. It is not an absent Provider/query.
                return base.cleared_call(|| Ok(None));
            }
            let body = || {
                let typed = self.owner.typed()?;
                base.require_logging_paired().map_err(CursorFailure::original)?;
                let attribution = provider_attribution(attribution);
                let mut output = ProviderTextResult::new();
                self.owner.checked(unsafe { (typed.get_type)(self.owner.component.instance(), &attribution,
                    provider_uri(&uri), (&mut output as *mut ProviderTextResult).cast(), ProviderTextResult::receive) })?;
                output.finish()
            };
            let result = if base.any_type_permission(attribution).map_err(CursorFailure::original)? {
                base.cleared_call(body)
            } else { body() }.map_err(provider_remote_rethrow)?;
            if result.is_some() { base.type_logging(authority.as_deref()).map_err(CursorFailure::original)?; }
            Ok(result)
        })
    }
    fn get_type_anonymous(&self, uri: &native_uri_abi::UriReference)
        -> Result<Option<Vec<u16>>, CursorFailure> {
        self.owner.superclass()?.incoming_uri(uri).map_err(CursorFailure::original)?;
        // The current Native image providers inherit ContentProvider.getTypeAnonymous.
        Ok(None)
    }
    fn insert_values(&self, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference,
        values: Option<Arc<crate::native_content_values::ContentValues>>)
        -> Result<Option<native_uri_abi::UriReference>, CursorFailure> {
        self.transport_call("insert: ", true, attribution, uri, |uri| {
            let base = self.owner.superclass()?;
            base.with_call_no_trace(attribution, || {
                // The selected concrete providers inherit rejectInsert's appendPath("0").
                let value = unsafe { crate::native_uri::retain_reference(uri) };
                Ok(Some(crate::native_uri::sdk_reference(Arc::new(value.with_appended_path(Some(&[48]))))))
            })
        }, |uri| {
            let typed = self.owner.typed()?;
            let attribution = provider_attribution(attribution);
            let values = values.map(crate::native_content_values::reference);
            let mut output = ProviderUriResult::new();
            let failure = unsafe { (typed.insert)(self.owner.component.instance(), &attribution, provider_uri(uri),
                values.as_ref().map_or(std::ptr::null(), |values| values),
                (&mut output as *mut ProviderUriResult).cast(), ProviderUriResult::receive) };
            // Retire this borrowed capability wrapper only after APP's body returns.
            if let Some(values) = values { unsafe { (values.release)(values.data); } }
            self.owner.checked(failure)?;
            output.finish()
        })
    }
    fn delete_selection(&self, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference,
        selection: Option<&[u16]>, arguments: Option<&[Option<Vec<u16>>]>) -> Result<i32, CursorFailure> {
        self.transport_call("delete: ", true, attribution, uri, |_| Ok(0), |uri| {
            let typed = self.owner.typed()?;
            let attribution = provider_attribution(attribution);
            let texts = provider_texts(arguments);
            let input = provider_image::Delete { uri: provider_uri(uri), selection: provider_text(selection),
                selection_args: texts.as_ptr(), selection_args_len: texts.len(), has_selection_args: arguments.is_some() };
            let mut output = 0;
            self.owner.checked(unsafe { (typed.delete)(self.owner.component.instance(), &attribution, &input, &mut output) })?;
            Ok(output)
        })
    }

    fn endpoint_id(&self) -> u64 {
        self.call(PROVIDER_ENDPOINT_ID, Vec::new())
            .and_then(|payload| {
                let mut decoder = DomainDecoder::new(&payload).map_err(ContentError::Operation)?;
                let id = decoder.u64().map_err(ContentError::Operation)?;
                decoder.finish().map_err(ContentError::Operation)?;
                Ok(id)
            })
            .unwrap_or(0)
    }

    fn is_alive(&self) -> bool {
        self.call(PROVIDER_IS_ALIVE, Vec::new())
            .and_then(|payload| {
                let mut decoder = DomainDecoder::new(&payload).map_err(ContentError::Operation)?;
                let alive = decoder.bool().map_err(ContentError::Operation)?;
                decoder.finish().map_err(ContentError::Operation)?;
                Ok(alive)
            })
            .unwrap_or(false)
    }

    fn query(
        &self,
        attribution: &ContentAttribution,
        query: &ContentQuery,
    ) -> Result<Option<ContentQueryResult>, ContentError> {
        if self.owner.typed.is_some() {
            let input = (|| {
                let uri = crate::native_uri::sdk_reference(Arc::new(crate::native_uri::Uri::parse(
                    &query.uri.encoded().to_utf16_vec())));
                let args = query.arguments.as_ref().map(|args| &args.0);
                let text = |key: &str| -> Result<Option<Vec<u16>>, ContentError> {
                    match args.and_then(|args| args.get(key)) {
                        None | Some(ContentValue::Null) => Ok(None),
                        Some(ContentValue::String(value)) => Ok(Some(value.to_utf16_vec())),
                        _ => Err(ContentError::Operation("wrong SQL String argument type".to_owned())),
                    }
                };
                let selection_args = match args.and_then(|args| args.get("android:query-arg-sql-selection-args")) {
                    None | Some(ContentValue::Null) => None,
                    Some(ContentValue::StringArray(value)) => Some(value.clone()),
                    _ => return Err(ContentError::Operation("wrong SQL String[] argument type".to_owned())),
                };
                Ok(crate::native_content_runtime::ContentCursorQuery { uri,
                    projection: query.projection.as_ref().map(|columns| columns.iter()
                        .map(|column| Some(column.to_utf16_vec())).collect()),
                    selection: text("android:query-arg-sql-selection")?, selection_args,
                    sort_order: text("android:query-arg-sql-sort-order")? })
            })()?;
            let (cursor, generation) = self.query_receipt(attribution, &input)
                .map_err(|error| ContentError::Original(error.original))?;
            let Some(cursor) = cursor else { return Ok(None); };
            let result = (|| {
                let generation = generation.ok_or_else(|| ContentError::Operation(
                    "Settings query omitted its original owner snapshot".to_owned()))?;
                let columns = cursor.columns().map_err(|error| ContentError::Original(error.original))?
                    .into_iter().map(|column| column.ok_or_else(|| ContentError::Operation(
                        "null owner-typed Settings column".to_owned())).and_then(|column|
                        String::from_utf16(&column).map_err(|error| ContentError::Operation(error.to_string()))))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut rows = Vec::new();
                while cursor.move_to(cursor.position().wrapping_add(1))
                    .map_err(|error| ContentError::Original(error.original))? {
                    let mut row = Vec::new();
                    for column in 0..columns.len() {
                        let value = cursor.string(column as i32).map_err(|error| ContentError::Original(error.original))?;
                        row.push(value.map(|value| String::from_utf16(&value))
                            .transpose().map_err(|error| ContentError::Operation(error.to_string()))?
                            .map_or(ContentValue::Null, ContentValue::String));
                    }
                    rows.push(row);
                }
                Ok(Some(ContentQueryResult { columns, rows, generation }))
            })();
            let close = cursor.close().map_err(|error| ContentError::Original(error.original));
            return match result { Err(error) => Err(error), Ok(value) => { close?; Ok(value) } };
        }
        let mut encoder = DomainEncoder::new();
        encode_attribution(&mut encoder, attribution).map_err(ContentError::Operation)?;
        encoder
            .string(query.uri.encoded())
            .map_err(ContentError::Operation)?;
        encoder
            .bool(query.projection.is_some())
            .map_err(ContentError::Operation)?;
        if let Some(projection) = &query.projection {
            encode_string_slice(&mut encoder, projection).map_err(ContentError::Operation)?;
        }
        encode_arguments(&mut encoder, query.arguments.as_ref())
            .map_err(ContentError::Operation)?;
        let payload = self.call(PROVIDER_QUERY, encoder.finish())?;
        let mut decoder = DomainDecoder::new(&payload).map_err(ContentError::Operation)?;
        let result = if decoder.bool().map_err(ContentError::Operation)? {
            let mut columns = Vec::new();
            for _ in 0..decoder.count().map_err(ContentError::Operation)? {
                columns.push(decoder.string().map_err(ContentError::Operation)?);
            }
            let mut rows = Vec::new();
            for _ in 0..decoder.count().map_err(ContentError::Operation)? {
                let mut row = Vec::new();
                for _ in 0..decoder.count().map_err(ContentError::Operation)? {
                    row.push(decode_content_value(&mut decoder).map_err(ContentError::Operation)?);
                }
                rows.push(row);
            }
            Some(ContentQueryResult {
                columns,
                rows,
                generation: decoder.u64().map_err(ContentError::Operation)?,
            })
        } else {
            None
        };
        decoder.finish().map_err(ContentError::Operation)?;
        Ok(result)
    }

    fn call(
        &self,
        attribution: &ContentAttribution,
        call: &ContentCall,
    ) -> Result<Option<ContentCallResult>, ContentError> {
        if let Some(typed) = self.owner.typed {
            let result = (|| {
                let base = self.owner.superclass()?;
                let authority: Vec<u16> = call.authority.to_utf16_vec();
                base.validate_authority(&authority).map_err(CursorFailure::original)?;
                // The existing owner-typed Bundle is already decoded. It has no lazy
                // Parcel payload to unparcel; its values/reference leases are preserved.
                base.with_call("call: ", Some(&authority), attribution, || {
                    base.require_logging_paired().map_err(CursorFailure::original)?;
                    let extras = provider_image::BundleView::new(call.extras.as_ref());
                    let (values, values_len, has_values) = extras.entries();
                    let input = provider_image::Call {
                        authority: provider_image::bytes(call.authority.as_bytes()),
                        method: provider_image::bytes(call.method.as_bytes()),
                        argument: provider_image::bytes(call.argument.as_deref().unwrap_or("").as_bytes()),
                        has_argument: call.argument.is_some(), extras: values, extras_len: values_len,
                        has_extras: has_values,
                    };
                    let attribution = provider_attribution(attribution);
                    let mut output = ProviderCallResult { received: false, value: Ok(None) };
                    self.owner.checked(unsafe { (typed.call)(self.owner.component.instance(),
                        &attribution, &input, (&mut output as *mut ProviderCallResult).cast(),
                        ProviderCallResult::receive) }).map_err(provider_remote_rethrow)?;
                    output.finish()
                })
            })();
            return result.map_err(|error| ContentError::Original(error.original));
        }
        let mut encoder = DomainEncoder::new();
        encode_attribution(&mut encoder, attribution).map_err(ContentError::Operation)?;
        encoder.string(&call.authority).map_err(ContentError::Operation)?;
        encoder.string(&call.method).map_err(ContentError::Operation)?;
        encoder.optional_string(call.argument.as_deref()).map_err(ContentError::Operation)?;
        encode_arguments(&mut encoder, call.extras.as_ref()).map_err(ContentError::Operation)?;
        let payload = NativeImageContentProviderEndpoint::call(self, PROVIDER_CALL, encoder.finish())?;
        let mut decoder = DomainDecoder::new(&payload).map_err(ContentError::Operation)?;
        let result = if decoder.bool().map_err(ContentError::Operation)? {
            Some(ContentCallResult { values: decode_arguments(&mut decoder).map_err(ContentError::Operation)?,
                generation: decoder.u64().map_err(ContentError::Operation)? })
        } else { None };
        decoder.finish().map_err(ContentError::Operation)?;
        Ok(result)
    }

    fn mutate(
        &self,
        attribution: &ContentAttribution,
        mutation: &ContentMutation,
    ) -> Result<ContentMutationResult, ContentError> {
        self.legacy_transport_call(match mutation.kind { MutationKind::Insert => "insert: ",
            MutationKind::Update => "update: ", MutationKind::Delete => "delete: " },
            true, attribution, &mutation.uri, |uri| {
                let inserted_uri = if matches!(mutation.kind, MutationKind::Insert) {
                    let base = self.owner.superclass()?;
                    base.with_call_no_trace(attribution, || {
                        let value = unsafe { crate::native_uri::retain_reference(uri) };
                        let value = value.with_appended_path(Some(&[48]));
                        String::from_utf16(&value.spelling())
                            .map_err(|error| CursorFailure::original(native_handler_runtime::CallbackFailure::new(error)))
                            .and_then(|value| ContentUri::parse(value).map_err(|error|
                                CursorFailure::original(error.into_callback_failure())))
                    }).map(Some)?
                } else { None };
                // No APP body ran: the legacy envelope has no generation receipt.
                // Zero is that existing absent-receipt sentinel, not a DB revision.
                Ok(ContentMutationResult { affected_rows: 0, inserted_uri, generation: 0 })
            }, |uri| {
        let mut encoder = DomainEncoder::new();
        encode_attribution(&mut encoder, attribution).map_err(ContentError::Operation)?;
        encoder
            .u32(match mutation.kind {
                MutationKind::Insert => 0,
                MutationKind::Update => 1,
                MutationKind::Delete => 2,
            })
            .map_err(ContentError::Operation)?;
        encoder
            .string(uri.encoded())
            .map_err(ContentError::Operation)?;
        encode_content_values(&mut encoder, &mutation.values).map_err(ContentError::Operation)?;
        encode_arguments(&mut encoder, mutation.arguments.as_ref())
            .map_err(ContentError::Operation)?;
        let payload = self.call(PROVIDER_MUTATE, encoder.finish())?;
        let mut decoder = DomainDecoder::new(&payload).map_err(ContentError::Operation)?;
        let affected_rows = decoder.i32().map_err(ContentError::Operation)?;
        let inserted_uri = decoder
            .optional_string()
            .map_err(ContentError::Operation)?
            .map(ContentUri::parse)
            .transpose()?;
        let generation = decoder.u64().map_err(ContentError::Operation)?;
        decoder.finish().map_err(ContentError::Operation)?;
        Ok(ContentMutationResult {
            affected_rows,
            inserted_uri,
            generation,
        })
        })
    }

    fn open_file(
        &self,
        attribution: &ContentAttribution,
        uri: &ContentUri,
        mode: &str,
    ) -> Result<Option<Box<dyn ContentFileDescriptor>>, ContentError> {
        self.legacy_transport_call("openFile: ", mode.contains('w'), attribution, uri,
            |_| Err(provider_protocol_failure("ContentProvider soft-denied openFile is not paired")), |uri| {
        let mut encoder = DomainEncoder::new();
        encode_attribution(&mut encoder, attribution).map_err(ContentError::Operation)?;
        encoder
            .string(uri.encoded())
            .map_err(ContentError::Operation)?;
        encoder.string(mode).map_err(ContentError::Operation)?;
        let result = self
            .owner
            .call(PROVIDER_OPEN_FILE, &encoder.finish())
            .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
        let (payload, mut handles) = provider_result(result)?;
        if matches!(self.owner.component, ProviderComponent::System { .. })
            && payload.is_empty() && handles.is_empty() {
            return Ok(None);
        }
        if !payload.is_empty() || handles.len() != 1 || handles[0] < 0 {
            close_unexpected_handles(handles);
            return Err(ContentError::Operation(
                "Native ContentProvider open_file returned an invalid descriptor response"
                    .to_owned(),
            ));
        }
        let fd = handles.remove(0);
        Ok(Some(Box::new(NativeImageContentFileDescriptor(unsafe {
            OwnedFd::from_raw_fd(fd)
        })) as Box<dyn ContentFileDescriptor>))
        })
    }
}

/// `LoadedApk#getAppFactory().instantiateProvider` projection for the Native runtime.
///
/// The adapter contains no process factory and no cache. Every call resolves the exact package
/// generation in ActivityThread's registry, clones that entry's one image handle, releases the
/// registry lock, and only then invokes the image constructor.
pub(crate) struct ActivityThreadNativeImageContentProviderFactory {
    registry: Arc<LoadedPackageRegistry>,
    crash_sink: Option<Arc<dyn NativeImageUncaughtCrashSink>>,
}

impl ActivityThreadNativeImageContentProviderFactory {
    pub fn new(
        registry: Arc<LoadedPackageRegistry>,
        crash_sink: Option<Arc<dyn NativeImageUncaughtCrashSink>>,
    ) -> Self {
        Self {
            registry,
            crash_sink,
        }
    }
}

impl NativeContentProviderComponentFactory for ActivityThreadNativeImageContentProviderFactory {
    fn instantiate_content_provider(
        &self,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<Box<dyn NativeContentProvider>, ActivityThreadStartupError> {
        let storage = context.application_context.storage_snapshot()?;
        let user_id = u32::try_from(info.user_id)
            .map_err(|_| "ContentProvider image lookup user is negative".to_owned())?;
        if context.package_name != info.package_name
            || context.user_id != user_id
            || context.uid != info.uid
            || context.package_generation != info.package_generation
            || context.split_name != info.split_name
            || storage.package_name != info.package_name
            || storage.user_id != user_id
            || storage.uid != info.uid
            || storage.package_generation != info.package_generation
        {
            return Err(
                "ContentProvider image lookup does not match its attachment context".to_owned().into(),
            );
        }
        let loaded = self
            .registry
            .component_package(
                &info.package_name,
                user_id,
                LoadedPackageIdentity {
                    package_generation: info.package_generation,
                    storage_generation: Some(storage.storage_generation),
                    uid: info.uid,
                },
            )
            .map_err(|error| format!("ContentProvider LoadedPackage lookup: {error}"))?;
        if loaded.context().storage_snapshot()? != storage
            || info.split_name.as_ref().map_or(false, |split| {
                !loaded.facts().split_code_paths.contains_key(split)
            })
        {
            return Err(
                "ContentProvider image lookup resolved a different LoadedPackage context"
                    .to_owned().into(),
            );
        }

        // The registry guard ended in `component_package`; application construction is lock-free.
        let image = loaded
            .image()
            .map_err(|error| format!("ContentProvider Native image lookup: {error}"))?;
        let image_identity = image.identity();
        if image_identity.package_name != info.package_name
            || image_identity.user_id != user_id
            || image_identity.uid != info.uid
            || image_identity.package_generation != info.package_generation
        {
            return Err(
                "ContentProvider LoadedPackage retained a mismatched Native image identity"
                    .to_owned().into(),
            );
        }
        let crash_sink = self.crash_sink.clone().ok_or_else(|| {
            "Native image ContentProvider requires a launched-app managed-crash authority"
                .to_owned()
        })?;
        let component = image
            .instantiate_provider(&info.class_name, info.split_name.as_deref())?;
        let crash_origin = NativeImageCrashOrigin::new(self.registry.clone(), image.clone());
        NativeImageContentProvider::new(component, loaded, crash_origin, crash_sink)
            .map(|provider| Box::new(provider) as Box<dyn NativeContentProvider>)
            .map_err(ActivityThreadStartupError::from)
    }
}

/// The sole Provider consumer of ActivityThread's process-local LoadedPackage registry.
pub(crate) struct ActivityThreadContentProviderContextAuthority {
    registry: Arc<LoadedPackageRegistry>,
}

impl ActivityThreadContentProviderContextAuthority {
    pub fn new(registry: Arc<LoadedPackageRegistry>) -> Self {
        Self { registry }
    }

    fn validate_bound(
        &self,
        application_context: &NativeApplicationContext,
        bound: &BindApplicationData,
    ) -> Result<Arc<ProcessLoadedPackage>, String> {
        let loaded = self
            .registry
            .bound_package()
            .map_err(|error| error.to_string())?;
        let facts = loaded.facts();
        let supplied_storage = application_context.storage_snapshot()?;
        let registered_storage = loaded.context().storage_snapshot()?;
        if facts.package_name != bound.package_name
            || facts.uid != bound.uid
            || facts.user_id != bound.user_id
            || facts.package_generation != bound.storage.package_generation
            || facts.storage.as_ref() != Some(&bound.storage)
            || bound.storage.package_name != bound.package_name
            || bound.storage.uid != bound.uid
            || bound.storage.user_id != bound.user_id
            || supplied_storage != bound.storage
            || registered_storage != bound.storage
        {
            return Err(
                "ContentProvider bind does not match the registered bound LoadedPackage".to_owned(),
            );
        }
        Ok(loaded)
    }

    fn validate_process_route(
        bound: &BindApplicationData,
        info: &ContentProviderPublicationInfo,
    ) -> Result<u32, String> {
        let user_id = u32::try_from(info.user_id)
            .map_err(|_| "ContentProvider user ID is negative".to_owned())?;
        let process_seed_matches = info.process.package_name == info.package_name
            && info.process.process_name == info.process_name
            && info.process.uid == info.uid
            && info.process.user_id == user_id;
        let can_run_here = info.process_name == bound.process_name || info.multiprocess;
        if !process_seed_matches
            || info.uid != bound.uid
            || user_id != bound.user_id
            || !can_run_here
        {
            return Err(
                "ContentProvider Package process facts do not match the bound process".to_owned(),
            );
        }
        Ok(user_id)
    }

    pub(super) fn cross_package_facts(
        info: &ContentProviderPublicationInfo,
        loaded: &ContentProviderLoadedPackageInfo,
        user_id: u32,
    ) -> LoadedPackageFacts {
        let storage = ApplicationStorageData {
            package_name: info.package_name.clone(), uid: info.uid, user_id,
            package_generation: info.package_generation,
            default_to_device_protected_storage: loaded.default_to_device_protected_storage,
            app_data_allowed: loaded.app_data_allowed,
            storage_generation: loaded.storage_generation,
            data_dir: PathBuf::from(&loaded.data_dir),
            credential_protected_data_dir: PathBuf::from(&loaded.credential_protected_data_dir),
            device_protected_data_dir: PathBuf::from(&loaded.device_protected_data_dir),
            app_data_paths_verified: loaded.app_data_paths_verified,
            credential_encrypted_storage_unlocked: loaded.credential_encrypted_storage_unlocked,
            credential_protected_data_prepared: loaded.credential_protected_data_prepared,
            device_protected_data_prepared: loaded.device_protected_data_prepared,
        };
        LoadedPackageFacts {
            package_name: info.package_name.clone(),
            user_id,
            uid: info.uid,
            shared_uid: loaded.shared_uid,
            base_code_path: PathBuf::from(&loaded.base_code_path),
            split_code_paths: loaded
                .split_code_paths
                .iter()
                .map(|(name, path)| (name.clone(), PathBuf::from(path)))
                .collect::<BTreeMap<_, _>>(),
            native_runtime_path: PathBuf::from(&info.process.runtime_path),
            package_generation: info.package_generation,
            paths: super::ApplicationDataPaths::from_storage(&storage),
            storage: Some(storage),
        }
    }

    fn validate_loaded_context(
        loaded: &ProcessLoadedPackage,
        info: &ContentProviderPublicationInfo,
        user_id: u32,
    ) -> Result<(), String> {
        let facts = loaded.facts();
        let application_info = &info.application_info;
        if facts.package_name != info.package_name
            || facts.user_id != user_id
            || facts.uid != info.uid
            || facts.package_generation != info.package_generation
            || facts.native_runtime_path != PathBuf::from(&info.process.runtime_path)
            || facts.shared_uid != application_info.shared_uid
            || facts.base_code_path != Path::new(&application_info.base_code_path)
            || facts.split_code_paths.len() != application_info.split_code_paths.len()
            || facts.split_code_paths.iter().any(|(name, path)| {
                application_info.split_code_paths.get(name).map(Path::new) != Some(path.as_path())
            })
            || facts.paths != super::provider_data_paths(info, user_id)
            || info
                .split_name
                .as_ref()
                .map_or(false, |split| !facts.split_code_paths.contains_key(split))
        {
            return Err(
                "ContentProvider does not match its generation-bound LoadedPackage".to_owned(),
            );
        }
        if loaded.context().data_paths_snapshot()? != facts.paths
            || loaded.context().optional_storage_snapshot() != facts.storage {
            return Err("ContentProvider LoadedPackage storage identity is stale".to_owned());
        }
        // Package/AMS select providers using the actual user's direct-boot eligibility.
        // ActivityThread.installProvider creates a Context from ApplicationInfo; neither
        // attachInfo nor LoadedApk construction adds an installd preparation/key-snapshot gate.
        Ok(())
    }
}

impl NativeContentProviderContextAuthority for ActivityThreadContentProviderContextAuthority {
    fn create_system_provider_context(
        &self,
        system_context: &NativeApplicationContext,
        system: &super::SystemApplicationInfo,
        info: &ContentProviderPublicationInfo,
    ) -> Result<NativeContentProviderContext, ActivityThreadStartupError> {
        system.validate()?;
        if info.process_name != "system" || info.uid != system.uid
            || info.user_id != system.user_id as i32 || !info.system_app
            || info.package_generation == 0 {
            return Err("system ProviderInfo does not match the installed system process".into());
        }
        let context = if info.package_name == system.package_name {
            if info.package_generation != system.package_generation || info.split_name.is_some()
                || info.loaded_package.is_some() {
                return Err("system framework provider has a stale package or unexpected split".into());
            }
            // LoadedApk(ActivityThread) owns Resources.getSystem and null data fields. It is
            // not registered as a storage-bound APP merely to install framework providers.
            system_context.clone()
        } else {
            let loaded = self.registry.registered_system_component(
                &info.package_name, system.user_id, info.uid, info.package_generation)
                .map_err(|error| error.to_string())?;
            if let Some(carrier) = info.loaded_package.as_ref() {
                if loaded.facts() != &Self::cross_package_facts(info, carrier, system.user_id) {
                    return Err("system Provider carrier differs from its registered LoadedApk".into());
                }
            }
            Self::validate_loaded_context(&loaded, info, system.user_id)?;
            loaded.context()
        };
        Ok(NativeContentProviderContext {
            application_context: context,
            package_name: info.package_name.clone(),
            process_name: "system".into(),
            uid: info.uid,
            user_id: system.user_id,
            package_generation: info.package_generation,
            resources_package_generation: info.package_generation,
            split_name: info.split_name.clone(),
            attribution_tag: info.attribution_tags.first().cloned(),
            direct_boot_aware: info.direct_boot_aware,
        })
    }

    fn create_provider_context(
        &self,
        application_context: &NativeApplicationContext,
        bound: &BindApplicationData,
        info: &ContentProviderPublicationInfo,
    ) -> Result<NativeContentProviderContext, ActivityThreadStartupError> {
        let bound_loaded = self.validate_bound(application_context, bound)?;
        let cross_package = info.package_name != bound.package_name;
        let user_id = Self::validate_process_route(bound, info)?;

        let loaded = if cross_package {
            if let Some(carrier) = info.loaded_package.as_ref() {
                // Both the initial CPH batch and canRunHere acquire/unlock use the
                // same Package+Storage snapshot for a shared-UID foreign LoadedApk.
                if !carrier.shared_uid || (info.process_name != bound.process_name && !info.multiprocess) {
                    return Err(
                        "cross-package local ContentProvider is not a same-UID process member"
                            .to_owned().into(),
                    );
                }
                if info
                    .split_name
                    .as_ref()
                    .map_or(false, |split| !carrier.split_code_paths.contains_key(split))
                {
                    return Err(
                        "cross-package ContentProvider split is absent from its Package snapshot"
                            .to_owned().into(),
                    );
                }
                let expected_facts = Self::cross_package_facts(info, carrier, user_id);
                let expected_image = super::native_image::NativeAppImageIdentity {
                    native_libraries: Arc::new(info.application_info.native_libraries.clone()),
                    namespace_own_package: false,
                    package_name: info.package_name.clone(), user_id, uid: info.uid,
                    package_generation: info.package_generation,
                    selected_isa: carrier.selected_isa.clone(),
                    canonical_image_path: PathBuf::from(&carrier.native_image_path),
                    image_id: carrier.native_image_id,
                };
                let loaded = match self
                    .registry
                    .component_package(
                        &info.package_name,
                        user_id,
                        LoadedPackageIdentity {
                            package_generation: info.package_generation,
                            storage_generation: Some(carrier.storage_generation),
                            uid: info.uid,
                        },
                    )
                {
                    Ok(loaded) => loaded,
                    Err(super::loaded_package::LoadedPackageRegistryError::ComponentPackageNotRegistered { .. }) => {
                        let image = super::native_image::NativeAppImageHandle::load(
                            &super::native_image::PlatformNativeAppImageHost,
                            expected_image.clone())
                            .map_err(ActivityThreadStartupError::from)?;
                        let context = application_context.create_package_context_from_paths(
                            expected_facts.paths.clone(), info.target_sdk_version,
                            info.application_flags & 2 != 0)?;
                        if let Some(storage) = &expected_facts.storage { context.update(storage.clone())?; }
                        context.set_application_instant_app(info.instant_app);
                        self.registry.register_component(expected_facts.clone(), context, image)
                            .map_err(|error| error.to_string())?
                    }
                    Err(error) => return Err(error.to_string().into()),
                };
                if loaded.facts() != &expected_facts {
                    return Err(
                        "cross-package ContentProvider carrier conflicts with its registered LoadedPackage"
                            .to_owned().into(),
                    );
                }
                if loaded.image().map_err(|error| error.to_string())?.identity() != &expected_image {
                    return Err("cross-package Provider image differs from its Package receipt".into());
                }
                // Registration is a LoadedApk cache prefix, not evidence of successful
                // getResources. A previous resource failure must retry the original call
                // on this same cached LoadedApk, never publish an unbound Context.
                let assets = native_framework_resources::PackageResourcesAssetFacts::new(
                    info.package_name.clone(), user_id, info.package_generation,
                    Some(PathBuf::from(&carrier.base_resource_path)),
                    carrier.split_resource_paths.iter().map(PathBuf::from).collect(),
                    carrier.shared_library_resource_paths.iter().map(PathBuf::from).collect(),
                    carrier.overlay_paths.iter().map(PathBuf::from).collect())
                    .map_err(|error| error.to_string())?;
                loaded.bind_resources(&assets, carrier.base_configuration_split_indices.as_deref())?;
                loaded
            } else {
                // installSystemProviders receives API-34's exact ProviderInfo without an
                // ActivityThread-private LoadedApk carrier. Integration must have pre-registered
                // this exact system/UID/user/Package+Storage generation and verified image.
                if bound.process_name != "system"
                    || bound.uid != 1_000
                    || bound.user_id != 0
                    || info.process_name != "system"
                    || info.uid != 1_000
                    || user_id != 0
                    || !info.system_app
                {
                    return Err(
                        "carrier-free cross-package ContentProvider is not a registered system-process provider"
                            .to_owned().into(),
                    );
                }
                self.registry
                    .registered_system_component(
                        &info.package_name,
                        user_id,
                        info.uid,
                        info.package_generation,
                    )
                    .map_err(|error| error.to_string())?
            }
        } else {
            if info.loaded_package.is_some() {
                return Err(
                    "bound-package ContentProvider carried hidden LoadedPackage facts".to_owned().into(),
                );
            }
            bound_loaded
        };

        Self::validate_loaded_context(&loaded, info, user_id)?;
        // installProvider creates a ContextImpl for EACH foreign provider. LoadedApk and
        // its code/resources stay cached, but service slots, resolver, directories and the
        // Context outer-object slot must not be shared across Contacts' six providers.
        let mut context = if cross_package {
            application_context.create_provider_package_context(&loaded.context())
        } else {
            // The original same-package/mInitialApplication branch keeps its Context.
            loaded.context()
        };
        if let Some(tag) = info.attribution_tags.first() {
            context = context.create_attribution_context(Some(tag))?;
        }
        Ok(NativeContentProviderContext {
            // Same LoadedApk/Storage/Resources authority, with the original fresh foreign
            // package Context and optional attribution-derived Context.
            application_context: context,
            package_name: info.package_name.clone(),
            process_name: bound.process_name.clone(),
            uid: info.uid,
            user_id,
            package_generation: info.package_generation,
            // Resources remain with this same LoadedApk/ResourcesManager owner.
            resources_package_generation: info.package_generation,
            split_name: info.split_name.clone(),
            // API-34 installProvider selects only the first declared attribution tag, preserving
            // an explicitly empty tag.
            attribution_tag: info.attribution_tags.first().cloned(),
            direct_boot_aware: info.direct_boot_aware,
        })
    }
}
