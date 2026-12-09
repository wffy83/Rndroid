// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Application/Service/Receiver/Activity adapters for one verified package image.

use super::loaded_package::{LoadedPackageIdentity, LoadedPackageRegistry, ProcessLoadedPackage};
use super::native_image::{
    invoke_activity_lifecycle_v2, invoke_lifecycle_v2,
    NativeActivityComponent,
    DomainDecoder, DomainEncoder,
    FfiActivityLifecycleRequestV2,
    FfiActivityReferenceGetterV2, FfiActivityReferenceResultV2,
    FfiActivityThemeResultV2,
    FfiActivityGetResourcesV2, FfiActivityResourcesResultV2,
    FfiActivityViewResultV2, FfiActivityBaseReference, FfiLifecycleDispatchV2,
    FfiLifecycleHostDispatchV2, FfiLifecycleRequestV2, FfiLifecycleResponseV2, LifecycleCallResult,
    FfiServiceLifecycleDispatchV3,
    NativeAppImageComponent, NativeAppImageHandle, NativeAppImageParcelableCrashInfo,
    NATIVE_APP_IMAGE_LIFECYCLE_ERROR, NATIVE_APP_IMAGE_LIFECYCLE_OK,
};
use native_application_abi::image::{LifecycleOperations as LifecycleOperationsV2,
    ServiceOperations as ServiceOperationsV3};
use crate::native_activity_client::image_abi::{Operations as ActivityOperationsV4, InputCallback as FfiActivityKeyEvent};
use super::permission_controller_bind::{
    PermissionControllerApplicationHostCapability, PermissionControllerBinders,
};
use super::{
    ActivityThreadStartupError, ApplicationCreationData, ApplicationStorageData, BroadcastDelivery, BroadcastPendingResult,
    BroadcastResult, NativeApplication, NativeBroadcastReceiver, NativeService,
    NativeServiceContext, ReceiverInfo, ServiceInfo, ServiceStartArgs,
};
use binder::SpIBinder;
use crate::native_intent::{ComponentName, Intent};
use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[path="activity_inflation.rs"]
mod activity_inflation;
use activity_inflation::ImageActivityInflation;

const LIFECYCLE_OK: i32 = NATIVE_APP_IMAGE_LIFECYCLE_OK;
const LIFECYCLE_ERROR: i32 = NATIVE_APP_IMAGE_LIFECYCLE_ERROR;
const APPLICATION_ABI: u32 = 7;
const APPLICATION_DOMAIN: u64 = 0x4150_504c_4943_4154;
// Same two-function table layout; v4 additionally requires the actual
// constructor-issued class/superclass query on every Service image producer.
const SERVICE_ABI: u32 = 4;
const SERVICE_DOMAIN: u64 = 0x5345_5256_4943_4520;
const RECEIVER_ABI: u32 = 2;
const RECEIVER_DOMAIN: u64 = 0x5245_4345_4956_4552;
#[allow(dead_code)] // Real H/LaunchActivityItem has not yet consumed the Activity image.
const ACTIVITY_ABI: u32 = 6;
const ACTIVITY_RELATIVE_FIELDS_ABI: u32 = 7;
#[allow(dead_code)] // Same pending Home launch, not an optional service lifecycle.
const ACTIVITY_DOMAIN: u64 = 0x4143_5449_5649_5459;

const APP_ON_CREATE: u32 = 2;
const APP_ON_TERMINATE: u32 = 4;
// Operation 5 was an invalid Application package-cache callback; do not reuse its number.
const APP_ON_LOW_MEMORY: u32 = 6;
const APP_ON_TRIM_MEMORY: u32 = 7;

const SERVICE_ON_CREATE: u32 = 1;
const SERVICE_ON_START_COMMAND: u32 = 2;
const SERVICE_ON_TASK_REMOVED: u32 = 3;
const SERVICE_ON_BIND: u32 = 4;
const SERVICE_ON_REBIND: u32 = 5;
const SERVICE_ON_UNBIND: u32 = 6;
const SERVICE_ON_DESTROY: u32 = 7;
const SERVICE_ON_TIMEOUT: u32 = 8;
const SERVICE_ON_LOW_MEMORY: u32 = 9;
const SERVICE_ON_TRIM_MEMORY: u32 = 10;
const SERVICE_OBJECT_TO_STRING: u32 = 11;

const SERVICE_HOST_START_FOREGROUND: u32 = 1;
const SERVICE_HOST_START_FOREGROUND_WITH_TYPE: u32 = 2;
const SERVICE_HOST_STOP_FOREGROUND: u32 = 3;

const RECEIVER_ON_RECEIVE: u32 = 1;
const RECEIVER_HOST_GET_RESULT: u32 = 1;
const RECEIVER_HOST_SET_RESULT: u32 = 2;
const RECEIVER_HOST_ABORT: u32 = 3;
const RECEIVER_HOST_CLEAR_ABORT: u32 = 4;
const RECEIVER_HOST_GO_ASYNC: u32 = 5;
const RECEIVER_HOST_FINISH: u32 = 6;
const RECEIVER_HOST_RELEASE: u32 = 7;

#[allow(dead_code)] // Consumed only when the real H Activity transaction is installed.
const ACTIVITY_ON_CREATE: u32 = 1;
#[allow(dead_code)]
const ACTIVITY_ON_START: u32 = 2;
#[allow(dead_code)]
const ACTIVITY_ON_RESUME: u32 = 3;
#[allow(dead_code)]
const ACTIVITY_ON_PAUSE: u32 = 4;
#[allow(dead_code)]
const ACTIVITY_ON_STOP: u32 = 5;
#[allow(dead_code)]
const ACTIVITY_ON_DESTROY: u32 = 6;
#[allow(dead_code)]
const ACTIVITY_ON_POST_CREATE: u32 = 7;
#[allow(dead_code)]
const ACTIVITY_ON_POST_RESUME: u32 = 8;
const ACTIVITY_ON_STATE_NOT_SAVED: u32 = 9;
const ACTIVITY_ON_ENTER_ANIMATION_COMPLETE: u32 = 10;
const ACTIVITY_ON_ATTACHED_TO_WINDOW: u32 = 11;
const ACTIVITY_ON_DETACHED_FROM_WINDOW: u32 = 12;
const ACTIVITY_ON_RESTART: u32 = 13;
const ACTIVITY_ON_SAVE_INSTANCE_STATE: u32 = 14;
const ACTIVITY_ON_RESTORE_INSTANCE_STATE: u32 = 15;
const ACTIVITY_ON_PICTURE_IN_PICTURE_REQUESTED: u32 = 16;
const ACTIVITY_ON_USER_LEAVE_HINT: u32 = 17;

/// ActivityThread's one-way sink for an app image's already-captured managed uncaught crash.
///
/// This is deliberately not a generic lifecycle error callback: only the V2 exact raw UTF-16
/// `ParcelableCrashInfo(Throwable)` outcome which would escape the source-equivalent component
/// boundary can invoke it. Its implementation synchronously preserves RuntimeInit's
/// report-before-unconditional-kill order and never returns.
pub(crate) trait NativeImageUncaughtCrashSink: Send + Sync + 'static {
    fn fatal_after_exact_uncaught_crash(
        &self,
        origin: &NativeImageCrashOrigin,
        target: NativeImageExceptionTarget,
        stage: &'static str,
        crash_info: NativeAppImageParcelableCrashInfo,
    ) -> !;
}

/// Exact process-local `LoadedApk`/ELF instance which produced a component exception.
///
/// This is retained from construction rather than rebuilt from a class or package name. The
/// registry revalidation performed at the fatal boundary permits a storage-only generation
/// advance but rejects package replacement, UID drift, registry removal, or a different loader
/// receipt before Instrumentation or RuntimeInit observes the exception.
#[derive(Clone)]
pub(crate) struct NativeImageCrashOrigin {
    loaded_packages: Arc<LoadedPackageRegistry>,
    image: Arc<NativeAppImageHandle>,
}

impl NativeImageCrashOrigin {
    pub(crate) fn new(
        loaded_packages: Arc<LoadedPackageRegistry>,
        image: Arc<NativeAppImageHandle>,
    ) -> Self {
        Self {
            loaded_packages,
            image,
        }
    }

    pub(crate) fn revalidate(&self) -> Result<(), String> {
        self.loaded_packages
            .revalidate_component_image(&self.image)
            .map(|_| ())
            .map_err(|error| format!("stale Native component crash producer: {error}"))
    }

    pub(crate) fn image_identity(&self) -> &super::native_image::NativeAppImageIdentity {
        self.image.identity()
    }
}

/// Typed projection of API-34's `Instrumentation.onException` object argument.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NativeImageExceptionTarget {
    /// ComponentCallbacks/other callbacks without an ActivityThread Instrumentation catch.
    DirectUncaught,
    Application,
    Service,
    Receiver,
    #[allow(dead_code)] // ActivityThread's H has not dispatched the first real Activity yet.
    Activity,
    /// `ActivityThread.installProvider` invokes `onException(null, e)`.
    ProviderNull,
}

#[repr(C)]
struct ApplicationOperationsV3 {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: Option<FfiServiceLifecycleDispatchV3>,
}

// Application's actual Context virtual is separate from Receiver's original V3
// lifecycle prefix. Adding this slot does not change the Receiver reader's layout.
#[repr(C)]
struct ApplicationOperationsV7 {
    prefix: ApplicationOperationsV3,
    get_resources: Option<FfiActivityGetResourcesV2>,
    create_declared_drawable:Option<FfiDeclaredDrawableConstructor>,
    create_declared_view: Option<FfiLoadedApkViewConstructor>,
}
type FfiLoadedApkViewConstructor = unsafe extern "C" fn(*const u16, usize,
    *const c_void, *const c_void, *mut bool, *mut native_application_abi::Reference) -> *mut c_void;
type FfiDeclaredDrawableConstructor=unsafe extern "C" fn(*const u16,usize,
    *mut bool,*mut native_application_abi::Reference)->*mut c_void;

/// One non-escaping V2 package-image lifecycle call made by ActivityThread.
///
/// These fields are one ABI operation, not a generic callback envelope: `component` and
/// `dispatch` identify the verified image endpoint; the host pair is its operation-specific
/// reverse capability; and the sink accepts only the already-decoded exact crash outcome.
struct NativeImageLifecycleCall<'component, 'payload> {
    component: &'component NativeAppImageComponent,
    dispatch: Option<FfiLifecycleDispatchV2>,
    typed_dispatch: Option<FfiServiceLifecycleDispatchV3>,
    operation: u32,
    payload: &'payload [u8],
    host_context: *const c_void,
    host_dispatch: Option<FfiLifecycleHostDispatchV2>,
    outer_application_reference: *const native_application_abi::Reference,
    receiver_context: *const native_application_abi::Context,
    source_binding: Option<native_application_abi::SourceBinding>,
    crash_sink: &'component dyn NativeImageUncaughtCrashSink,
    crash_origin: &'component NativeImageCrashOrigin,
    exception_target: NativeImageExceptionTarget,
    stage: &'static str,
}

fn component_dispatch(
    component: &NativeAppImageComponent,
    expected_abi: u32,
    expected_domain: u64,
    kind: &str,
) -> Result<FfiLifecycleDispatchV2, String> {
    let expected_size = if expected_domain == APPLICATION_DOMAIN {
        std::mem::size_of::<ApplicationOperationsV7>() as u32
    } else if expected_domain == SERVICE_DOMAIN {
        std::mem::size_of::<ServiceOperationsV3>() as u32
    } else {
        std::mem::size_of::<LifecycleOperationsV2>() as u32
    };
    if component.interface_abi_version() != expected_abi
        || component.interface_struct_size() != expected_size
    {
        return Err(format!("Native {kind} image interface ABI mismatch"));
    }
    let operations = unsafe {
        component
            .operations()
            .cast::<LifecycleOperationsV2>()
            .as_ref()
    };
    let dispatch = operations
        .dispatch
        .ok_or_else(|| format!("Native {kind} image interface has no lifecycle dispatcher"))?;
    if operations.struct_size != expected_size
        || operations.reserved != 0
        || operations.domain != expected_domain
        || !component.callback_owned_by_image(dispatch as *const c_void)
    {
        return Err(format!(
            "Native {kind} image interface failed ownership validation"
        ));
    }
    Ok(dispatch)
}

fn call(request: NativeImageLifecycleCall<'_, '_>) -> Result<(Vec<u8>, Option<SpIBinder>), String> {
    call_typed(request).map_err(|error| error.to_string())
}
fn diagnostic_failure(message: String) -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn call_typed(request: NativeImageLifecycleCall<'_, '_>)
    -> Result<(Vec<u8>, Option<SpIBinder>), native_handler_runtime::CallbackFailure> {
    let result = invoke_lifecycle_v2(
        request.component,
        request.dispatch,
        request.operation,
        request.payload,
        request.host_context,
        request.host_dispatch,
        request.typed_dispatch,
        request.outer_application_reference,
        request.receiver_context,
        request.source_binding.as_ref().map_or(std::ptr::null(), |binding| binding),
    ).map_err(diagnostic_failure)?;
    match result {
        // The original exception owns its payload/readout. APP executable code
        // is resident after its first constructor, independently of this call.
        LifecycleCallResult::OriginalFailure(failure) => Err(failure),
        LifecycleCallResult::Returned {
            status,
            payload,
            error,
            binder,
        } => match status {
            LIFECYCLE_OK => Ok((payload, binder)),
            LIFECYCLE_ERROR => Err(diagnostic_failure(if error.is_empty() {
                "Native component lifecycle failed without an error message".to_owned()
            } else {
                error
            })),
            status => Err(diagnostic_failure(format!(
                "Native component lifecycle returned invalid status {status}"
            ))),
        },
        LifecycleCallResult::ExactUncaughtCrash(crash_info) => {
            // Preserve the complete nine-field carrier up to the ActivityThread/RuntimeInit
            // boundary. API 34's Throwable constructor always leaves crashTag null; never let a
            // future or privately-constructed carrier bypass that source invariant.
            if crash_info.crash_tag.is_some() {
                return Err(diagnostic_failure("Native component exact crash unexpectedly carries crashTag".to_owned()));
            }
            request.crash_sink.fatal_after_exact_uncaught_crash(
                request.crash_origin,
                request.exception_target,
                request.stage,
                crash_info,
            )
        }
    }
}

fn call_empty(request: NativeImageLifecycleCall<'_, '_>) -> Result<(), String> {
    let (response, binder) = call(request)?;
    if !response.is_empty() || binder.is_some() {
        return Err("Native component returned data for an empty lifecycle result".to_owned());
    }
    Ok(())
}

fn encode_component(encoder: &mut DomainEncoder, component: &ComponentName) -> Result<(), String> {
    encoder.string(component.package_name())?;
    encoder.string(component.class_name())
}

fn encode_data_paths(
    encoder: &mut DomainEncoder,
    data: &super::context::ApplicationDataPaths,
) -> Result<(), String> {
    encoder.string(&data.package_name)?;
    encoder.u32(data.uid)?;
    encoder.u32(data.user_id)?;
    encoder.u64(data.package_generation)?;
    for path in [&data.data_dir, &data.credential_protected_data_dir, &data.device_protected_data_dir] {
        encoder.bool(path.is_some())?;
        if let Some(path) = path { encoder.bytes(path.as_os_str().as_bytes())?; }
    }
    encoder.bool(data.default_to_device_protected_storage)
}

fn encode_application(data: &ApplicationCreationData) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.u32(5)?;
    encoder.string(&data.process_name)?;
    encoder.string(&data.package_name)?;
    encoder.u32(data.uid)?;
    encoder.u32(data.user_id)?;
    encoder.i32(data.target_sdk_version)?;
    encoder.bool(data.is_system_app)?;
    encoder.bool(data.is_debuggable)?;
    encoder.bool(data.persistent)?;
    encoder.bool(data.isolated)?;
    encoder.bool(data.sdk_sandbox)?;
    encoder.bool(data.restricted_backup_mode)?;
    encoder.count(data.disabled_compat_changes.len())?;
    for change in &data.disabled_compat_changes {
        encoder.i64(*change)?;
    }
    encode_data_paths(&mut encoder, &data.data_paths)?;
    encoder.string(&data.application_class_name)?;
    encoder.optional_string(data.app_component_factory.as_deref())?;
    Ok(encoder.finish())
}

fn encode_service_info(info: &ServiceInfo) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.u32(2)?;
    encode_component(&mut encoder, &info.component)?;
    encoder.string(&info.package_name)?;
    encoder.u32(info.defining_uid)?;
    encoder.string(&info.process_name)?;
    encoder.i32(info.target_sdk_version)?;
    encoder.u32(info.service_flags)?;
    encoder.u32(info.foreground_service_type)?;
    encoder.optional_string(info.permission.as_deref())?;
    encoder.bool(info.exported)?;
    encoder.bool(info.instant_app)?;
    encoder.bool(info.persistent)?;
    Ok(encoder.finish())
}

fn encode_receiver_info(info: &ReceiverInfo) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.u32(2)?;
    encode_component(&mut encoder, &info.component)?;
    encoder.string(&info.package_name)?;
    encoder.u32(info.defining_uid)?;
    encoder.string(&info.process_name)?;
    encoder.i32(info.target_sdk_version)?;
    encoder.optional_string(info.permission.as_deref())?;
    encoder.bool(info.exported)?;
    encoder.bool(info.visible_to_instant_app)?;
    encoder.bool(info.instant_app)?;
    encoder.i32(info.priority)?;
    encoder.bool(info.persistent)?;
    Ok(encoder.finish())
}

fn encode_intent(encoder: &mut DomainEncoder, intent: &Intent) -> Result<(), String> {
    encoder.optional_string(intent.action.as_deref())?;
    encoder.optional_string(intent.data_uri.as_deref())?;
    encoder.optional_string(intent.mime_type.as_deref())?;
    encoder.optional_string(intent.identifier.as_deref())?;
    encoder.optional_string(intent.package_name.as_deref())?;
    encoder.bool(intent.component.is_some())?;
    if let Some(component) = &intent.component {
        encode_component(encoder, component)?;
    }
    encoder.count(intent.categories.len())?;
    for category in &intent.categories {
        encoder.string(category)?;
    }
    encoder.u32(intent.flags)?;
    encoder.optional_string(intent.data.scheme.as_deref())?;
    encoder.optional_string(intent.data.host.as_deref())?;
    encoder.bool(intent.data.port.is_some())?;
    if let Some(port) = intent.data.port {
        encoder.i32(port)?;
    }
    encoder.optional_string(intent.data.path.as_deref())?;
    encoder.optional_string(intent.data.scheme_specific_part.as_deref())?;
    encoder.bool(intent.data.has_uri)?;
    encoder.optional_string(intent.extra_automatic_zen_rule_id.as_deref())?;
    encoder.bool(intent.extra_automatic_zen_rule_status.is_some())?;
    if let Some(status) = intent.extra_automatic_zen_rule_status {
        encoder.i32(status)?;
    }
    encoder.optional_string(intent.extra_input_method_id.as_deref())?;
    encoder.bool(intent.extra_uid.is_some())?;
    if let Some(uid) = intent.extra_uid { encoder.i32(uid)?; }
    encoder.bool(intent.extra_user_handle.is_some())?;
    if let Some(user) = intent.extra_user_handle { encoder.i32(user)?; }
    encoder.bool(intent.extra_changed_component_name.is_some())?;
    if let Some(value) = &intent.extra_changed_component_name {
        encoder.optional_string(value.as_deref())?;
    }
    encoder.bool(intent.extra_changed_component_name_list.is_some())?;
    if let Some(values) = &intent.extra_changed_component_name_list {
        encoder.bool(values.is_some())?;
        if let Some(values) = values {
            encoder.count(values.len())?;
            for value in values.iter() { encoder.optional_string(value.as_deref())?; }
        }
    }
    encoder.bool(intent.extra_dont_kill_app.is_some())?;
    if let Some(value) = intent.extra_dont_kill_app { encoder.bool(value)?; }
    encoder.bool(intent.extra_reason.is_some())?;
    if let Some(value) = &intent.extra_reason { encoder.optional_string(value.as_deref())?; }
    Ok(())
}

fn encode_optional_intent(
    encoder: &mut DomainEncoder,
    intent: Option<&Intent>,
) -> Result<(), String> {
    encoder.bool(intent.is_some())?;
    if let Some(intent) = intent {
        encode_intent(encoder, intent)?;
    }
    Ok(())
}

fn encode_result(encoder: &mut DomainEncoder, result: &BroadcastResult) -> Result<(), String> {
    encoder.i32(result.code)?;
    encoder.optional_string(result.data.as_deref())?;
    encoder.bytes(&result.payload)?;
    encoder.bool(result.abort)
}

fn decode_result(decoder: &mut DomainDecoder<'_>) -> Result<BroadcastResult, String> {
    Ok(BroadcastResult {
        code: decoder.i32()?,
        data: decoder.optional_string()?,
        payload: decoder.bytes()?,
        abort: decoder.bool()?,
    })
}

fn encode_delivery(delivery: &BroadcastDelivery) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.u32(2)?;
    encode_intent(&mut encoder, &delivery.intent)?;
    encoder.bytes(&delivery.owner_payload)?;
    encode_result(&mut encoder, &delivery.result)?;
    encoder.bool(delivery.ordered)?;
    encoder.bool(delivery.initial_sticky)?;
    encoder.bool(delivery.assume_delivered)?;
    encoder.i32(delivery.sending_user_id)?;
    encoder.bool(delivery.sending_uid.is_some())?;
    if let Some(uid) = delivery.sending_uid {
        encoder.u32(uid)?;
    }
    encoder.optional_string(delivery.sending_package.as_deref())?;
    Ok(encoder.finish())
}

fn encode_service_args(args: &ServiceStartArgs) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.u32(2)?;
    encoder.bool(args.task_removed)?;
    encoder.i32(args.start_id)?;
    encoder.u32(args.flags)?;
    encode_optional_intent(&mut encoder, args.intent.as_ref())?;
    encoder.bytes(&args.owner_payload)?;
    Ok(encoder.finish())
}

fn encode_one_intent(intent: &Intent) -> Result<Vec<u8>, String> {
    let mut encoder = DomainEncoder::new();
    encoder.u32(2)?;
    encode_intent(&mut encoder, intent)?;
    Ok(encoder.finish())
}

enum ApplicationInstance {
    Framework,
    Image { component: NativeAppImageComponent, dispatch: FfiServiceLifecycleDispatchV3,
        get_resources: FfiActivityGetResourcesV2 },
}

// The finite Drawable constructor retains this exact native image's code, not the
// Application component or its class-static fields. This immutable finite
// constructor was validated against the same image before publication.
// Holding table: construct / synchronous code pointer / finite declared classes / call return.
// _image / owning original image lease / keeps that code valid / Resources final release.
struct ImageDrawableConstructor{
    construct:FfiDeclaredDrawableConstructor,
    _image:Arc<NativeAppImageHandle>,
}
impl crate::native_graphics_drawable::DeclaredDrawableConstructor for ImageDrawableConstructor{
    fn construct(&self,name:&[u16])->Result<Option<native_application_abi::Reference>,
        native_handler_runtime::CallbackFailure>{
        let mut present=false;let mut result=std::mem::MaybeUninit::uninit();
        let failure=unsafe{(self.construct)(name.as_ptr(),name.len(),&mut present,result.as_mut_ptr())};
        if !failure.is_null(){return Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)});}
        if !present{return Ok(None);}
        let result=unsafe{result.assume_init()};
        if !unsafe{crate::native_graphics_drawable::sdk::matches_declaring_name(&result,name)}?{
            // The returned original object is retired while this independent
            // image/code root still covers its release callback RETURN.
            drop(result);return Err(diagnostic_failure("declaring Drawable constructor returned a different class".into()));
        }
        Ok(Some(result))
    }
}

// Same immutable LoadedApk constructor ownership as declared Drawables. The
// Context/returned View retains this code lease; no callback captures Application.
struct ImageViewConstructors {
    construct: FfiLoadedApkViewConstructor,
    _image: Arc<NativeAppImageHandle>,
}
impl crate::native_view::DeclaredViewConstructors for ImageViewConstructors {
    unsafe fn create_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &native_system_resources_client::XmlParserSdkView)
        -> Result<Option<crate::native_view::DeclaredViewResult>, native_handler_runtime::CallbackFailure> {
        let mut present = false;
        let mut result = std::mem::MaybeUninit::uninit();
        let failure = (self.construct)(name.as_ptr(), name.len(),
            std::ptr::from_ref(context).cast(),
            (attributes as *const native_system_resources_client::XmlParserSdkView).cast(),
            &mut present, result.as_mut_ptr());
        if !failure.is_null() {
            return Err(native_handler_runtime::CallbackFailure::from_owned_handle(failure));
        }
        Ok(if present { Some(crate::native_view::DeclaredViewResult { object: result.assume_init() }) } else { None })
    }
}

pub(crate) struct NativeImageApplication {
    image: Arc<NativeAppImageHandle>,
    loaded_packages: Arc<LoadedPackageRegistry>,
    application_context: super::NativeApplicationContext,
    package_name: String,
    application_class_name: String,
    user_id: u32,
    loaded_identity: Mutex<LoadedPackageIdentity>,
    base: native_application_client::Application,
    instance: ApplicationInstance,
    crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    crash_origin: NativeImageCrashOrigin,
}

unsafe impl Send for NativeImageApplication {}
unsafe impl Sync for NativeImageApplication {}

impl NativeImageApplication {
    pub fn instantiate(
        loaded: Arc<ProcessLoadedPackage>,
        loaded_packages: Arc<LoadedPackageRegistry>,
        application_context: super::NativeApplicationContext,
        data: &ApplicationCreationData,
        permission_controller_binders: Option<PermissionControllerBinders>,
        crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    ) -> Result<Arc<dyn NativeApplication>, super::ActivityThreadStartupError> {
        if data.package_name != loaded.facts().package_name
            || data.user_id != loaded.facts().user_id || data.uid != loaded.facts().uid
            || data.data_paths != loaded.facts().paths
            || application_context.data_paths_snapshot()? != data.data_paths {
            return Err("Application factory facts do not match the selected LoadedApk".into());
        }
        let image = loaded.image().map_err(|error| error.to_string())?;
        // Original default AppComponentFactory instantiates the selected class. An explicitly
        // custom factory still owns creation even when the selected class is Application.
        let default_factory = data.app_component_factory.as_deref()
            .map_or(true, |name| name == "android.app.AppComponentFactory");
        let (base, instance) = if default_factory && data.application_class_name == "android.app.Application" {
            (native_application_client::Application::new(), ApplicationInstance::Framework)
        } else {
            let payload = encode_application(data)?;
            let capability = permission_controller_binders
                .map(PermissionControllerApplicationHostCapability::new);
            let (host_context, host_dispatch) = capability.as_ref()
                .map(PermissionControllerApplicationHostCapability::ffi_parts)
                .unwrap_or((std::ptr::null(), None));
            let mut component = image.instantiate_application(&payload, host_context, host_dispatch)
                .map_err(|error| match error {
                    // Application's original FFI class view stays empty. This
                    // is the actual encoded creation-data field sent above,
                    // not an inferred factory-returned class or a replacement.
                    super::ActivityThreadStartupError::NativeBoundary(detail) =>
                        super::ActivityThreadStartupError::NativeBoundary(format!(
                            "{detail}; encoded_requested_application_class={:?}",
                            data.application_class_name)),
                    original => original,
                })?;
            if let Some(capability) = capability.as_ref() { capability.ensure_consumed()?; }
            if component.interface_abi_version() != APPLICATION_ABI ||
                component.interface_struct_size() != std::mem::size_of::<ApplicationOperationsV7>() as u32 {
                return Err("Application image interface ABI mismatch".into());
            }
            let operations = unsafe { component.operations().cast::<ApplicationOperationsV7>().as_ref() };
            let dispatch = operations.prefix.dispatch
                .ok_or_else(|| "Application image has no lifecycle dispatcher".to_owned())?;
            let get_resources = operations.get_resources
                .ok_or_else(|| "Application image has no actual getResources override".to_owned())?;
            if operations.prefix.struct_size != std::mem::size_of::<ApplicationOperationsV7>() as u32 ||
                operations.prefix.reserved != 0 || operations.prefix.domain != APPLICATION_DOMAIN ||
                !component.callback_owned_by_image(dispatch as *const c_void) ||
                !component.callback_owned_by_image(get_resources as *const c_void)||
                operations.create_declared_drawable.map_or(false,|construct|
                    !component.callback_owned_by_image(construct as *const c_void)) ||
                operations.create_declared_view.map_or(false, |construct|
                    !component.callback_owned_by_image(construct as *const c_void)) {
                return Err("Application lifecycle failed ownership validation".into());
            }
            let base = component.take_application_base().map(native_application_client::Application::from)
                .ok_or_else(|| "Application image returned a null shared base".to_owned())?;
            if let Some(construct) = operations.create_declared_view {
                application_context.install_declared_view_constructors(Arc::new(ImageViewConstructors {
                    construct, _image: image.clone(),
                }));
            }
            let construct=operations.create_declared_drawable;
            if let Some(construct)=construct{
                application_context.install_declared_drawable_constructor(Arc::new(ImageDrawableConstructor{
                    construct,_image:image.clone()}))?;
            }
            (base, ApplicationInstance::Image { component, dispatch, get_resources })
        };
        Ok(Arc::new(Self {
            crash_origin: NativeImageCrashOrigin::new(loaded_packages.clone(), image.clone()),
            image,
            loaded_packages,
            application_context,
            package_name: data.package_name.clone(),
            application_class_name: data.application_class_name.clone(),
            user_id: data.user_id,
            loaded_identity: Mutex::new(loaded.identity()),
            base,
            instance,
            crash_sink,
        }))
    }

    fn current_component_image(
        &self,
        package_name: &str,
    ) -> Result<Arc<NativeAppImageHandle>, String> {
        let paths = self.application_context.data_paths_snapshot()?;
        let loaded_identity = *super::lock_unpoisoned(&self.loaded_identity);
        if package_name != self.package_name
            || paths.package_name != self.package_name
            || paths.user_id != self.user_id
            || paths.uid != loaded_identity.uid
            || paths.package_generation != loaded_identity.package_generation
        {
            return Err(
                "component factory request does not match its LoadedApk".to_owned(),
            );
        }
        let loaded = self
            .loaded_packages
            .component_package(package_name, self.user_id, loaded_identity)
            .map_err(|error| error.to_string())?;
        let image = loaded.image().map_err(|error| error.to_string())?;
        if image.loaded_image_identity() != self.image.loaded_image_identity() {
            return Err("component factory resolved a different loaded image".to_owned());
        }
        Ok(image)
    }

    fn lifecycle_call<'component, 'payload>(
        &'component self,
        operation: u32,
        payload: &'payload [u8],
        stage: &'static str,
    ) -> NativeImageLifecycleCall<'component, 'payload> {
        let (component, dispatch) = match &self.instance {
            ApplicationInstance::Image { component, dispatch, .. } => (component, *dispatch),
            ApplicationInstance::Framework => unreachable!("Framework Application has no image lifecycle endpoint"),
        };
        let exception_target = match operation {
            APP_ON_CREATE => NativeImageExceptionTarget::Application,
            _ => NativeImageExceptionTarget::DirectUncaught,
        };
        NativeImageLifecycleCall {
            component,
            dispatch: None,
            typed_dispatch: Some(dispatch),
            operation,
            payload,
            host_context: std::ptr::null(),
            host_dispatch: None,
            outer_application_reference: std::ptr::null(),
            receiver_context: std::ptr::null(),
            source_binding: self.application_context.cached_application(&self.package_name)
                .map(|application| unsafe {
                    crate::native_activity_thread_package_manager::application_source_binding(
                        application.as_owner_handle())
                }),
            crash_sink: self.crash_sink.as_ref(),
            crash_origin: &self.crash_origin,
            exception_target,
            stage,
        }
    }
}

impl crate::native_application::ActivityApplication for NativeImageApplication {
    fn context_reference(&self)
        -> Result<native_application_abi::Context, native_handler_runtime::CallbackFailure> {
        // The selected Settings Application inherits this ContextWrapper projection.
        // Retaining `self` keeps both this SDK object and its image live throughout
        // the actual API call; it does not substitute the initial Application.
        crate::native_application::application_context_reference(&self.base)
    }

    fn application_reference(&self) -> native_application_context_sdk::ApplicationReference {
        self.base.clone().into()
    }

    unsafe fn application_context(&self)
        -> Result<Option<Arc<dyn crate::native_application::ActivityApplication>>,
            native_handler_runtime::CallbackFailure> {
        // No product Application subclass overrides getApplicationContext; every image
        // Application inherits ContextWrapper's getter on its same base Context.
        crate::native_application::application_context(&self.base)
    }

    fn application_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, native_handler_runtime::CallbackFailure> {
        let (component, getter) = match &self.instance {
            ApplicationInstance::Framework => return crate::native_application::application_resources(&self.base),
            ApplicationInstance::Image { component, get_resources, .. } => (component, *get_resources),
        };
        let mut result = FfiActivityResourcesResultV2::new(None);
        // This live Arc keeps the component and its image rooted during the resource call.
        let failure = unsafe { getter(component.instance(), &mut result) };
        let bind = |message: &str| ActivityThreadStartupError::from(message.to_owned()).into_callback_failure();
        unsafe { result.take(failure, std::convert::identity,
            || bind("invalid Application.getResources owned result"),
            || bind("Application.getResources returned a foreign Resources object")) }
    }

    fn application_debuggable(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        // The selected SettingsApplication inherits this ContextWrapper getter; use its
        // actual attached base, not the separately retained constructor/launch facts.
        crate::native_application::application_debuggable(&self.base)
    }
    fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, native_handler_runtime::CallbackFailure> {
        NativeApplication::autofill_options(self)
    }

    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, native_handler_runtime::CallbackFailure> {
        NativeApplication::content_capture_options(self)
    }

    unsafe fn dispatch_activity_lifecycle_callbacks(&self,
        event: native_application_abi::ActivityEvent,
        activity: &native_application_abi::Reference,
        state: Option<&mut native_application_abi::Reference>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // The Activity holds this actual derived Application Arc, not a replacement base.
        // self keeps its image/component valid while the original base snapshots callbacks.
        crate::native_application::dispatch_activity_lifecycle_callbacks(&self.base, event, activity, state)
    }
}

impl NativeApplication for NativeImageApplication {
    fn declared_view_constructors(&self) -> Option<Arc<dyn crate::native_view::DeclaredViewConstructors>> {
        self.application_context.declared_view_constructors()
    }
    fn application_code_source(&self) -> Option<native_application_abi::SourceLease> {
        Some(native_application_abi::SourceLease::Rust(self.image.clone()))
    }
    fn application_base_context(&self)
        -> Result<Arc<dyn crate::native_context_theme_wrapper::BaseContext>, native_handler_runtime::CallbackFailure> {
        crate::native_application::attached_base_context(&self.base)
    }
    fn activity_application(self: Arc<Self>) -> Arc<dyn crate::native_application::ActivityApplication> {
        self
    }
    fn application_class_name(&self) -> &str { &self.application_class_name }
    fn attach(&self, _data: &ApplicationCreationData)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // Application.attach is final Framework behavior, not a subclass/image callback.
        crate::native_application::attach_with_context(&self.base, &self.application_context)
    }

    fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, native_handler_runtime::CallbackFailure> {
        crate::native_application::autofill_options(&self.base)
    }

    fn set_autofill_options(&self, options: Option<Arc<crate::native_autofill_options::AutofillOptions>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_application::set_autofill_options(&self.base, options)
    }

    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, native_handler_runtime::CallbackFailure> {
        crate::native_application::content_capture_options(&self.base)
    }

    fn set_content_capture_options(&self,
        options: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_application::set_content_capture_options(&self.base, options)
    }

    fn on_create(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if let ApplicationInstance::Framework = &self.instance {
            self.base.on_create();
            return Ok(());
        }
        call_typed(self.lifecycle_call(APP_ON_CREATE, &[], "Application.onCreate"))
            .and_then(|(payload, binder)| if payload.is_empty() && binder.is_none() { Ok(()) }
                else { Err(diagnostic_failure("Application.onCreate returned unexpected output".to_owned())) })

    }

    fn application_storage_changed(&self, storage: &ApplicationStorageData) -> Result<(), String> {
        let mut current = super::lock_unpoisoned(&self.loaded_identity);
        if storage.package_name != self.package_name
            || storage.user_id != self.user_id
            || storage.uid != current.uid
            || storage.package_generation != current.package_generation
            || current.storage_generation.map_or(true, |previous| storage.storage_generation <= previous)
        {
            return Err(
                "updated Application storage does not match its LoadedPackage identity".to_owned(),
            );
        }
        current.storage_generation = Some(storage.storage_generation);
        Ok(())
    }

    fn instantiate_service(
        &self,
        info: &ServiceInfo,
        context: NativeServiceContext,
    ) -> Result<Box<dyn NativeService>, native_handler_runtime::CallbackFailure> {
        NativeImageService::instantiate(
            self.current_component_image(&info.package_name).map_err(diagnostic_failure)?,
            self.loaded_packages.clone(),
            info,
            context,
            self.crash_sink.clone(),
        )
    }

    fn instantiate_receiver(
        &self,
        info: &ReceiverInfo,
    ) -> Result<Box<dyn NativeBroadcastReceiver>, native_handler_runtime::CallbackFailure> {
        NativeImageReceiver::instantiate(
            self.current_component_image(&info.package_name).map_err(diagnostic_failure)?,
            self.loaded_packages.clone(),
            info,
            self.crash_sink.clone(),
            self.application_context.clone(),
        ).map_err(super::ActivityThreadStartupError::into_callback_failure)
    }

    fn defer_settings_battery_receiver_for_core_diagnostic(&self, info: &ReceiverInfo)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if info.package_name != "com.android.settings"
            || info.component.package_name() != "com.android.settings"
            || info.component.class_name()
                != "com.android.settings.fuelgauge.batteryusage.BatteryUsageBroadcastReceiver" {
            return Ok(false);
        }
        // Both are explicit boot diagnostic configuration, never AMS readiness.
        // No flag lookup or constructor difference reaches another receiver.
        if !(rustutils::system_properties::read_bool("ro.boot.native_core_diagnostic", false)
            .map_err(native_handler_runtime::CallbackFailure::new)?
            || rustutils::system_properties::read_bool("ro.boot.native_core_diagnostic_ams_ready", false)
                .map_err(native_handler_runtime::CallbackFailure::new)?) {
            return Ok(false);
        }
        // Preserve the real factory's package/user/uid/generation/storage and
        // same loaded ELF identity checks before any warning or delivery ack.
        // No APP selector/instance/lifecycle callback is invoked or fabricated.
        self.current_component_image(&info.package_name).map_err(diagnostic_failure)?;
        Ok(true)
    }

    fn on_terminate(&self) -> Result<(), String> {
        if let ApplicationInstance::Framework = &self.instance {
            self.base.on_terminate();
            return Ok(());
        }
        call_empty(self.lifecycle_call(APP_ON_TERMINATE, &[], "Application.onTerminate"))
    }

    fn on_low_memory(&self) -> Result<(), String> {
        if let ApplicationInstance::Framework = &self.instance {
            return self.base.on_low_memory().map_err(|error| error.to_string());
        }
        call_empty(self.lifecycle_call(APP_ON_LOW_MEMORY, &[], "Application.onLowMemory"))
    }

    fn on_trim_memory(&self, level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        if let ApplicationInstance::Framework = &self.instance {
            return self.base.on_trim_memory(level);
        }
        let mut encoder=DomainEncoder::new();
        encoder.i32(level).map_err(diagnostic_failure)?;
        let (response,binder)=call_typed(self.lifecycle_call(
            APP_ON_TRIM_MEMORY,&encoder.finish(),"Application.onTrimMemory"))?;
        if !response.is_empty() || binder.is_some() {
            return Err(diagnostic_failure("Application trim returned an unexpected payload".to_owned()));
        }
        Ok(())
    }
}

unsafe fn initialize_host_response<'a>(
    response: *mut FfiLifecycleResponseV2,
) -> Result<&'a mut FfiLifecycleResponseV2, i32> {
    let Some(response) = response.as_mut() else {
        return Err(LIFECYCLE_ERROR);
    };
    if response.struct_size != std::mem::size_of::<FfiLifecycleResponseV2>() as u32
        || response.reserved != 0
        || response.payload.is_null()
        || response.error_buffer.is_null()
    {
        return Err(LIFECYCLE_ERROR);
    }
    response.payload_size = 0;
    response.error_size = 0;
    response.binder = std::ptr::null_mut();
    Ok(response)
}

unsafe fn write_host_payload(
    response: &mut FfiLifecycleResponseV2,
    payload: &[u8],
) -> Result<(), i32> {
    if payload.len() > response.payload_capacity as usize {
        return Err(LIFECYCLE_ERROR);
    }
    std::ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len());
    response.payload_size = payload.len() as u64;
    Ok(())
}

unsafe fn write_host_error(response: &mut FfiLifecycleResponseV2, message: &str) -> i32 {
    let bytes = message.as_bytes();
    if bytes.len() <= response.error_capacity as usize {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), response.error_buffer, bytes.len());
        response.error_size = bytes.len() as u32;
    }
    LIFECYCLE_ERROR
}

unsafe fn host_request<'a>(
    request: *const FfiLifecycleRequestV2,
) -> Result<&'a FfiLifecycleRequestV2, String> {
    let request = request
        .as_ref()
        .ok_or_else(|| "missing lifecycle host request".to_owned())?;
    if request.struct_size != std::mem::size_of::<FfiLifecycleRequestV2>() as u32
        || request.payload_size > super::native_image::DOMAIN_MAX_PAYLOAD_SIZE as u64
        || (request.payload_size != 0 && request.payload.is_null())
        || !request.host_context.is_null()
        || request.host_dispatch.is_some()
    {
        return Err("malformed lifecycle host request".to_owned());
    }
    Ok(request)
}

unsafe fn request_payload(request: &FfiLifecycleRequestV2) -> &[u8] {
    if request.payload_size == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(request.payload, request.payload_size as usize)
    }
}

unsafe extern "C" fn service_host_dispatch(
    instance: *const c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
) -> i32 {
    let response = match initialize_host_response(response) {
        Ok(response) => response,
        Err(status) => return status,
    };
    let result = (|| {
        let context = (instance as *const NativeServiceContext)
            .as_ref()
            .ok_or_else(|| "missing Service host context".to_owned())?;
        let request = host_request(request)?;
        if request.operation == native_service_context_client::SERVICE_HOST_BASE_CONTEXT {
            use native_service_context_client::BaseContextRequest;
            if request.payload_size != std::mem::size_of::<BaseContextRequest>() as u64 {
                return Err("malformed Service base Context request".to_owned());
            }
            let query = std::ptr::read_unaligned(request.payload.cast::<BaseContextRequest>());
            let receive = query.receive
                .ok_or_else(|| "missing Service base Context receiver".to_owned())?;
            let base = context.base_context().as_ref().map(super::NativeApplicationContext::system_services_view);
            receive(query.output, base.as_ref().map_or(std::ptr::null(), |base| base));
            return Ok(());
        }
        let mut decoder = DomainDecoder::new(request_payload(request))?;
        match request.operation {
            SERVICE_HOST_START_FOREGROUND => {
                let _id = decoder.i32()?;
                let _notification = decoder.bytes()?;
                decoder.finish()?;
                // No built image produces these legacy bytes. Do not infer a Notification
                // representation or send a sparse successful Binder value from this payload.
                Err("Service image foreground Notification bytes have no typed value producer".into())
            }
            SERVICE_HOST_START_FOREGROUND_WITH_TYPE => {
                let _id = decoder.i32()?;
                let _notification = decoder.bytes()?;
                let _service_type = decoder.u32()?;
                decoder.finish()?;
                Err("Service image foreground Notification bytes have no typed value producer".into())
            }
            SERVICE_HOST_STOP_FOREGROUND => {
                let flags = decoder.u32()?;
                decoder.finish()?;
                context.stop_foreground(flags).map_err(|failure| failure.to_string())
            }
            _ => Err("unknown Service host operation".to_owned()),
        }
    })();
    match result {
        Ok(()) => LIFECYCLE_OK,
        Err(message) => write_host_error(response, &message),
    }
}

/// One Activity instance constructed by the selected package image, not by ActivityThread's
/// Framework Application fallback. H alone calls its lifecycle methods on the app main Looper.
#[allow(dead_code)] // Retained for H/LaunchActivityItem; no synthetic factory caller.
pub(crate) struct NativeImageActivity {
    component: NativeAppImageComponent,
    base: crate::native_activity::ActivityBaseReference,
    operations: ActivityOperationsV4,
    actual_class_name: Vec<u16>,
    crash_origin: NativeImageCrashOrigin,
    // Internal backedge to the launch-created same component capability. Queued/escaping
    // APP captures use its SDK Reference; this weak edge never keeps itself alive.
    callback: std::cell::RefCell<Option<crate::native_activity::ActivityCallbackBinding>>,
    // The actual APP component is main-H owned, not a generic foreign Send/Sync object.
    owner: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[allow(dead_code)] // The complete lifecycle is consumed only after a real launch transaction.
impl NativeImageActivity {
    // Diagnostic correlation with the actual image component release. This is
    // not an Android identity, a lookup key, a callback or an extra owning lease.
    pub(super) fn diagnostic_instance(&self) -> usize { self.component.instance() as usize }

    pub(crate) fn instantiate(loaded: Arc<ProcessLoadedPackage>,
        loaded_packages: Arc<LoadedPackageRegistry>, class_name: &str, payload: &[u8])
        -> Result<Self, ActivityThreadStartupError> {
        let image = loaded.image().map_err(|error|
            ActivityThreadStartupError::from(error.to_string()))?;
        // Instrumentation/AppComponentFactory constructs the actual component before
        // Activity.attach installs any Context. Reverse host ports were not consumed by
        // this Activity contract and must not introduce a pre-constructor readiness check.
        let NativeActivityComponent { component, base, actual_class_name } =
            image.instantiate_activity(class_name, payload)?;
        let operations = Self::component_operations(&component).map_err(ActivityThreadStartupError::from)?;
        Ok(Self { component, base, operations, actual_class_name,
            crash_origin: NativeImageCrashOrigin::new(loaded_packages, image),
            callback: std::cell::RefCell::new(None), owner: std::marker::PhantomData })
    }

    fn component_operations(component: &NativeAppImageComponent)
        -> Result<ActivityOperationsV4, String> {
        let size = std::mem::size_of::<ActivityOperationsV4>() as u32;
        let version = component.interface_abi_version();
        if !matches!(version, ACTIVITY_ABI | ACTIVITY_RELATIVE_FIELDS_ABI)
            || component.interface_struct_size() != size {
            return Err("Native Activity image interface ABI mismatch".to_owned());
        }
        // NativeAppImageComponent::from_ffi has already rejected a null table and keeps
        // the actual image alive. The typed NonNull borrow does not create another owner.
        let operations = unsafe { component.operations().cast::<ActivityOperationsV4>().as_ref() };
        let menu_callbacks = [
            operations.menu.lookup_click.map(|callback| callback as *const c_void),
            operations.menu.invoke_click.map(|callback| callback as *const c_void),
            operations.menu.construct_view.map(|callback| callback as *const c_void),
            operations.menu.construct_provider.map(|callback| callback as *const c_void),
        ];
        let callbacks = [
            operations.dispatch.map(|value| value as *const c_void),
            operations.on_configuration_changed.map(|value| value as *const c_void),
            operations.on_picture_in_picture_mode_changed.map(|value| value as *const c_void),
            operations.on_multi_window_mode_changed.map(|value| value as *const c_void),
            operations.on_apply_theme_resource.map(|value| value as *const c_void),
            operations.on_window_attributes_changed.map(|value| value as *const c_void),
            operations.on_create_view.map(|value| value as *const c_void),
            operations.object_to_string.map(|value| value as *const c_void),
            operations.get_theme.map(|value| value as *const c_void),
            operations.get_resources.map(|value| value as *const c_void),
            operations.get_window_manager.map(|value| value as *const c_void),
            operations.get_base_context.map(|value| value as *const c_void),
            operations.on_create_description.map(|value| value as *const c_void),
            operations.on_create_view_legacy.map(|value| value as *const c_void),
            operations.attach_base_context.map(|value| value as *const c_void),
            operations.on_title_changed.map(|value| value as *const c_void),
            operations.on_top_resumed_activity_changed.map(|value| value as *const c_void),
            operations.is_finishing.map(|value| value as *const c_void),
            operations.is_destroyed.map(|value| value as *const c_void),
            operations.on_content_changed.map(|value| value as *const c_void),
            operations.get_window.map(|value| value as *const c_void),
            operations.on_window_focus_changed.map(|value| value as *const c_void),
            operations.panel_content.map(|value| value as *const c_void),
            operations.options_menu.map(|value| value as *const c_void),
            operations.options_item.map(|value| value as *const c_void),
            operations.on_navigate_up.map(|value| value as *const c_void),
            operations.action_mode_started.map(|value| value as *const c_void),
            operations.action_mode_finished.map(|value| value as *const c_void),
            operations.create_context_menu.map(|value| value as *const c_void),
            operations.context_item.map(|value| value as *const c_void),
            operations.menu_closed.map(|value| value as *const c_void),
            operations.panel_menu.map(|value| value as *const c_void),
            operations.dispatch_touch_event.map(|value| value as *const c_void),
            operations.on_touch_event.map(|value| value as *const c_void),
            operations.on_user_interaction.map(|value| value as *const c_void),
            operations.finish.map(|value| value as *const c_void),
            operations.on_trim_memory.map(|value| value as *const c_void),
        ];
        if operations.struct_size != size || operations.reserved != 0
            || operations.domain != ACTIVITY_DOMAIN
            || callbacks.iter().any(|callback| callback.map_or(true,
                |callback| !component.callback_owned_by_image(callback)))
            || operations.menu.lookup_click.is_some() != operations.menu.invoke_click.is_some()
            || menu_callbacks.into_iter().flatten().any(|callback| !component.callback_owned_by_image(callback))
            || operations.action_mode_starting.is_some_and(|callback|
                !component.callback_owned_by_image(callback as *const c_void))
            || operations.create_declared_view.map_or(false,
                |callback| !component.callback_owned_by_image(callback as *const c_void))
            || operations.create_panel_view.map_or(false,
                |callback| !component.callback_owned_by_image(callback as *const c_void))
            || operations.create_declared_fragment.map_or(false,
                |callback| !component.callback_owned_by_image(callback as *const c_void))
            || operations.inflation.map_or(false,
                |callback| !component.callback_owned_by_image(callback as *const c_void))
            || [operations.dispatch_key_event, operations.on_key_down, operations.on_key_up, operations.dispatch_key_shortcut_event]
                .into_iter().flatten().any(|callback| !component.callback_owned_by_image(callback as *const c_void))
            || operations.on_key_shortcut.is_some_and(|callback|
                !component.callback_owned_by_image(callback as *const c_void))
            || operations.on_new_intent.is_some_and(|callback|
                !component.callback_owned_by_image(callback as *const c_void))
            || operations.retain_non_configuration_instance.is_some_and(|callback|
                !component.callback_owned_by_image(callback as *const c_void))
            || operations.on_back_pressed.is_some_and(|callback|
                !component.callback_owned_by_image(callback as *const c_void)) {
            return Err("Native Activity image interface failed ownership validation".to_owned());
        }
        Ok(*operations)
    }

    pub(crate) fn base_reference(&self) -> crate::native_activity::ActivityBaseReference {
        self.base.clone()
    }

    /// Called once on the actual launch local, before attach or theme can call the APP.
    /// H later retains this same capability alongside this same Rc at original publication;
    /// it does not manufacture a second component capability by reading r.activity early.
    /// # Safety
    /// Invoke once on this same component's original launch/main owner; keep
    /// its Rc/image retained through callback construction, failure and release.
    pub(crate) unsafe fn launch_callback_reference(self: &std::rc::Rc<Self>)
        -> Result<crate::native_activity::ActivityCallbackReference, native_handler_runtime::CallbackFailure> {
        let component: std::rc::Rc<dyn crate::native_activity::ActivityCallbacks> = self.clone();
        let callback = crate::native_activity::ActivityCallbackReference::new(self.base.clone(), component)?;
        assert!(self.callback.borrow().is_none(), "launch creates one Activity capability");
        *self.callback.borrow_mut() = Some(callback.inward_binding());
        Ok(callback)
    }

    pub(crate) fn on_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>)
        -> Result<(), ActivityThreadStartupError> {
        // Activity.performCreate chooses the two-argument override only for a non-null
        // persistentState, not solely because ActivityInfo.isPersistable is true.
        self.invoke(ACTIVITY_ON_CREATE, state, persistent_state, persistent_state.is_some())
    }
    pub(crate) fn on_start(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_START, None, None, false)
    }
    pub(crate) fn on_restart(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_RESTART, None, None, false)
    }
    pub(crate) fn on_save_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_SAVE_INSTANCE_STATE, state, persistent, persistent_overload)
    }
    pub(crate) fn on_restore_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_RESTORE_INSTANCE_STATE, state, persistent, persistent_overload)
    }
    pub(crate) fn on_resume(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_RESUME, None, None, false)
    }
    pub(crate) fn on_pause(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_PAUSE, None, None, false)
    }
    pub(crate) fn on_stop(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_STOP, None, None, false)
    }
    pub(crate) fn on_destroy(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_DESTROY, None, None, false)
    }

    pub(crate) fn on_post_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>,
        persistent_overload: bool) -> Result<(), ActivityThreadStartupError> {
        // Instrumentation's original callActivityOnPostCreate overload is explicit and can
        // select the persistent overload even when its PersistableBundle argument is null.
        self.invoke(ACTIVITY_ON_POST_CREATE, state, persistent_state, persistent_overload)
    }

    pub(crate) fn on_post_resume(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_POST_RESUME, None, None, false)
    }

    pub(crate) fn on_state_not_saved(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_STATE_NOT_SAVED, None, None, false)
    }

    pub(crate) fn on_enter_animation_complete(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_ENTER_ANIMATION_COMPLETE, None, None, false)
    }

    pub(crate) fn on_attached_to_window(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_ATTACHED_TO_WINDOW, None, None, false)
    }
    pub(crate) fn on_detached_from_window(&self) -> Result<(), ActivityThreadStartupError> {
        self.invoke(ACTIVITY_ON_DETACHED_FROM_WINDOW, None, None, false)
    }
    pub(crate) fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), ActivityThreadStartupError> {
        let failure = unsafe { self.operations.on_window_focus_changed.unwrap()(
            self.component.instance(), has_focus) };
        self.callback_result(failure)
    }

    pub(crate) fn on_top_resumed_activity_changed(&self, is_top_resumed: bool)
        -> Result<(), ActivityThreadStartupError> {
        let failure = unsafe { self.operations.on_top_resumed_activity_changed.unwrap()(
            self.component.instance(), is_top_resumed) };
        self.callback_result(failure)
    }

    pub(crate) fn is_finishing(&self) -> Result<bool, ActivityThreadStartupError> {
        let mut value = false;
        let failure = unsafe { self.operations.is_finishing.unwrap()(
            self.component.instance(), &mut value) };
        self.callback_result(failure)?;
        Ok(value)
    }

    pub(crate) fn is_destroyed(&self) -> Result<bool, ActivityThreadStartupError> {
        let mut value = false;
        let failure = unsafe { self.operations.is_destroyed.unwrap()(
            self.component.instance(), &mut value) };
        self.callback_result(failure)?;
        Ok(value)
    }

    /// Original ComponentCallbacks argument, retaining the same mutable Configuration object.
    /// No field borrow survives the APP callback or its possible synchronous super call.
    pub(crate) fn on_configuration_changed(&self,
        configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), ActivityThreadStartupError> {
        let argument = configuration.sdk_reference();
        let failure = unsafe { self.operations.on_configuration_changed.unwrap()(
            self.component.instance(), &argument) };
        self.callback_result(failure)
    }

    pub(crate) fn on_moved_to_display(&self, _display_id: i32,
        _configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), ActivityThreadStartupError> {
        // No selected APP consumer or legal C surface exists for this hidden
        // override. Keep the original platform dispatcher, not a successful thunk.
        Err(ActivityThreadStartupError::from("Activity.onMovedToDisplay APP override is unpaired"))
    }

    pub(crate) fn on_picture_in_picture_mode_changed(&self, value: bool,
        configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), ActivityThreadStartupError> {
        let argument = configuration.sdk_reference();
        let failure = unsafe { self.operations.on_picture_in_picture_mode_changed.unwrap()(
            self.component.instance(), value, &argument) };
        self.callback_result(failure)
    }

    pub(crate) fn on_multi_window_mode_changed(&self, value: bool,
        configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), ActivityThreadStartupError> {
        let argument = configuration.sdk_reference();
        let failure = unsafe { self.operations.on_multi_window_mode_changed.unwrap()(
            self.component.instance(), value, &argument) };
        self.callback_result(failure)
    }

    pub(crate) fn on_apply_theme_resource(&self,
        theme: &native_system_resources_client::Theme, resource: u32, first: bool)
        -> Result<(), ActivityThreadStartupError> {
        let failure = unsafe { self.operations.on_apply_theme_resource.unwrap()(
            self.component.instance(), theme, resource, first) };
        self.callback_result(failure)
    }

    fn object_to_string(&self) -> Result<Option<Vec<u16>>, ActivityThreadStartupError> {
        // A synchronous value-copy at the original text consumer. The actual APP and image
        // stay live throughout both the String read and the original failure adoption.
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn append(context: *mut c_void, units: *const u16, length: usize) {
            if length != 0 {
                (*context.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(units, length));
            }
        }
        let mut value = Vec::new();
        let mut present = false;
        let failure = unsafe { self.operations.object_to_string.unwrap()(
            self.component.instance(), &mut present,
            (&mut value as *mut Vec<u16>).cast(), append) };
        self.callback_result(failure)?;
        if !present && !value.is_empty() {
            return Err(ActivityThreadStartupError::from("invalid Object.toString nullable output"));
        }
        Ok(present.then_some(value))
    }

    /// The actual component's virtual Context.getTheme. A failed override may have already
    /// transferred a Theme; release that partial lease before adopting its original failure.
    /// A successful result must be the final Framework Theme's own SDK reference protocol.
    fn theme(&self) -> Result<Option<native_system_resources_client::Theme>, ActivityThreadStartupError> {
        let mut result = FfiActivityThemeResultV2::new(None);
        let failure = unsafe { self.operations.get_theme.unwrap()(
            self.component.instance(), &mut result) };
        unsafe { result.take(failure, ActivityThreadStartupError::from,
            || ActivityThreadStartupError::from("invalid Context.getTheme owned result"),
            || ActivityThreadStartupError::from("Context.getTheme returned a foreign Theme object")) }
    }

    /// The same component's actual Context.getResources. Null is a virtual return, not
    /// success through a fallback system Resources; the consuming original call site
    /// performs its own dereference. An owned partial result is released before sameCF.
    fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, ActivityThreadStartupError> {
        activity_resources_result(self.operations.get_resources.unwrap(), self.component.instance())
    }

    /// Borrows the same mutable LayoutParams SDK object, never its atomic/mutex Rust layout.
    pub(crate) fn on_window_attributes_changed(&self,
        attributes: &crate::native_window::WindowAttributesReference)
        -> Result<(), ActivityThreadStartupError> {
        let attributes = unsafe {
            native_window_layout_params_sdk::LayoutParams::from_owned_reference(attributes.as_reference())
        };
        let failure = unsafe { self.operations.on_window_attributes_changed.unwrap()(
            self.component.instance(), &attributes) };
        self.callback_result(failure)
    }

    /// Factory2's nullable parent/result are distinct from a failed callback. The original
    /// Context and AttributeSet references are borrowed during the actual calling thread.
    pub(crate) fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>,
        name: Option<&[u16]>, context: Option<&crate::native_view::object_abi::ConstructorContext>,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>)
        -> Result<Option<NativeImageViewLease>, ActivityThreadStartupError> {
        let mut result = FfiActivityViewResultV2 {
            struct_size: std::mem::size_of::<FfiActivityViewResultV2>() as u32,
            present: 0,
            view: FfiActivityBaseReference::empty(),
        };
        let failure = unsafe { self.operations.on_create_view.unwrap()(
            self.component.instance(), parent.map_or(std::ptr::null(), |value| value),
            name.map_or(std::ptr::null(), |name| name.as_ptr()), name.map_or(0, |name| name.len()),
            context.map_or(std::ptr::null(), |context| context),
            attributes.map_or(std::ptr::null(), |attributes| attributes), &mut result) };
        self.create_view_result(result, failure)
    }

    /// Actual three-argument override, with the same synchronous nullable View result
    /// and failure-prefix ownership as Factory2. It never falls back to a null result.
    fn on_create_view_legacy(&self, name: Option<&[u16]>,
        context: Option<&native_application_abi::Reference>,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>)
        -> Result<Option<NativeImageViewLease>, ActivityThreadStartupError> {
        let mut result = FfiActivityViewResultV2 {
            struct_size: std::mem::size_of::<FfiActivityViewResultV2>() as u32,
            present: 0,
            view: FfiActivityBaseReference::empty(),
        };
        let context = context.map(|context| unsafe {
            native_application_abi::ContextArgument::borrow_from_owner(context)
        });
        let failure = unsafe { self.operations.on_create_view_legacy.unwrap()(
            self.component.instance(), name.map_or(std::ptr::null(), |name| name.as_ptr()),
            name.map_or(0, |name| name.len()), context.map_or(std::ptr::null(), |context| context),
            attributes.map_or(std::ptr::null(), |attributes| attributes), &mut result) };
        self.create_view_result(result, failure)
    }

    fn create_view_result(&self, result: FfiActivityViewResultV2, failure: *mut c_void)
        -> Result<Option<NativeImageViewLease>, ActivityThreadStartupError> {
        // A producer may transfer an object before failing. Dispose that partial output while
        // this exact component/image remains alive; do not replace its original exception.
        let empty = result.view.is_empty();
        let view = unsafe { result.view.take() };
        if !failure.is_null() {
            drop(view);
            return self.callback_result(failure).map(|_| None);
        }
        let valid = result.struct_size == std::mem::size_of::<FfiActivityViewResultV2>() as u32
            && match result.present {
                0 => empty,
                1 => view.is_some(),
                _ => false,
            };
        if !valid {
            drop(view);
            return Err(ActivityThreadStartupError::from("invalid Activity.onCreateView owned result"));
        }
        Ok(view.map(|reference| NativeImageViewLease { reference }))
    }

    fn callback_result(&self, failure: *mut c_void) -> Result<(), ActivityThreadStartupError> {
        if failure.is_null() { return Ok(()); }
        let failure = unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) };
        Err(ActivityThreadStartupError::from(failure))
    }

    /// Immutable metadata copied from this factory's actual concrete instance type.
    pub(crate) fn actual_class_name(&self) -> &[u16] { &self.actual_class_name }

    pub(super) fn is_settings_fallback_home(&self) -> bool {
        "com.android.settings.FallbackHome".encode_utf16().eq(self.actual_class_name().iter().copied())
    }

    pub(crate) fn local_class_name(&self)
        -> Result<String, native_handler_runtime::CallbackFailure> { self.base.local_class_name() }

    fn reference_result(&self, getter: FfiActivityReferenceGetterV2)
        -> Result<Option<native_application_abi::Reference>, ActivityThreadStartupError> {
        let mut result = FfiActivityReferenceResultV2 {
            struct_size: std::mem::size_of::<FfiActivityReferenceResultV2>() as u32,
            present: 0,
            reference: FfiActivityBaseReference::empty(),
        };
        let failure = unsafe { getter(self.component.instance(), &mut result) };
        let empty = result.reference.is_empty();
        let reference = unsafe { result.reference.take() };
        if !failure.is_null() {
            // Release any real partial output before the original failure crosses the image.
            drop(reference);
            return self.callback_result(failure).map(|_| None);
        }
        let valid = result.struct_size == std::mem::size_of::<FfiActivityReferenceResultV2>() as u32
            && match result.present {
                0 => empty,
                1 => reference.is_some(), _ => false,
            };
        if !valid {
            drop(reference);
            return Err(ActivityThreadStartupError::from("invalid Activity getter owned result"));
        }
        Ok(reference)
    }

    fn invoke(&self, operation: u32, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>,
        persistent_overload: bool)
        -> Result<(), ActivityThreadStartupError> {
        let binding = self.callback.borrow().clone().ok_or_else(||
            ActivityThreadStartupError::from("Activity lifecycle precedes its original factory component pairing"))?;
        let callback = binding.retain().map_err(ActivityThreadStartupError::from)?;
        let activity = unsafe {
            native_application_abi::ActivityCallbackArgument::from_owner_reference(callback.as_reference())
        };
        // Borrow the same owner-issued Bundle objects, not raw owner handles cast
        // as Reference. Both local leases cover dispatch and the APP return path.
        let state = state.map(|state| unsafe {
            native_application_abi::ActivitySavedState::from_owner_reference(state.as_reference())
        });
        let persistent_state = persistent_state.map(|state| unsafe {
            native_application_abi::ActivityPersistentState::from_owner_reference(state.as_reference())
        });
        let request = FfiActivityLifecycleRequestV2 {
            struct_size: std::mem::size_of::<FfiActivityLifecycleRequestV2>() as u32,
            operation,
            state: state.as_ref().map_or(std::ptr::null(), |state| state),
            persistent_state: persistent_state.as_ref().map_or(std::ptr::null(), |state| state),
            persistent_overload, activity: &activity,
        };
        invoke_activity_lifecycle_v2(&self.component, self.operations.dispatch.unwrap(), &request)
            .map_err(ActivityThreadStartupError::from)
    }
}

/// Resource-only capability of the same checked APP callback. Its raw instance
/// borrow is rooted by CallbackLease's main-local component field; this does not
/// borrow the Rc facade or grant access to any other Activity operation.
struct ImageActivityResourcesGetter {
    instance: usize,
    getter: FfiActivityGetResourcesV2,
}
impl crate::native_activity::ActivityResourcesGetter for ImageActivityResourcesGetter {
    fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, native_handler_runtime::CallbackFailure> {
        activity_resources_result(self.getter, self.instance as *mut c_void)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
}

// The same result parser serves both main-local virtual calls and the resource-
// only Binder getter, including partial outputs and original callback failures.
fn activity_resources_result(getter: FfiActivityGetResourcesV2,
    instance: *mut c_void) -> Result<Option<native_system_resources_client::Resources>, ActivityThreadStartupError> {
    let mut result = FfiActivityResourcesResultV2::new(None);
    let failure = unsafe { getter(instance, &mut result) };
    unsafe { result.take(failure, ActivityThreadStartupError::from,
        || ActivityThreadStartupError::from("invalid Context.getResources owned result"),
        || ActivityThreadStartupError::from("Context.getResources returned a foreign Resources object")) }
}

/// Factory2's actual owned SDK object. Its code is process-resident.
#[derive(Clone)]
pub(crate) struct NativeImageViewLease { reference: native_application_abi::Reference }

impl NativeImageViewLease {
    #[allow(dead_code)] // Factory2's raw SDK reader is not yet part of the typed Launch consumer.
    pub(crate) fn borrowed_reference(&self) -> &native_application_abi::Reference {
        &self.reference
    }

    /// Adopt the same actual Factory2 return through the shared View issuer.
    fn into_inflated_view(self) -> Result<crate::native_layout_inflater::InflatedViewReference,
        native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_layout_inflater::InflatedViewReference::new(self.reference) }
    }
}

// The actual APP reader is the original private Factory2 producer. The local capability
// holds this very Rc component during calls/escaped inflater leases, including before
// ActivityThread's later r.activity publication; no Send/Sync cast or Record shadow exists.
impl crate::native_activity::ActivityCallbacks for NativeImageActivity {
    fn activity_code_source(&self) -> native_application_abi::SourceLease {
        native_application_abi::SourceLease::Rust(self.crash_origin.image.clone())
    }

    fn menu_operations(&self) -> crate::native_activity_client::image_abi::MenuOperations<
        crate::native_view::object_abi::ConstructorContext> {
        self.operations.menu
    }

    fn menu_instance(&self) -> *const c_void {
        self.component.instance().cast_const()
    }

    fn overrides_primary_action_mode(&self) -> bool {
        self.operations.action_mode_starting.is_some()
    }

    fn on_window_starting_action_mode(&self, request: &crate::native_toolbar::action_mode::abi::Starting<'_>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>,
            native_handler_runtime::CallbackFailure> {
        let Some(start) = self.operations.action_mode_starting else { return Ok(None); };
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { start(self.component.instance(), request, &mut present, output.as_mut_ptr()) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        if present {
            let mode = unsafe { output.assume_init() };
            crate::native_toolbar::action_mode::sdk::receive(&mode).map(Some)
        } else {
            Ok(None)
        }
    }

    fn on_new_intent(&self, intent: &native_application_abi::Reference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let Some(callback) = self.operations.on_new_intent else { return Ok(()); };
        let failure = unsafe { callback(self.component.instance(), intent) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.dispatch_activity_key(event, self.operations.dispatch_key_event,
            crate::native_activity::ActivityBaseReference::super_dispatch_key_event)
    }

    fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.dispatch_activity_key(event, self.operations.dispatch_key_shortcut_event,
            crate::native_activity::ActivityBaseReference::super_dispatch_key_shortcut_event)
    }

    fn on_key_shortcut(&self, code: i32, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let Some(callback) = self.operations.on_key_shortcut else {
            return unsafe { self.base.super_on_key_shortcut(code, event) };
        };
        let mut handled = false;
        let failure = unsafe { callback(self.component.instance(), code, std::ptr::from_ref(event).cast(), &mut handled) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(handled)
    }

    fn on_key_down(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.dispatch_activity_key(event, self.operations.on_key_down,
            crate::native_activity::ActivityBaseReference::super_on_key_down)
    }

    fn on_key_up(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.dispatch_activity_key(event, self.operations.on_key_up,
            crate::native_activity::ActivityBaseReference::super_on_key_up)
    }

    fn on_back_pressed(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let callback = self.operations.on_back_pressed.ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "Activity.onBackPressed ActivityClient receiver")))?;
        let failure = unsafe { callback(self.component.instance()) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut handled = false;
        let failure = unsafe { self.operations.dispatch_touch_event.unwrap()(self.component.instance(),
            (event as *const crate::native_motion_event::MotionEvent).cast(), &mut handled) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(handled)
    }
    fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut handled = false;
        let failure = unsafe { self.operations.on_touch_event.unwrap()(self.component.instance(),
            (event as *const crate::native_motion_event::MotionEvent).cast(), &mut handled) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(handled)
    }
    fn on_user_interaction(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.on_user_interaction.unwrap()(self.component.instance()) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_picture_in_picture_requested(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.invoke(ACTIVITY_ON_PICTURE_IN_PICTURE_REQUESTED, None, None, false)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_user_leave_hint(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.invoke(ACTIVITY_ON_USER_LEAVE_HINT, None, None, false)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn finish(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.finish.unwrap()(self.component.instance()) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn inflation_callbacks(&self)->Result<Option<Arc<dyn crate::native_activity::ActivityInflationCallbacks>>,
        native_handler_runtime::CallbackFailure>{
        let Some(issue)=self.operations.inflation else{return Ok(None)};
        let mut output=std::mem::MaybeUninit::uninit();
        let failure=unsafe{issue(self.component.instance(),output.as_mut_ptr())};
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        let operations=unsafe{output.assume_init()};
        let valid=operations.struct_size==std::mem::size_of::<crate::native_activity::inflation_abi::Inflation>()as u32
            &&operations.version==2&&!operations.instance.as_ptr().is_null()
            &&[operations.instance.as_reference().retain_operation() as *const c_void,operations.instance.as_reference().release_operation() as *const c_void,
                operations.factory as *const c_void,operations.declared as *const c_void]
                .iter().all(|callback|self.component.callback_owned_by_image(*callback));
        if !valid{
            drop(operations);
            return Err(ActivityThreadStartupError::from("invalid typed resident Activity inflation metadata").into_callback_failure());
        }
        Ok(Some(Arc::new(ImageActivityInflation{operations})))
    }
    fn instantiate_fragment(&self,name:&[u16],context:&crate::native_view::object_abi::ConstructorContext)
        ->Result<Arc<crate::native_fragment::object::Fragment>,native_handler_runtime::CallbackFailure>{
        let construct=self.operations.create_declared_fragment.ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "actual LoadedApk has no paired Fragment constructor")))?;
        // The existing owned-reference wire shape is not a View instanceof
        // declaration. The real Fragment issuer is checked while image lives.
        let mut result=FfiActivityViewResultV2{struct_size:std::mem::size_of::<FfiActivityViewResultV2>()as u32,
            present:0,view:FfiActivityBaseReference::empty()};
        let failure=unsafe{construct(self.component.instance(),name.as_ptr(),name.len(),context,&mut result)};
        let result=self.create_view_result(result,failure).map_err(ActivityThreadStartupError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe{crate::native_fragment::sdk_owner::acquire(&result.reference)}

    }
    fn create_declared_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &native_system_resources_client::XmlParserSdkView)
        -> Result<Option<crate::native_view::DeclaredViewResult>, native_handler_runtime::CallbackFailure> {
        let Some(construct) = self.operations.create_declared_view else { return Ok(None); };
        let mut result = FfiActivityViewResultV2 {
            struct_size: std::mem::size_of::<FfiActivityViewResultV2>() as u32, present: 0,
            view: FfiActivityBaseReference::empty(),
        };
        let failure = unsafe { construct(self.component.instance(), name.as_ptr(), name.len(),
            context, attributes, &mut result) };
        self.create_view_result(result, failure).map(|result| result.map(|view|
            crate::native_view::DeclaredViewResult { object: view.reference }))
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn actual_class_name(&self) -> &[u16] { &self.actual_class_name }
    fn attach_base_context(&self,
        context: Option<&crate::native_context_theme_wrapper::BaseContextReference>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let reference = context.map(crate::native_context_theme_wrapper::BaseContextReference::as_reference);
        let context = reference.as_ref().map(|reference| unsafe {
            native_application_abi::ContextArgument::borrow_from_owner(reference)
        });
        let failure = unsafe { self.operations.attach_base_context.unwrap()(
            self.component.instance(), context.map_or(std::ptr::null(), |value| value)) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_create(self, state, persistent_state)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_start(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_start(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_restart(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_restart(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_save_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_save_instance_state(self, state, persistent, persistent_overload)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_restore_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_restore_instance_state(self, state, persistent, persistent_overload)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_resume(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_resume(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_pause(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_pause(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_stop(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_stop(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_destroy(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_destroy(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn retain_non_configuration_instance(&self) -> Result<Option<native_application_abi::Reference>,
        native_handler_runtime::CallbackFailure> {
        if let Some(getter) = self.operations.retain_non_configuration_instance {
            return self.reference_result(getter).map_err(ActivityThreadStartupError::into_callback_failure);
        }
        // Activity's inherited callback returns null. A component only
        // publishes this entry when it overrides that original method.
        Ok(None)
    }
    fn on_post_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>,
        persistent_overload: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_post_create(self, state, persistent_state, persistent_overload)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_post_resume(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_post_resume(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_trim_memory(&self, level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.on_trim_memory.unwrap()(self.component.instance(), level) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
    fn on_enter_animation_complete(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_enter_animation_complete(self)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_attached_to_window(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_attached_to_window(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_detached_from_window(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_detached_from_window(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_window_focus_changed(self, has_focus)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_state_not_saved(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_state_not_saved(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_top_resumed_activity_changed(&self, is_top_resumed: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_top_resumed_activity_changed(self, is_top_resumed)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn is_finishing(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        NativeImageActivity::is_finishing(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn is_destroyed(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        NativeImageActivity::is_destroyed(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn get_window_manager(&self)
        -> Result<Option<native_application_abi::Reference>, native_handler_runtime::CallbackFailure> {
        self.reference_result(self.operations.get_window_manager.unwrap())
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn get_base_context(&self)
        -> Result<Option<native_application_abi::Reference>, native_handler_runtime::CallbackFailure> {
        self.reference_result(self.operations.get_base_context.unwrap())
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn get_window(&self)
        -> Result<Option<native_application_abi::Reference>, native_handler_runtime::CallbackFailure> {
        self.reference_result(self.operations.get_window.unwrap())
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_create_description(&self)
        -> Result<Option<native_application_abi::Reference>, native_handler_runtime::CallbackFailure> {
        self.reference_result(self.operations.on_create_description.unwrap())
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn on_title_changed(&self, title: Option<&[u16]>, color: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.on_title_changed.unwrap()(
            self.component.instance(), title.map_or(std::ptr::null(), |title| title.as_ptr()),
            title.map_or(0, |title| title.len()), color) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn panel_content(&self, prepare: bool, feature: i32, view: Option<&crate::native_view::ViewReference>,
        menu: &crate::native_menu::MenuBuilder) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let reference = crate::native_menu::export_menu(menu.own_reference()?)?;
        let view = view.cloned().map(crate::native_view::object_owner::result);
        let mut output = false;
        let failure = unsafe { self.operations.panel_content.unwrap()(
            self.component.instance(), prepare, feature, view.as_ref(), &reference, &mut output)
        };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(output)
    }
    fn options_menu(&self, prepare: bool, menu: &crate::native_menu::MenuBuilder)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let menu = crate::native_menu::export_menu(menu.own_reference()?)?;
        let mut output = false;
        let failure = unsafe { self.operations.options_menu.unwrap()(
            self.component.instance(), prepare, &menu, &mut output)
        };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(output)
    }
    fn create_panel_view(&self, feature: i32)
        -> Result<Option<crate::native_view::ViewReference>, native_handler_runtime::CallbackFailure> {
        let Some(create) = self.operations.create_panel_view else { return Ok(None); };
        let mut result = FfiActivityViewResultV2 {
            struct_size: std::mem::size_of::<FfiActivityViewResultV2>() as u32, present: 0,
            view: FfiActivityBaseReference::empty(),
        };
        let failure = unsafe { create(self.component.instance(), feature, &mut result) };
        let result = self.create_view_result(result, failure)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        result.map(|view| unsafe {
            crate::native_view::ViewReference::acquire_from_reference(&view.reference)?
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
        }).transpose()
    }
    fn options_item(&self, item: &Arc<crate::native_menu::MenuItem>) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let reference = crate::native_menu::export_item(item.clone())?;
        let mut output = false;
        let failure = unsafe { self.operations.options_item.unwrap()(self.component.instance(), &reference, &mut output) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(output)
    }
    fn create_context_menu(&self, menu: &crate::native_menu::MenuBuilder, view: &crate::native_view::ViewReference,
        info: Option<&Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let menu = crate::native_menu::export_menu(menu.own_reference()?)?;
        let view = crate::native_view::object_owner::result(view.clone());
        let info = info.map(|info| info.export()).transpose()?;
        let failure = unsafe { self.operations.create_context_menu.unwrap()(self.component.instance(), &menu, &view, info.as_ref()) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn context_item(&self, item: &Arc<crate::native_menu::MenuItem>) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let reference = crate::native_menu::export_item(item.clone())?;
        let mut output = false;
        let failure = unsafe { self.operations.context_item.unwrap()(self.component.instance(), &reference, &mut output) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(output)
    }
    fn menu_closed(&self, context: bool, menu: Option<&crate::native_menu::MenuBuilder>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let menu = menu.map(|menu| crate::native_menu::export_menu(menu.own_reference()?)).transpose()?;
        let failure = unsafe {
            self.operations.menu_closed.unwrap()(self.component.instance(), context, menu.as_ref())
        };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn panel_menu(&self, opening: bool, feature: i32, menu: Option<&crate::native_menu::MenuBuilder>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let menu = menu.map(|menu| crate::native_menu::export_menu(menu.own_reference()?)).transpose()?;
        let mut accepted = false;
        let failure = unsafe {
            self.operations.panel_menu.unwrap()(
                self.component.instance(), opening, feature, menu.as_ref(), &mut accepted)
        };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(accepted)
    }
    fn on_navigate_up(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut output = false;
        let failure = unsafe { self.operations.on_navigate_up.unwrap()(self.component.instance(), &mut output) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(output)
    }
    fn action_mode_started(&self, mode: &native_application_abi::Reference, member: &native_application_abi::Reference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.action_mode_started.unwrap()(self.component.instance(), mode, member) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn action_mode_finished(&self, mode: &native_application_abi::Reference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.action_mode_finished.unwrap()(self.component.instance(), mode) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn object_to_string(&self) -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        NativeImageActivity::object_to_string(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn theme(&self) -> Result<Option<native_system_resources_client::Theme>,
        native_handler_runtime::CallbackFailure> {
        NativeImageActivity::theme(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    fn resources(&self) -> Result<Option<native_system_resources_client::Resources>,
        native_handler_runtime::CallbackFailure> {
        NativeImageActivity::resources(self).map_err(ActivityThreadStartupError::into_callback_failure)
    }
    unsafe fn thread_safe_resources_getter(&self) -> Box<dyn crate::native_activity::ActivityResourcesGetter> {
        // This actual factory's getResources callback must honor the resource-
        // only calling-thread contract; all other operations remain main-local.
        Box::new(ImageActivityResourcesGetter { instance: self.component.instance() as usize,
            getter: self.operations.get_resources.unwrap() })
    }
    fn on_apply_theme_resource(&self, theme: &native_system_resources_client::Theme,
        resource: u32, first: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_apply_theme_resource(self, theme, resource, first)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_window_attributes_changed(&self, attributes: &crate::native_window::WindowAttributesReference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        NativeImageActivity::on_window_attributes_changed(self, attributes)
            .map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_content_changed(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { self.operations.on_content_changed.unwrap()(self.component.instance()) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)
    }

    fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: Option<&[u16]>,
        context: Option<&crate::native_view::object_abi::ConstructorContext>, attributes: Option<&native_system_resources_client::XmlParserSdkView>)
        -> Result<Option<crate::native_layout_inflater::InflatedViewReference>, native_handler_runtime::CallbackFailure> {
        let view = NativeImageActivity::on_create_view(self, parent, name, context, attributes)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        view.map(NativeImageViewLease::into_inflated_view).transpose()
    }

    fn on_create_view_legacy(&self, name: Option<&[u16]>, context: Option<&native_application_abi::Reference>,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>)
        -> Result<Option<crate::native_layout_inflater::InflatedViewReference>, native_handler_runtime::CallbackFailure> {
        let view = NativeImageActivity::on_create_view_legacy(self, name, context, attributes)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        view.map(NativeImageViewLease::into_inflated_view).transpose()
    }
}

impl NativeImageActivity {
    fn dispatch_activity_key(&self, event: &crate::native_key_event::KeyEvent, callback: Option<FfiActivityKeyEvent>,
        inherited: unsafe fn(&crate::native_activity::ActivityBaseReference, &crate::native_key_event::KeyEvent)
            -> Result<bool, native_handler_runtime::CallbackFailure>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let Some(callback) = callback else { return unsafe { inherited(&self.base, event) }; };
        let mut handled = false;
        let failure = unsafe { callback(self.component.instance(),
            (event as *const crate::native_key_event::KeyEvent).cast(), &mut handled) };
        self.callback_result(failure).map_err(ActivityThreadStartupError::into_callback_failure)?;
        Ok(handled)
    }
}

struct NativeImageService {
    // One original component allocation. Reentrant IME virtual calls do not
    // borrow the resident Box<dyn NativeService>'s mutable lifecycle envelope.
    callback: ServiceImageCallbackReference,
    identity_hash_code: i32,
    class_identity: native_service_context_client::ServiceClassIdentity,
    abstract_input_method: Option<Arc<crate::native_abstract_input_method_service::AbstractInputMethodService>>,
    wallpaper_service: Option<Arc<crate::native_wallpaper_service::WallpaperService>>,
    wallpaper_virtual: Option<WallpaperServiceImageCallbackReference>,
}
struct ServiceConstructorProjections {
    identity: native_service_context_client::ServiceClassIdentity,
    identity_hash_code: i32,
    abstract_input_method: Option<Arc<crate::native_abstract_input_method_service::AbstractInputMethodService>>,
    wallpaper_service: Option<Arc<crate::native_wallpaper_service::WallpaperService>>,
    wallpaper_virtual: Option<WallpaperServiceImageCallbackReference>,
}
struct NativeImageServiceBody {
    component: NativeAppImageComponent,
    // Original Service.mApplication, selected by the same package before
    // construction. Its AT publication retains that LoadedApk's image even for
    // the Framework default Application. Release follows component destruction.
    application: native_application_abi::Reference,
    source_binding: native_application_abi::SourceBinding,
    dispatch: FfiLifecycleDispatchV2,
    typed_dispatch: FfiServiceLifecycleDispatchV3,
    context: Box<NativeServiceContext>,
    crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    crash_origin: NativeImageCrashOrigin,
}

/// Opaque ownership of the SAME Service image component on its original main H.
/// This is a callback/code lease, not another Service object or mutable state row.
#[derive(Clone)]
pub struct ServiceImageCallbackReference {
    component: crate::native_handler_runtime_owner::MainQueueLocalLease<NativeImageServiceBody>,
}

/// Wallpaper's two actual virtuals are not main-thread lifecycle dispatches.
/// This clone retains only the APP's weak binding and its actual image. Calls
/// arrive under the resident ServiceRecord's separately acquired strong root.
/// The binding is released before the final image lease can leave this object.
#[derive(Clone)]
pub struct WallpaperServiceImageCallbackReference {
    virtuals: native_wallpaper_service_sdk::ServiceVirtualReference,
    provenance: Arc<super::native_image::NativeAppImageCallbackProvenance>,
    image: Arc<NativeAppImageHandle>,
}

/// One actual returned CanvasEngine class, not its enclosing Service. Keeping
/// code last covers every foreign class-field release, including rejection.
pub(crate) struct WallpaperEngineImageCallbackReference {
    subclass: native_wallpaper_service_sdk::EngineSubclassReference,
    image: Arc<NativeAppImageHandle>,
}
impl WallpaperEngineImageCallbackReference {
    pub(crate) fn into_subclass_and_source(self)
        -> (native_wallpaper_service_sdk::EngineSubclassReference,
            native_application_abi::SourceLease) {
        (self.subclass, native_application_abi::SourceLease::Rust(self.image))
    }
}
impl WallpaperServiceImageCallbackReference {
    /// The caller holds the actual component/image while this synchronous
    /// borrowed table is validated, then retains exactly its weak binding.
    pub(crate) unsafe fn from_borrowed(component: &NativeAppImageComponent,
        image: &Arc<NativeAppImageHandle>,
        raw: *const native_wallpaper_service_sdk::ServiceVirtualReference)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let result = (|| {
            if raw.is_null() { return Err(diagnostic_failure(
                "WallpaperService constructor virtuals are absent".into())); }
            let header = raw.cast::<u32>();
            if std::ptr::read_unaligned(header)
                != std::mem::size_of::<native_wallpaper_service_sdk::ServiceVirtualReference>() as u32
                || std::ptr::read_unaligned(header.add(1)) != 0 {
                return Err(diagnostic_failure("WallpaperService virtual receipt is unpaired".into()));
            }
            let virtuals = &*raw;
            if virtuals.binding.as_ptr().is_null() || [
                virtuals.binding.as_reference().retain_operation() as *const c_void,
                virtuals.binding.as_reference().release_operation() as *const c_void,
                virtuals.provide_engine_looper as *const c_void,
                virtuals.create_engine as *const c_void,
            ].into_iter().any(|callback| !component.callback_owned_by_image(callback)) {
                return Err(diagnostic_failure(
                    "WallpaperService virtual callback failed image ownership validation".into()));
            }
            Ok(Self { virtuals: virtuals.clone(),
                provenance: Arc::new(component.callback_provenance()), image: image.clone() })
        })();
        result
    }

    /// Runs on the original supplied worker without borrowing the lifecycle Rc.
    /// An actual nullable onProvideEngineLooper result remains nullable.
    pub(crate) unsafe fn provide_engine_looper(&self)
        -> Result<Option<native_handler_runtime::MessageQueue>, native_handler_runtime::CallbackFailure> {
        let mut present = false;
        let mut queue = std::ptr::null();
        let original = (self.virtuals.provide_engine_looper)(
            self.virtuals.binding.as_ptr(), &mut present, &mut queue);
        if !original.is_null() { return Err(native_handler_runtime::CallbackFailure::
            from_owned_handle(original)); }
        if !present { return Ok(None); }
        if queue.is_null() { return Err(diagnostic_failure(
            "WallpaperService virtual omitted its present Looper".into())); }
        Ok(Some(native_handler_runtime::MessageQueue::from_owned_native_handle(queue)))
    }

    /// The paired SDK contract fully initializes the output only on present
    /// success. The resulting outer lease follows that same returned class into
    /// the Framework adapter; no main Service Rc or enclosing-Service back edge.
    pub(crate) unsafe fn create_engine(&self)
        -> Result<Option<WallpaperEngineImageCallbackReference>, native_handler_runtime::CallbackFailure> {
        let mut present = false;
        let mut subclass = std::mem::MaybeUninit::uninit();
        let original = (self.virtuals.create_engine)(self.virtuals.binding.as_ptr(),
            &mut present, subclass.as_mut_ptr());
        if !original.is_null() { return Err(native_handler_runtime::CallbackFailure::
            from_owned_handle(original)); }
        if !present { return Ok(None); }
        let raw = subclass.as_ptr();
        let header = raw.cast::<u32>();
        if std::ptr::read_unaligned(header)
            != std::mem::size_of::<native_wallpaper_service_sdk::EngineSubclassReference>() as u32
            || std::ptr::read_unaligned(header.add(1)) != 0 {
            // The incompatible form has no typed payload contract; do not read
            // later References or call an unknown release function.
            return Err(diagnostic_failure("Wallpaper Engine subclass receipt is unpaired".into()));
        }
        let subclass = std::mem::ManuallyDrop::new(subclass.assume_init());
        let object_release_owned = self.provenance.callback_owned_by_image(subclass.object.as_reference().release_operation() as *const c_void);
        let superclass_issued = crate::native_wallpaper_service::is_engine_reference_issued(subclass.superclass.as_reference());
        let valid = superclass_issued && !subclass.object.as_ptr().is_null() && [
            subclass.object.as_reference().retain_operation() as *const c_void, subclass.object.as_reference().release_operation() as *const c_void,
            subclass.on_create as *const c_void, subclass.on_destroy as *const c_void,
            subclass.on_surface_changed as *const c_void, subclass.on_surface_created as *const c_void,
            subclass.on_surface_destroyed as *const c_void, subclass.on_surface_redraw_needed as *const c_void,
            subclass.should_zoom_out_wallpaper as *const c_void,
            subclass.should_wait_for_engine_shown as *const c_void,
            subclass.supports_local_color_extraction as *const c_void,
            subclass.on_offsets_changed as *const c_void,
        ].into_iter().all(|callback| self.provenance.callback_owned_by_image(callback));
        if !valid {
            // Same original owned leases, consumed once only by their actual
            // issuing owner. Never dispatch foreign/unverified callback code.
            if !subclass.object.as_ptr().is_null() && object_release_owned {
                (subclass.object.as_reference().release_operation())(subclass.object.as_ptr());
            }
            if superclass_issued { (subclass.superclass.as_reference().release_operation())(subclass.superclass.as_ptr()); }
            return Err(diagnostic_failure("Wallpaper Engine subclass failed image/issuer validation".into()));
        }
        Ok(Some(WallpaperEngineImageCallbackReference {
            subclass: std::mem::ManuallyDrop::into_inner(subclass), image: self.image.clone() }))
    }
}
impl ServiceImageCallbackReference {
    // All callers are existing Service lifecycle or the IME wrapper's same main
    // HandlerCaller. Off-thread owners can only clone/drop the opaque root.
    unsafe fn body(&self) -> &NativeImageServiceBody { self.component.borrow_on_owner() }
    pub(crate) unsafe fn input_method_virtual(&self, operation: u32, payload: &[u8], stage: &'static str)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.body().empty_typed(operation, payload, stage)
    }
    pub(crate) unsafe fn input_method_session_factory_overridden(&self)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let (payload, binder) = call_typed(self.body().lifecycle_call(
            native_service_context_client::SERVICE_INPUT_METHOD_SESSION_FACTORY_OVERRIDDEN,
            &[], "InputMethodService original session-factory override fact"))?;
        if binder.is_some() { return Err(diagnostic_failure(
            "original IME override fact unexpectedly returned a Binder".into())); }
        match payload.as_slice() {
            [0] => Ok(false), [1] => Ok(true),
            _ => Err(diagnostic_failure("malformed original IME override fact".into())),
        }
    }
    pub(crate) unsafe fn object_to_string_utf16(&self)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let (payload, binder) = call_typed(self.body().lifecycle_call(
            SERVICE_OBJECT_TO_STRING, &[], "Service.toString"))?;
        if binder.is_some() || payload.len() < 4 {
            return Err(diagnostic_failure("malformed Service object text result".into()));
        }
        let length = u32::from_le_bytes(payload[..4].try_into().unwrap()) as usize;
        if payload.len() != length.checked_mul(2).and_then(|length| length.checked_add(4)).ok_or_else(||
            diagnostic_failure("Service object text length overflow".into()))? {
            return Err(diagnostic_failure("malformed Service object text length".into()));
        }
        Ok(payload[4..].chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect())
    }
}

impl NativeImageService {
    fn instantiate(
        image: Arc<NativeAppImageHandle>,
        loaded_packages: Arc<LoadedPackageRegistry>,
        info: &ServiceInfo,
        context: NativeServiceContext,
        crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    ) -> Result<Box<dyn NativeService>, native_handler_runtime::CallbackFailure> {
        let context = Box::new(context);
        let published_application = context.application_context().cached_application(&info.package_name)
            .ok_or_else(|| diagnostic_failure(
                "Service construction lost its already published package Application".into()))?;
        let source_binding = unsafe {
            crate::native_activity_thread_package_manager::application_source_binding(
                published_application.as_owner_handle())
        };
        let application = published_application.native_reference();
        let host_context = (&*context as *const NativeServiceContext).cast();
        let component = image.instantiate_service(
            info.component.class_name(),
            &encode_service_info(info).map_err(diagnostic_failure)?,
            host_context,
            service_host_dispatch,
        ).map_err(super::ActivityThreadStartupError::into_callback_failure)?;
        let dispatch = component_dispatch(&component, SERVICE_ABI, SERVICE_DOMAIN, "Service")
            .map_err(diagnostic_failure)?;
        let operations = unsafe { component.operations().cast::<ServiceOperationsV3>().as_ref() };
        let typed_dispatch = operations.dispatch_typed.ok_or_else(||
            diagnostic_failure("Native Service image has no typed dispatcher".to_owned()))?;
        if !component.callback_owned_by_image(typed_dispatch as *const c_void) {
            return Err(diagnostic_failure("Native Service typed dispatcher failed image ownership validation".to_owned()));
        }
        let body = NativeImageServiceBody {
            crash_origin: NativeImageCrashOrigin::new(loaded_packages, image),
            component,
            application,
            source_binding,
            dispatch,
            typed_dispatch,
            context,
            crash_sink,
        };
        let fields = body.constructor_fields()?;
        // Same-cohort allocating-class result already owns the immutable object
        // identity. No typed op12 or Android lifecycle dependency is introduced;
        // the original FGS cookie remains a cached read on any calling thread.
        let identity_hash_code = fields.identity_hash_code;
        // The real CREATE_SERVICE constructor runs on published ActivityThread.mH.
        // Final foreign destruction/release uses that existing queue's retirement.
        let component = unsafe { crate::native_handler_runtime_owner::MainQueueLocalLease::
            from_main_rc(std::rc::Rc::new(body)) };
        Ok(Box::new(Self { callback: ServiceImageCallbackReference { component },
            identity_hash_code, class_identity: fields.identity,
            abstract_input_method: fields.abstract_input_method,
            wallpaper_service: fields.wallpaper_service,
            wallpaper_virtual: fields.wallpaper_virtual }))
    }
    fn lifecycle_call<'component, 'payload>(&'component self, operation: u32,
        payload: &'payload [u8], stage: &'static str) -> NativeImageLifecycleCall<'component, 'payload> {
        // Existing NativeService lifecycle dispatch remains on the same app main H.
        unsafe { self.callback.body().lifecycle_call(operation, payload, stage) }
    }
    fn empty(&self, operation: u32, payload: &[u8], stage: &'static str) -> Result<(), String> {
        call_empty(self.lifecycle_call(operation, payload, stage))
    }
    fn empty_typed(&self, operation: u32, payload: &[u8], stage: &'static str)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { self.callback.body().empty_typed(operation, payload, stage) }
    }
}

impl NativeImageServiceBody {
    fn constructor_fields(&self) -> Result<ServiceConstructorProjections,
        native_handler_runtime::CallbackFailure> {
        use native_service_context_client::{ServiceConstructorFields, ServiceConstructorRequest,
            ServiceClassIdentity, SERVICE_CONSTRUCTOR_FIELDS};
        type ConstructorResult = Option<Result<ServiceConstructorProjections,
            native_handler_runtime::CallbackFailure>>;
        struct ConstructorReceiver<'a> {
            result: ConstructorResult,
            component: &'a NativeAppImageComponent,
            image: &'a Arc<NativeAppImageHandle>,
        }
        // API: C:android.app.Service#<init>()
        unsafe extern "C" fn receive(output: *mut c_void, fields: *const ServiceConstructorFields) {
            let receiver = &mut *output.cast::<ConstructorReceiver<'_>>();
            let slot = &mut receiver.result;
            if slot.is_some() {
                *slot = Some(Err(diagnostic_failure("Service constructor result delivered twice".into())));
                return;
            }
            *slot = Some((|| {
                // Read only the fixed scalar prefix before forming a reference
                // to the full same-cohort view or borrowing either capability.
                if fields.is_null() {
                    return Err(diagnostic_failure("Service constructor result is absent".into()));
                }
                let header = fields.cast::<u32>();
                if std::ptr::read_unaligned(header)
                    != std::mem::size_of::<ServiceConstructorFields>() as u32
                    || std::ptr::read_unaligned(header.add(1)) != 0 {
                    return Err(diagnostic_failure("Service constructor receipt is unpaired".into()));
                }
                let fields = fields.as_ref().ok_or_else(||
                    diagnostic_failure("Service constructor result is absent".into()))?;
                if fields.class_name.is_null() || fields.class_name_size == 0
                    || fields.class_name_size > isize::MAX as usize / 2
                    || fields.simple_class_name_size > isize::MAX as usize / 2
                    || (fields.simple_class_name_size != 0 && fields.simple_class_name.is_null()) {
                    return Err(diagnostic_failure("invalid Service constructor class-name view".into()));
                }
                let identity = ServiceClassIdentity {
                    name: std::slice::from_raw_parts(fields.class_name, fields.class_name_size).to_vec(),
                    simple_name: if fields.simple_class_name_size == 0 { Vec::new() }
                        else { std::slice::from_raw_parts(fields.simple_class_name,
                            fields.simple_class_name_size).to_vec() },
                };
                let superclass = fields.abstract_input_method_service.as_ref()
                    .map(|reference| crate::native_abstract_input_method_service::AbstractInputMethodService::
                        from_borrowed_reference(reference)).transpose()?;
                let wallpaper_service = fields.wallpaper_service.as_ref()
                    .map(|reference| crate::native_wallpaper_service::WallpaperService::
                        from_borrowed_reference(reference)).transpose()?;
                if superclass.is_some() && wallpaper_service.is_some() {
                    return Err(diagnostic_failure(
                        "Service constructor returned incompatible concrete superclasses".into()));
                }
                if wallpaper_service.is_some() == fields.wallpaper_virtual.is_null() {
                    return Err(diagnostic_failure(
                        "WallpaperService constructor capability and virtuals are unpaired".into()));
                }
                let wallpaper_virtual = if fields.wallpaper_virtual.is_null() { None }
                    else { Some(WallpaperServiceImageCallbackReference::from_borrowed(
                        receiver.component, receiver.image, fields.wallpaper_virtual)?) };
                Ok(ServiceConstructorProjections {
                    identity, identity_hash_code: fields.identity_hash_code,
                    abstract_input_method: superclass, wallpaper_service, wallpaper_virtual })
            })());
        }
        let mut receiver = ConstructorReceiver { result: None, component: &self.component,
            image: &self.crash_origin.image };
        let request = ServiceConstructorRequest { output: (&mut receiver as *mut ConstructorReceiver<'_>).cast(),
            receive: Some(receive) };
        let payload = unsafe { std::slice::from_raw_parts(
            (&request as *const ServiceConstructorRequest).cast::<u8>(),
            std::mem::size_of::<ServiceConstructorRequest>()) };
        self.empty_typed(SERVICE_CONSTRUCTOR_FIELDS, payload, "Service constructor fields")?;
        receiver.result.ok_or_else(|| diagnostic_failure("Service constructor did not supply its actual fields".into()))?
    }

    fn lifecycle_call<'component, 'payload>(
        &'component self,
        operation: u32,
        payload: &'payload [u8],
        stage: &'static str,
    ) -> NativeImageLifecycleCall<'component, 'payload> {
        let exception_target = match operation {
            SERVICE_ON_CREATE
            | SERVICE_ON_START_COMMAND
            | SERVICE_ON_TASK_REMOVED
            | SERVICE_ON_BIND
            | SERVICE_ON_REBIND
            | SERVICE_ON_UNBIND
            | SERVICE_ON_DESTROY
            | SERVICE_ON_TIMEOUT => NativeImageExceptionTarget::Service,
            SERVICE_ON_LOW_MEMORY | SERVICE_ON_TRIM_MEMORY => {
                NativeImageExceptionTarget::DirectUncaught
            }
            _ => NativeImageExceptionTarget::DirectUncaught,
        };
        NativeImageLifecycleCall {
            component: &self.component,
            dispatch: Some(self.dispatch),
            typed_dispatch: Some(self.typed_dispatch),
            operation,
            payload,
            host_context: (&*self.context as *const NativeServiceContext).cast(),
            host_dispatch: Some(service_host_dispatch),
            outer_application_reference: &self.application,
            source_binding: Some(self.source_binding.clone()),
            receiver_context: std::ptr::null(),
            crash_sink: self.crash_sink.as_ref(),
            crash_origin: &self.crash_origin,
            exception_target,
            stage,
        }
    }

    fn empty_typed(&self, operation: u32, payload: &[u8], stage: &'static str)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let (payload, binder) = call_typed(self.lifecycle_call(operation, payload, stage))?;
        if !payload.is_empty() || binder.is_some() {
            return Err(diagnostic_failure("Native Service returned data for an empty lifecycle result".to_owned()));
        }
        Ok(())
    }

    // Service.attach owns this exact ContextImpl. The view is borrowed only for
    // the call, and the image must retain its original reference if it escapes.
    fn dispatch_with_base_context(&self, operation: u32, payload: &[u8], stage: &'static str)
        -> Result<(Vec<u8>, Option<SpIBinder>), native_handler_runtime::CallbackFailure> {
        let base = self.context.base_context().as_ref().map(super::NativeApplicationContext::for_application_attach);
        let mut call = self.lifecycle_call(operation, payload, stage);
        call.receiver_context = base.as_ref().map_or(std::ptr::null(), |context| context);
        call_typed(call)
    }
}

impl NativeService for NativeImageService {
    fn wallpaper_service(&self) -> Option<Arc<crate::native_wallpaper_service::WallpaperService>> {
        self.wallpaper_service.clone()
    }
    fn wallpaper_image_callback(&self) -> Option<WallpaperServiceImageCallbackReference> {
        self.wallpaper_virtual.clone()
    }
    fn input_method_image_callback(&self) -> Option<ServiceImageCallbackReference> {
        // Actual constructor capability, never a manifest/class-name test.
        self.abstract_input_method.as_ref()?.concrete_input_method_service()
            .map(|_| self.callback.clone())
    }
    fn abstract_input_method_service(&self)
        -> Option<Arc<crate::native_abstract_input_method_service::AbstractInputMethodService>> {
        self.abstract_input_method.clone()
    }
    fn window_configuration_changed(&mut self,
        configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let configuration = configuration.sdk_reference();
        let payload = unsafe { std::slice::from_raw_parts(
            std::ptr::from_ref(&configuration).cast::<u8>(),
            std::mem::size_of_val(&configuration)) };
        self.empty_typed(native_service_context_client::SERVICE_CONFIGURATION_CHANGED,
            payload, "Service.onConfigurationChanged")
    }
    fn create_service_base_context(&mut self, loaded: &crate::native_context_impl::NativeApplicationContext)
        -> Result<crate::native_context_impl::NativeApplicationContext, native_handler_runtime::CallbackFailure> {
        match &self.abstract_input_method {
            Some(superclass) => superclass.create_service_base_context(loaded),
            None => loaded.create_application_context(),
        }
    }
}

impl crate::native_service_lifecycle::ServiceLifecycle<Intent> for NativeImageService {
    fn constructor_class_identity(&self)
        -> native_service_context_client::ServiceClassIdentity {
        // The adapter is returned only after the synchronous constructor query
        // has populated this field. No manifest/class-name-based inference occurs.
        self.class_identity.clone()
    }
    fn identity_hash_code(&self) -> i32 { self.identity_hash_code }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        unsafe { self.callback.object_to_string_utf16() }
    }
    fn on_create(&mut self) -> Result<(), String> {
        self.on_create_typed().map_err(|error| error.to_string())
    }
    fn on_create_typed(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let (payload, binder) = unsafe { self.callback.body() }.dispatch_with_base_context(
            SERVICE_ON_CREATE, &[], "Service.onCreate")?;
        if !payload.is_empty() || binder.is_some() {
            return Err(diagnostic_failure("Native Service returned data for empty onCreate result".to_owned()));
        }
        Ok(())
    }

    fn on_start_command(&mut self, args: &ServiceStartArgs) -> Result<i32, String> {
        let (payload, binder) = call(self.lifecycle_call(
            SERVICE_ON_START_COMMAND,
            &encode_service_args(args)?,
            "Service.onStartCommand",
        ))?;
        if binder.is_some() {
            return Err("Service.onStartCommand returned a Binder".to_owned());
        }
        let mut decoder = DomainDecoder::new(&payload)?;
        let result = decoder.i32()?;
        decoder.finish()?;
        Ok(result)
    }

    fn on_task_removed(&mut self, args: &ServiceStartArgs) -> Result<(), String> {
        self.empty(
            SERVICE_ON_TASK_REMOVED,
            &encode_service_args(args)?,
            "Service.onTaskRemoved",
        )
    }

    fn on_bind(&mut self, intent: &Intent) -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
        let (payload, binder) = unsafe { self.callback.body() }.dispatch_with_base_context(
            SERVICE_ON_BIND,
            &encode_one_intent(intent).map_err(diagnostic_failure)?,
            "Service.onBind",
        )?;
        if !payload.is_empty() {
            return Err(diagnostic_failure("Service.onBind returned an unexpected payload".to_owned()));
        }
        // handleBindService publishes the original nullable IBinder without a new liveness gate.
        Ok(binder)
    }

    fn on_rebind(&mut self, intent: &Intent) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.empty_typed(
            SERVICE_ON_REBIND,
            &encode_one_intent(intent).map_err(diagnostic_failure)?,
            "Service.onRebind",
        )
    }

    fn on_unbind(&mut self, intent: &Intent) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let (payload, binder) = call_typed(self.lifecycle_call(
            SERVICE_ON_UNBIND,
            &encode_one_intent(intent).map_err(diagnostic_failure)?,
            "Service.onUnbind",
        ))?;
        if binder.is_some() {
            return Err(diagnostic_failure("Service.onUnbind returned a Binder".to_owned()));
        }
        let mut decoder = DomainDecoder::new(&payload).map_err(diagnostic_failure)?;
        let rebind = decoder.bool().map_err(diagnostic_failure)?;
        decoder.finish().map_err(diagnostic_failure)?;
        Ok(rebind)
    }

    fn on_destroy(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.empty_typed(SERVICE_ON_DESTROY, &[], "Service.onDestroy")
    }

    fn on_timeout(&mut self, start_id: i32) -> Result<(), String> {
        let mut encoder = DomainEncoder::new();
        encoder.i32(start_id)?;
        self.empty(SERVICE_ON_TIMEOUT, &encoder.finish(), "Service.onTimeout")
    }

    fn on_low_memory(&mut self) -> Result<(), String> {
        self.empty(SERVICE_ON_LOW_MEMORY, &[], "Service.onLowMemory")
    }

    fn on_trim_memory(&mut self, level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        let mut encoder=DomainEncoder::new();
        encoder.i32(level).map_err(diagnostic_failure)?;
        self.empty_typed(SERVICE_ON_TRIM_MEMORY,&encoder.finish(),"Service.onTrimMemory")
    }
}

struct ReceiverHostContext {
    inner: Arc<super::BroadcastPendingResultInner>,
    async_taken: AtomicBool,
    callback_returned: AtomicBool,
}

unsafe extern "C" fn receiver_host_dispatch(
    instance: *const c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
) -> i32 {
    let response = match initialize_host_response(response) {
        Ok(response) => response,
        Err(status) => return status,
    };
    let context_ptr = instance as *const ReceiverHostContext;
    let Some(context) = context_ptr.as_ref() else {
        return write_host_error(response, "missing BroadcastReceiver host context");
    };
    let request = match host_request(request) {
        Ok(request) => request,
        Err(message) => return write_host_error(response, &message),
    };
    let result = (|| match request.operation {
        RECEIVER_HOST_GET_RESULT => {
            let decoder = DomainDecoder::new(request_payload(request))?;
            decoder.finish()?;
            let mut encoder = DomainEncoder::new();
            encode_result(&mut encoder, &context.inner.result())?;
            write_host_payload(response, &encoder.finish())
                .map_err(|_| "BroadcastReceiver result buffer is too small".to_owned())
        }
        RECEIVER_HOST_SET_RESULT => {
            let mut decoder = DomainDecoder::new(request_payload(request))?;
            let result = decode_result(&mut decoder)?;
            decoder.finish()?;
            context.inner.set_result(result)
        }
        RECEIVER_HOST_ABORT | RECEIVER_HOST_CLEAR_ABORT => {
            let decoder = DomainDecoder::new(request_payload(request))?;
            decoder.finish()?;
            context
                .inner
                .abort(request.operation == RECEIVER_HOST_ABORT)
        }
        RECEIVER_HOST_GO_ASYNC => {
            let decoder = DomainDecoder::new(request_payload(request))?;
            decoder.finish()?;
            context
                .async_taken
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .map(|_| ())
                .map_err(|_| "BroadcastReceiver.goAsync called more than once".to_owned())
        }
        RECEIVER_HOST_FINISH => {
            let decoder = DomainDecoder::new(request_payload(request))?;
            decoder.finish()?;
            if !context.async_taken.load(Ordering::Acquire) {
                Err("BroadcastReceiver async finish called before goAsync".to_owned())
            } else {
                context.inner.finish().map_err(|error| error.to_string())
            }
        }
        RECEIVER_HOST_RELEASE => {
            let decoder = DomainDecoder::new(request_payload(request))?;
            decoder.finish()?;
            if !context.async_taken.load(Ordering::Acquire)
                || !context.callback_returned.load(Ordering::Acquire)
            {
                Err("BroadcastReceiver async result released before callback return".to_owned())
            } else {
                Ok(())
            }
        }
        _ => Err("unknown BroadcastReceiver host operation".to_owned()),
    })();
    match result {
        Ok(()) => {
            if request.operation == RECEIVER_HOST_RELEASE {
                drop(Arc::from_raw(context_ptr));
            }
            LIFECYCLE_OK
        }
        Err(message) => write_host_error(response, &message),
    }
}

struct NativeImageReceiver {
    component: NativeAppImageComponent,
    dispatch: FfiServiceLifecycleDispatchV3,
    crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    crash_origin: NativeImageCrashOrigin,
    application_context: super::NativeApplicationContext,
    package_name: String,
}

unsafe impl Send for NativeImageReceiver {}

/// Receiver-only exact-crash adapter for the synchronous app-image callback.
///
/// `ActivityThread.handleReceiver` and `LoadedApk.ReceiverDispatcher.Args.run` both call
/// `PendingResult.sendFinished()` from their exception catch before that exception reaches the
/// process uncaught handler.  The V2 exact outcome is non-returning, so this small per-delivery
/// adapter performs that source-equivalent completion and clears the manifest diagnostic slot
/// before delegating to RuntimeInit's report-before-kill sink.  It accepts no string or partial
/// crash data and owns no state beyond this one pending delivery.
struct NativeImageReceiverUncaughtCrashSink {
    crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
    pending_result: Arc<super::BroadcastPendingResultInner>,
}

impl NativeImageUncaughtCrashSink for NativeImageReceiverUncaughtCrashSink {
    fn fatal_after_exact_uncaught_crash(
        &self,
        origin: &NativeImageCrashOrigin,
        target: NativeImageExceptionTarget,
        stage: &'static str,
        crash_info: NativeAppImageParcelableCrashInfo,
    ) -> ! {
        let finish = self.pending_result.finish_after_callback_exception();
        // handleReceiver's finally clears this before the exception reaches RuntimeInit. A
        // successful exact outcome never returns through the normal guard-drop path.
        super::clear_current_broadcast_intent_action();
        if let Err(error) = finish {
            // If an image had already finished the PendingResult, API 34 would throw that local
            // IllegalStateException from sendFinished instead. Its fields are not the original
            // component Throwable, so fail closed rather than report a stale exact payload.
            super::fatal(stage, error);
        }
        self.crash_sink
            .fatal_after_exact_uncaught_crash(origin, target, stage, crash_info)
    }
}

impl NativeImageReceiver {
    fn instantiate(
        image: Arc<NativeAppImageHandle>,
        loaded_packages: Arc<LoadedPackageRegistry>,
        info: &ReceiverInfo,
        crash_sink: Arc<dyn NativeImageUncaughtCrashSink>,
        application_context: super::NativeApplicationContext,
    ) -> Result<Box<dyn NativeBroadcastReceiver>, super::ActivityThreadStartupError> {
        let component = image
            .instantiate_receiver(info.component.class_name(), &encode_receiver_info(info)?)?;
        let expected_size = std::mem::size_of::<ApplicationOperationsV3>() as u32;
        if component.interface_abi_version() != RECEIVER_ABI
            || component.interface_struct_size() != expected_size {
            return Err("Native BroadcastReceiver interface ABI mismatch".into());
        }
        // Identical owned-dispatch prefix, with the receiver's own domain/ABI identity.
        let operations = unsafe { component.operations().cast::<ApplicationOperationsV3>().as_ref() };
        let dispatch = operations.dispatch.ok_or_else(||
            "Native BroadcastReceiver has no owned lifecycle callback".to_owned())?;
        if operations.struct_size != expected_size || operations.reserved != 0
            || operations.domain != RECEIVER_DOMAIN
            || !component.callback_owned_by_image(dispatch as *const c_void) {
            return Err("Native BroadcastReceiver callback ownership mismatch".into());
        }
        Ok(Box::new(Self {
            crash_origin: NativeImageCrashOrigin::new(loaded_packages, image),
            component,
            dispatch,
            crash_sink,
            application_context,
            package_name: info.package_name.clone(),
        }))
    }
}

impl NativeBroadcastReceiver for NativeImageReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), crate::native_activity_thread_runtime::ReceiverCallbackError> {
        let application = self.application_context.cached_application(&self.package_name)
            .ok_or_else(|| "Receiver Context has no selected published Application".to_owned())?;
        let outer_application = application.native_reference();
        let receiver_context = application.context_view();
        let payload = encode_delivery(delivery)?;
        let context = Arc::new(ReceiverHostContext {
            inner: pending_result.inner.clone(),
            async_taken: AtomicBool::new(false),
            callback_returned: AtomicBool::new(false),
        });
        // One strong reference is transferred to the image only if it calls GO_ASYNC. The local
        // strong reference prevents RELEASE on another app thread from racing this return path.
        let context_ptr = Arc::into_raw(context.clone());
        let exact_crash_sink = NativeImageReceiverUncaughtCrashSink {
            crash_sink: self.crash_sink.clone(),
            pending_result: context.inner.clone(),
        };
        let result = call_typed(NativeImageLifecycleCall {
            component: &self.component,
            dispatch: None,
            typed_dispatch: Some(self.dispatch),
            operation: RECEIVER_ON_RECEIVE,
            payload: &payload,
            host_context: context_ptr.cast(),
            host_dispatch: Some(receiver_host_dispatch),
            outer_application_reference: &outer_application,
            receiver_context: &receiver_context,
            source_binding: Some(unsafe {
                crate::native_activity_thread_package_manager::application_source_binding(
                    application.as_owner_handle())
            }),
            crash_sink: &exact_crash_sink,
            crash_origin: &self.crash_origin,
            exception_target: NativeImageExceptionTarget::Receiver,
            stage: "BroadcastReceiver.onReceive",
        }).and_then(|(payload, binder)| {
            if payload.is_empty() && binder.is_none() { Ok(()) }
            else { Err(diagnostic_failure("Receiver returned unexpected lifecycle data".to_owned())) }
        });
        context.callback_returned.store(true, Ordering::Release);
        if result.is_err() {
            if !context.async_taken.load(Ordering::Acquire) {
                unsafe { drop(Arc::from_raw(context_ptr)) };
            }
            // Once GO_ASYNC transferred the raw capability, the image may still release or
            // invoke it from another app thread before ActivityThread's fatal path terminates the
            // process. The dispatcher completes this failed delivery before that fatal path;
            // keep the transferred Arc alive until RELEASE remains its sole matching decrement.
            // Dropping it here would expose a use-after-free during that interval.
            return result.map_err(Into::into);
        }
        if context.async_taken.load(Ordering::Acquire) {
            // The image now owns the reverse capability until RELEASE. The host result contains
            // the same Arc and preserves Android's asynchronous completion semantics.
            let async_result = pending_result.go_async()?;
            drop(async_result);
        } else {
            unsafe { drop(Arc::from_raw(context_ptr)) };
        }
        Ok(())
    }
}
