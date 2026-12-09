// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original fallback-file Job and the Provider's same-main-H scheduling suffix.
//! File/AtomicFile/FileUtils and JobService/Engine/Params remain shared Framework owners.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_job_service_sdk::{JobParameters, JobParametersReference, JobService,
    JobServiceVirtualReference};
use native_file_path_client::{FilePath, OperationError};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, mem::size_of, ptr, sync::{Arc, Weak}};

const CLASS: &str = "com.android.providers.settings.WriteFallbackSettingsFilesJobService";
const SIMPLE: &str = "WriteFallbackSettingsFilesJobService";
const ID: i32 = 1;
const TABLES: [&str; 5] = ["global", "system", "secure", "ssaid", "config"];
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn file_error(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}

/// Original SettingsProvider.scheduleWriteFallbackFilesJob, after BackupManager.dataChanged.
pub(super) fn schedule(superclass: &native_content_provider_client::ContentProvider,
    authority: &native_settings_provider::NativeSettingsProvider) -> Result<(), CallbackFailure> {
    let context = superclass.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let context = native_context_sdk::Context::from_borrowed(&context);
    let Some(scheduler) = native_job_scheduler_sdk::JobScheduler::from_context(&context)? else { return Ok(()); };
    if scheduler.get_pending_job(ID)?.is_some() { return Ok(()); }
    let bundle = native_persistable_bundle_client::PersistableBundle::new();
    // Registry order is also the original parameter-evaluation order. Paths come from
    // this SAME Provider authority, never a new Context/system root or host-side guess.
    let files = authority.fallback_settings_files();
    for (key, path) in TABLES.iter().zip(files.iter()) {
        let file = FilePath::from_native_path(path).map_err(native_atomic_file_sdk::into_callback_failure)?;
        let absolute = file.absolute_file().map_err(|error| file_error(error.into()))?;
        let text = String::from_utf16(absolute.as_utf16())
            .map_err(|_| boundary("SettingsRegistry produced a non-Unicode Native pathname"))?;
        bundle.put(Some(key), native_persistable_bundle_client::Value::String(text))?;
    }
    let package = context.package_name();
    let mut job = native_job_info_client::JobInfoBuilder::new(ID, Some((&package, CLASS)));
    job.set_extras(Some(&bundle));
    job.set_periodic_one_arg(86_400_000)?;
    job.set_requires_charging(true).map_err(CallbackFailure::new)?;
    job.set_persisted(true).map_err(CallbackFailure::new)?;
    let job = job.build(native_compatibility_client::is_change_enabled(194_532_703),
        native_compatibility_client::is_change_enabled(253_665_015))
        .map_err(native_job_info_client::Error::into_callback_failure)?;
    let _ = scheduler.schedule(&job)?;
    Ok(())
}

struct FallbackJob { base: OnceCell<JobService> }
impl FallbackJob {
    fn allocate() -> Arc<Self> { Arc::new(Self { base: OnceCell::new() }) }
    fn construct(self: &Arc<Self>, source: &SourceBinding) -> Result<(), CallbackFailure> {
        self.base.get_or_try_init(|| {
            let weak = Arc::new(Arc::downgrade(self));
            let virtuals = JobServiceVirtualReference { object: unsafe { SharedReference::from_owned(
                Reference::from_raw_parts(Arc::into_raw(weak).cast(), retain_weak, release_weak),
            ) },
                acquire_target, on_start_job: start, on_stop_job: stop };
            JobService::new(&virtuals, source, &CLASS.encode_utf16().collect::<Vec<_>>())
        }).map(|_| ())
    }
    fn base(&self) -> Result<&JobService, CallbackFailure> {
        self.base.get().ok_or_else(|| boundary("fallback JobService superclass constructor is absent"))
    }
    fn identity(&self) -> i32 { self as *const Self as usize as i32 }
}

// API: C:android.app.job.JobService#<init>()
unsafe extern "C" fn retain_weak(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Weak<FallbackJob>>());
}
// API: C:android.app.job.JobService#<init>()
unsafe extern "C" fn release_weak(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<Weak<FallbackJob>>());
}
// API: M:android.app.job.JobService#onStartJob(android.app.job.JobParameters)
unsafe extern "C" fn retain_target(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<FallbackJob>());
}
// API: M:android.app.job.JobService#onStartJob(android.app.job.JobParameters)
unsafe extern "C" fn release_target(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<FallbackJob>());
}
// API: M:android.app.job.JobService#onStartJob(android.app.job.JobParameters)
unsafe extern "C" fn acquire_target(data: *const c_void, output: *mut SharedReference) -> bool {
    let Some(target) = (*data.cast::<Weak<FallbackJob>>()).upgrade() else { return false; };
    output.write(unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(target).cast(), retain_target, release_target,
    )) });
    true
}
// API: M:android.app.job.JobService#onStartJob(android.app.job.JobParameters)
unsafe extern "C" fn start(_: *const c_void, params: *const JobParametersReference,
    ongoing: *mut bool) -> *mut c_void {
    let result = on_start_job(&JobParameters::from_borrowed(&*params));
    match result {
        Ok(value) => { ongoing.write(value); ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:android.app.job.JobService#onStopJob(android.app.job.JobParameters)
unsafe extern "C" fn stop(_: *const c_void, _: *const JobParametersReference,
    reschedule: *mut bool) -> *mut c_void {
    // Original concrete override reads no parameter and requests no rescheduling.
    reschedule.write(false); ptr::null_mut()
}
fn on_start_job(params: &JobParameters) -> Result<bool, CallbackFailure> {
    if params.job_id() != ID { return Ok(false); }
    let mut files = Vec::with_capacity(TABLES.len());
    for key in TABLES {
        // Preserve each original getExtras().getString(key, "") call and type-warning branch.
        files.push(params.extras().get_string(Some(key), Some(""))?);
    }
    for path in files {
        let original = FilePath::new(path.as_ref().map(|value|
            value.encode_utf16().collect::<Vec<_>>()).as_deref())
            .map_err(|error| file_error(error.into()))?;
        let state = native_atomic_file_sdk::AtomicFile::new(original.clone())
            .map_err(native_atomic_file_sdk::into_callback_failure)?;
        if !state.exists()? { continue; }
        // Java concatenation's null spelling is unreachable after File(null)'s original NPE,
        // but retain the actual nullable BaseBundle result until that constructor has run.
        let path = path.expect("original File constructor rejected null");
        let destination: Vec<u16> = format!("{path}.fallback").encode_utf16().collect();
        let destination = FilePath::new(Some(&destination))
            .map_err(|error| file_error(error.into()))?;
        if let Err(original_failure) = native_file_utils_sdk::copy_file(&original, &destination) {
            if native_throwable_sdk::catch_membership(&original_failure)
                != Some(native_throwable_sdk::CatchMembership::IOException) {
                return Err(original_failure);
            }
            // Original Slog.w omits the IOException object; it still remains owned until here.
            let message: Vec<u16> = format!("Failed to write fallback file for: {path}")
                .encode_utf16().collect();
            native_log_output::warning_nullable(native_log_output::SYSTEM,
                Some(&"SettingsProvider".encode_utf16().collect::<Vec<_>>()), Some(&message))?;
        }
    }
    Ok(false)
}

#[repr(C)]
struct FactoryRequest {
    struct_size: u32, reserved: u32, class_name: super::Utf8View,
    payload: *const u8, payload_size: u64, host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(*const c_void, *const LifecycleRequest,
        *mut LifecycleResponse) -> i32>, original_failure: *mut *mut c_void,
}
pub(super) use native_application_abi::image::Component;
#[repr(C)]
struct LifecycleRequest {
    struct_size: u32, operation: u32, payload: *const u8, payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(*const c_void, *const LifecycleRequest,
        *mut LifecycleResponse) -> i32>,
    outer_application_reference: *const Reference,
    receiver_context: *const native_application_abi::Context, source_binding: *const SourceBinding,
}
#[repr(C)]
struct LifecycleResponse {
    struct_size: u32, reserved: u32, payload: *mut u8, payload_capacity: u64, payload_size: u64,
    error_buffer: *mut u8, error_capacity: u32, error_size: u32, binder: *mut c_void,
}
#[repr(C)]
struct Operations {
    struct_size: u32, reserved: u32, domain: u64,
    dispatch: Option<unsafe extern "C" fn(*mut c_void,*const LifecycleRequest,
        *mut LifecycleResponse) -> i32>,
    dispatch_typed: Option<unsafe extern "C" fn(*mut c_void,*const LifecycleRequest,
        *mut LifecycleResponse,*mut i32) -> *mut c_void>,
}
static OPERATIONS: Operations = Operations {
    struct_size: size_of::<Operations>() as u32, reserved: 0, domain: 0x5345_5256_4943_4520,
    dispatch: Some(dispatch), dispatch_typed: Some(dispatch_typed),
};
struct Instance(Arc<FallbackJob>);

/// Existing image Service factory; real Android constructors still execute in typed op13.
pub(super) unsafe fn instantiate(request: *const c_void, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = request.cast::<FactoryRequest>().as_ref() else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.host_context.is_null()
        || request.host_dispatch.is_none() || request.class_name.data.is_null() { return 1; }
    *request.original_failure = ptr::null_mut();
    if std::slice::from_raw_parts(request.class_name.data, request.class_name.size) != CLASS.as_bytes() {
        return 2;
    }
    // Defining package/UID/process/permission facts were resolved and checked by the existing
    // PMS→ActivityThread factory caller; do not invent a second target-SDK/artifact gate here.
    *output = Component { struct_size: size_of::<Component>() as u32,
        interface_abi_version: 4, interface_struct_size: size_of::<Operations>() as u32,
        reserved: 0, instance: Box::into_raw(Box::new(Instance(FallbackJob::allocate()))).cast(),
        operations: ptr::addr_of!(OPERATIONS).cast(), destroy_instance: Some(destroy),
        application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}
// API: M:android.app.AppComponentFactory#instantiateService(ClassLoader,String,android.content.Intent)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(Box::from_raw(instance.cast::<Instance>())); }
}
// API: C:android.app.job.JobService#<init>(), M:android.app.Service#onCreate(), M:android.app.Service#onDestroy(), M:android.app.Service#onRebind(android.content.Intent), M:android.app.Service#onUnbind(android.content.Intent), M:android.app.job.JobService#onBind(android.content.Intent), M:java.lang.Object#toString(), M:java.lang.System#identityHashCode(Object)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const LifecycleRequest,
    response: *mut LifecycleResponse) -> i32 {
    let mut status = 1;
    let failure = dispatch_typed(instance, request, response, &mut status);
    if !failure.is_null() { drop(CallbackFailure::from_owned_handle(failure)); }
    status
}
// API: C:android.app.job.JobService#<init>(), M:android.app.Service#onCreate(), M:android.app.Service#onDestroy(), M:android.app.Service#onRebind(android.content.Intent), M:android.app.Service#onUnbind(android.content.Intent), M:android.app.job.JobService#onBind(android.content.Intent), M:java.lang.Object#toString(), M:java.lang.System#identityHashCode(Object)
unsafe extern "C" fn dispatch_typed(instance: *mut c_void, request: *const LifecycleRequest,
    response: *mut LifecycleResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else { return boundary("fallback Service status absent").into_owned_handle(); };
    *status = 1;
    let result = (|| {
        let instance = instance.cast::<Instance>().as_ref().ok_or_else(|| boundary("fallback Service absent"))?;
        let request = request.as_ref().ok_or_else(|| boundary("fallback Service request absent"))?;
        let response = response.as_mut().ok_or_else(|| boundary("fallback Service response absent"))?;
        if request.struct_size != size_of::<LifecycleRequest>() as u32
            || response.struct_size != size_of::<LifecycleResponse>() as u32 || response.reserved != 0
            || request.host_context.is_null() || request.host_dispatch.is_none()
            || (request.payload_size != 0 && request.payload.is_null()) {
            return Err(boundary("invalid fallback Service V4 request/response"));
        }
        response.payload_size = 0; response.error_size = 0; response.binder = ptr::null_mut();
        match request.operation {
            1 | 7 | 9 => {
                if request.payload_size != 0 { return Err(boundary("unexpected fallback lifecycle payload")); }
                // Original inherited Service.onCreate/onDestroy/onLowMemory have empty bodies.
            },
            3 | 5 | 10 => {
                // Original onTaskRemoved/onRebind/onTrimMemory ignore their parameter.
            },
            4 => {
                use binder::unstable_api::AsNative;
                let mut endpoint = instance.0.base()?.on_bind()?;
                response.binder = endpoint.as_native_mut().cast();
                AIBinder_incStrong(response.binder);
            },
            6 => write(response, &[0])?, // Original Service.onUnbind false.
            11 => {
                let text: Vec<u16> = format!("{CLASS}@{:x}", instance.0.identity()).encode_utf16().collect();
                let mut bytes = Vec::with_capacity(4 + text.len() * 2);
                bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
                for unit in text { bytes.extend_from_slice(&unit.to_le_bytes()); }
                write(response, &bytes)?;
            },
            12 => write(response, &instance.0.identity().to_le_bytes())?,
            native_service_context_client::SERVICE_CONSTRUCTOR_FIELDS => {
                if request.payload_size != size_of::<native_service_context_client::ServiceConstructorRequest>() as u64 {
                    return Err(boundary("invalid fallback Service constructor receipt"));
                }
                let query = &*request.payload.cast::<native_service_context_client::ServiceConstructorRequest>();
                let receive = query.receive.ok_or_else(|| boundary("fallback constructor receiver absent"))?;
                let source = request.source_binding.as_ref().ok_or_else(|| boundary("fallback constructor source absent"))?;
                instance.0.construct(source)?;
                let name: Vec<u16> = CLASS.encode_utf16().collect();
                let simple: Vec<u16> = SIMPLE.encode_utf16().collect();
                let fields = native_service_context_client::ServiceConstructorFields {
                    struct_size: size_of::<native_service_context_client::ServiceConstructorFields>() as u32,
                    reserved: 0, class_name: name.as_ptr(), class_name_size: name.len(),
                    simple_class_name: simple.as_ptr(), simple_class_name_size: simple.len(),
                    abstract_input_method_service: ptr::null(), wallpaper_service: ptr::null(),
                    wallpaper_virtual: ptr::null(), identity_hash_code: instance.0.identity(),
                };
                receive(query.output, &fields);
            },
            _ => return Err(boundary("fallback Service operation is outside the selected bound-Job path")),
        }
        Ok(())
    })();
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(failure) => failure.into_owned_handle() }
}
extern "C" { fn AIBinder_incStrong(binder: *mut c_void); }
fn write(response: &mut LifecycleResponse, bytes: &[u8]) -> Result<(), CallbackFailure> {
    if bytes.len() as u64 > response.payload_capacity || (!bytes.is_empty() && response.payload.is_null()) {
        return Err(boundary("fallback Service response storage is too small"));
    }
    if !bytes.is_empty() { unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), response.payload, bytes.len()); } }
    response.payload_size = bytes.len() as u64;
    Ok(())
}
