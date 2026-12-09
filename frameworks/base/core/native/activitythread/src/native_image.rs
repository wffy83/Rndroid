// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generation-bound Native application image contract for one process-local `LoadedApk`.
//!
//! The actual ELF load, linker namespace, file identity, and exported-symbol ownership checks are
//! performed by the app-process C++ host.  This module deliberately contains no loader and no
//! cache: it validates one host receipt and gives Provider and Backup two projections of the same
//! loaded image object.

use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{binder_impl::IBinderInternal, SpIBinder};
use super::startup_error::ActivityThreadStartupError;
use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void};
use std::fmt;
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Arc;

pub(crate) const NATIVE_APP_IMAGE_ABI_VERSION: u32 = 2;
pub(crate) const NATIVE_APP_IMAGE_ID_SIZE: usize = 32;
pub(crate) const NATIVE_APP_IMAGE_LIFECYCLE_OK: i32 = 0;
pub(crate) const NATIVE_APP_IMAGE_LIFECYCLE_ERROR: i32 = 1;
pub(crate) const NATIVE_APP_IMAGE_LIFECYCLE_UNCAUGHT_CRASH: i32 = 2;
const HOST_ERROR_BUFFER_SIZE: usize = 512;
const HOST_OK: i32 = 0;
pub(crate) const DOMAIN_MAX_PAYLOAD_SIZE: usize = 1024 * 1024;
const DOMAIN_MAX_HANDLES: usize = 4;
const DOMAIN_ERROR_BUFFER_SIZE: usize = 512;
const PARCELABLE_CRASH_INFO_SCHEMA_V1: u32 = 1;
const CRASH_INFO_SANITIZED_EDGE_UTF16: usize = 10 * 1024;
const CRASH_INFO_SANITIZED_LIMIT_UTF16: usize = 2 * CRASH_INFO_SANITIZED_EDGE_UTF16;

use native_application_abi::image::{Component as FfiComponent, FactoryRequest as FfiFactoryRequestV2,
    Utf8View as FfiUtf8View};
pub(crate) use native_application_abi::image::{HostDispatch as FfiLifecycleHostDispatchV2,
    LifecycleDispatch as FfiLifecycleDispatchV2, LifecycleRequest as FfiLifecycleRequestV2,
    LifecycleResponse as FfiLifecycleResponseV2, TypedLifecycleDispatch as FfiServiceLifecycleDispatchV3};

#[repr(C)]
struct FfiHostLoadRequest {
    struct_size: u32,
    reserved: u32,
    package_name: FfiUtf8View,
    user_id: u32,
    uid: u32,
    package_generation: u64,
    selected_isa: FfiUtf8View,
    canonical_image_path: FfiUtf8View,
    image_id: [u8; NATIVE_APP_IMAGE_ID_SIZE],
    namespace: *mut c_void,
}

#[repr(C)]
struct FfiHostLoadResult {
    struct_size: u32,
    descriptor_abi_version: u32,
    host: *mut FfiHost,
    entry_symbol_identity: usize,
}

#[repr(C)]
struct FfiProviderRequest {
    struct_size: u32,
    reserved: u32,
    class_name: FfiUtf8View,
    split_name: FfiUtf8View,
    original_failure: *mut *mut c_void,
}

#[repr(C)]
struct FfiBackupAgentRequest {
    struct_size: u32,
    reserved: u32,
    declared_agent_name: FfiUtf8View,
}

// Activity has its own same-cohort contract; no Service function pointer is reinterpreted.
pub(crate) use crate::native_activity_client::image_abi::{
    FactoryRequest as FfiActivityFactoryRequestV2,
    FactoryResult as FfiActivityFactoryResultV2,
    LifecycleRequest as FfiActivityLifecycleRequestV2,
    LifecycleDispatch as FfiActivityLifecycleDispatchV2,
    ReferenceResult as FfiActivityReferenceResultV2,
    ReferenceGetter as FfiActivityReferenceGetterV2,
    ThemeResult as FfiActivityThemeResultV2,
    ResourcesResult as FfiActivityResourcesResultV2,
    GetResources as FfiActivityGetResourcesV2,
    ViewResult as FfiActivityViewResultV2,
};
pub(crate) use native_application_abi::ReferenceTransfer as FfiActivityBaseReference;

pub(crate) struct NativeActivityComponent {
    pub component: NativeAppImageComponent,
    pub base: crate::native_activity::ActivityBaseReference,
    pub actual_class_name: Vec<u16>,
}

type FfiDestroyInstance = unsafe extern "C" fn(instance: *mut c_void);

// The immutable application-image leaf owns this existing carrier's declaration.
// The V1 layout and every existing call remain unchanged; live Provider callbacks use
// this same original image boundary rather than a second dispatcher or private Rust ABI.
pub(crate) use native_content_provider_image_abi::{DomainRequest as FfiDomainRequestV1,
    DomainResponse as FfiDomainResponseV1, DomainDispatch as FfiDomainDispatchV1,
    ProviderDispatch as FfiProviderDispatchV1};

pub(crate) struct DomainCallResult {
    pub status: i32,
    pub payload: Vec<u8>,
    pub handles: Vec<i32>,
    pub error: String,
}

/// All nine raw API-34 `ParcelableCrashInfo(Throwable)` fields supplied by a Native application
/// image.
///
/// This type has already validated the V2 lifecycle response grammar and the constructor's
/// required/nullability and `sanitizeString` invariants. Raw Java UTF-16 remains unmodified until
/// the ActivityThread RuntimeInit ingress writes the original Parcel.
pub(crate) struct NativeAppImageParcelableCrashInfo {
    pub exception_handler_class_name: Vec<u16>,
    pub exception_class_name: Vec<u16>,
    pub exception_message: Option<Vec<u16>>,
    pub throw_file_name: Option<Vec<u16>>,
    pub throw_class_name: Vec<u16>,
    pub throw_method_name: Vec<u16>,
    pub throw_line_number: i32,
    pub stack_trace: Vec<u16>,
    pub crash_tag: Option<Vec<u16>>,
}

pub(crate) enum LifecycleCallResult {
    OriginalFailure(native_handler_runtime::CallbackFailure),
    Returned {
        status: i32,
        payload: Vec<u8>,
        error: String,
        binder: Option<SpIBinder>,
    },
    ExactUncaughtCrash(NativeAppImageParcelableCrashInfo),
}

#[repr(C)]
struct FfiHost {
    _private: [u8; 0],
}

extern "C" {
    // ABI-INTEROP: android::OpenNativeLibrary
    // Borrow the actual C++ loader's already-validated library, never a second path lookup.
    fn native_android_app_image_host_library_v2(host: *mut FfiHost) -> *mut c_void;
    // ABI-INTEROP: android::CloseNativeLibrary
    // The same original loader host owns the code-residency gate after APP execution.
    fn native_android_app_image_host_mark_code_entered_v2(host: *mut FfiHost);
    fn close(fd: i32) -> i32;
    #[link_name = "AIBinder_decStrong"]
    fn aibinder_dec_strong(binder: *mut AIBinder);
    fn native_android_app_image_host_load_v2(
        request: *const FfiHostLoadRequest,
        out_result: *mut FfiHostLoadResult,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_release_v2(host: *mut FfiHost);
    fn native_android_app_image_host_instantiate_application_v2(
        host: *mut FfiHost,
        request: *const FfiFactoryRequestV2,
        out_component: *mut FfiComponent,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_instantiate_service_v2(
        host: *mut FfiHost,
        request: *const FfiFactoryRequestV2,
        out_component: *mut FfiComponent,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_instantiate_receiver_v2(
        host: *mut FfiHost,
        request: *const FfiFactoryRequestV2,
        out_component: *mut FfiComponent,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_instantiate_activity_v2(
        host: *mut FfiHost,
        request: *const FfiActivityFactoryRequestV2,
        out_result: *mut FfiActivityFactoryResultV2,
        out_failure: *mut *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_instantiate_provider_v2(
        host: *mut FfiHost,
        request: *const FfiProviderRequest,
        out_component: *mut FfiComponent,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_instantiate_backup_agent_v2(
        host: *mut FfiHost,
        request: *const FfiBackupAgentRequest,
        out_component: *mut FfiComponent,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_android_app_image_host_component_destroy_v2(
        host: *mut FfiHost,
        component: *mut FfiComponent,
    );
    fn native_android_app_image_host_component_callback_owned_v2(
        host: *mut FfiHost,
        component: *const FfiComponent,
        callback: *const c_void,
    ) -> u8;
    fn native_activitythread_binder_matches_descriptor_v1(
        binder: *mut AIBinder,
        expected_descriptor: FfiUtf8View,
    ) -> u8;
}

pub(crate) fn validate_remote_binder_descriptor(
    binder: &SpIBinder,
    expected_descriptor: &'static str,
) -> Result<(), String> {
    if !binder.is_remote() || !binder.is_binder_alive() {
        return Err(format!(
            "{expected_descriptor} capability is not a live cross-process Binder"
        ));
    }
    let matches = unsafe {
        native_activitythread_binder_matches_descriptor_v1(
            binder.as_raw(),
            FfiUtf8View::from_bytes(expected_descriptor.as_bytes()),
        )
    };
    if matches == 1 {
        Ok(())
    } else {
        Err(format!(
            "private Binder does not implement exact descriptor {expected_descriptor}"
        ))
    }
}

fn canonical_absolute(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn read_only_system_image_path(path: &Path) -> bool {
    [
        Path::new("/system"),
        Path::new("/system_ext"),
        Path::new("/product"),
        Path::new("/vendor"),
        Path::new("/odm"),
        Path::new("/apex"),
    ]
    .iter()
    .any(|root| path.starts_with(root) && path != *root)
}

/// Package-owned expected identity for one loadable application image.
///
/// `canonical_image_path` is independent from the launcher executable path. `image_id` is a
/// build-produced Package fact transported without ActivityThread deriving or hashing a path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NativeAppImageIdentity {
    pub native_libraries: Arc<crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo>,
    pub namespace_own_package: bool,
    pub package_name: String,
    pub user_id: u32,
    pub uid: u32,
    pub package_generation: u64,
    pub selected_isa: String,
    pub canonical_image_path: PathBuf,
    pub image_id: [u8; NATIVE_APP_IMAGE_ID_SIZE],
}

impl NativeAppImageIdentity {
    fn validate(&self) -> Result<(), NativeAppImageError> {
        if self.package_name.is_empty()
            || self.package_name.as_bytes().contains(&0)
            || self.user_id != self.uid / 100_000
            || self.package_generation == 0
            || self.selected_isa.is_empty()
            || self.selected_isa.as_bytes().contains(&0)
            || self.selected_isa.contains('/')
            || self.image_id.iter().all(|byte| *byte == 0)
        {
            return Err(NativeAppImageError::InvalidExpectedIdentity);
        }
        if !canonical_absolute(&self.canonical_image_path)
            || !read_only_system_image_path(&self.canonical_image_path)
        {
            return Err(NativeAppImageError::ImagePathNotReadOnlySystemImage);
        }
        Ok(())
    }
}

/// Immutable identity exported by the versioned image descriptor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NativeAppImageDescriptorIdentity {
    pub abi_version: u32,
    pub package_name: String,
    pub selected_isa: String,
    pub image_id: [u8; NATIVE_APP_IMAGE_ID_SIZE],
}

fn ffi_error(status: i32, buffer: &[c_char; HOST_ERROR_BUFFER_SIZE]) -> String {
    let length = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    let bytes = buffer[..length]
        .iter()
        .map(|byte| *byte as u8)
        .collect::<Vec<_>>();
    let message = String::from_utf8_lossy(&bytes);
    if message.is_empty() {
        format!("Native application image host status {status}")
    } else {
        format!("Native application image host status {status}: {message}")
    }
}

/// Domain-owned opaque component returned by the package image.
///
/// Provider and Backup adapters validate their own operations ABI before calling through it. Drop
/// destroys the application object first and only then releases the host's DSO lifetime reference.
pub(crate) struct NativeAppImageComponent {
    host: NonNull<FfiHost>,
    component: FfiComponent,
}

/// Immutable copy of this component's already validated image receipt. It owns
/// no APP instance/main-thread envelope. Every use independently roots its SAME
/// NativeAppImageHandle until address validation has returned.
pub(crate) struct NativeAppImageCallbackProvenance {
    host: NonNull<FfiHost>,
    component: FfiComponent,
}
// The resident CPP checker only reads immutable host image identity and
// operations bytes, never dereferences or dispatches component.instance.
unsafe impl Send for NativeAppImageCallbackProvenance {}
unsafe impl Sync for NativeAppImageCallbackProvenance {}
impl NativeAppImageCallbackProvenance {
    /// # Safety
    /// The same image/host remains strongly rooted across this synchronous call.
    pub(crate) unsafe fn callback_owned_by_image(&self, callback: *const c_void) -> bool {
        !callback.is_null() && native_android_app_image_host_component_callback_owned_v2(
            self.host.as_ptr(), &self.component, callback) == 1
    }
}

impl NativeAppImageComponent {
    /// Captures only immutable image provenance, never the main Rc. Its actual
    /// caller keeps the independent image guard through every subsequent use.
    pub(crate) fn callback_provenance(&self) -> NativeAppImageCallbackProvenance {
        NativeAppImageCallbackProvenance {
            host: self.host,
            component: FfiComponent {
                struct_size: self.component.struct_size,
                interface_abi_version: self.component.interface_abi_version,
                interface_struct_size: self.component.interface_struct_size,
                reserved: self.component.reserved,
                instance: self.component.instance,
                operations: self.component.operations,
                destroy_instance: self.component.destroy_instance,
                application_base: native_application_abi::ReferenceTransfer::empty(),
            },
        }
    }
    fn from_ffi(host: NonNull<FfiHost>, component: FfiComponent) -> Result<Self, String> {
        if component.struct_size != std::mem::size_of::<FfiComponent>() as u32
            || component.interface_abi_version == 0
            || component.interface_struct_size == 0
            || component.reserved != 0
            || component.operations.is_null()
            || (component.instance.is_null() != component.destroy_instance.is_none())
        {
            let mut rejected = component;
            unsafe {
                native_android_app_image_host_component_destroy_v2(host.as_ptr(), &mut rejected);
            }
            return Err("Native application image returned an invalid component".to_owned());
        }
        Ok(Self { host, component })
    }

    pub fn interface_abi_version(&self) -> u32 {
        self.component.interface_abi_version
    }

    pub fn interface_struct_size(&self) -> u32 {
        self.component.interface_struct_size
    }

    pub fn instance(&self) -> *mut c_void { self.component.instance }

    pub fn take_application_base(&mut self) -> Option<native_application_context_sdk::ApplicationReference> {
        let base = std::mem::replace(&mut self.component.application_base,
            native_application_abi::ReferenceTransfer::empty());
        // The C++ loader validates the resident reference operations before Rust reads its class.
        unsafe { base.take() }.and_then(native_application_context_sdk::ApplicationReference::from_owner_reference)
    }

    pub fn operations(&self) -> NonNull<c_void> {
        NonNull::new(self.component.operations.cast_mut())
            .expect("validated Native application component operations must remain non-null")
    }

    pub fn callback_owned_by_image(&self, callback: *const c_void) -> bool {
        !callback.is_null()
            && unsafe {
                native_android_app_image_host_component_callback_owned_v2(
                    self.host.as_ptr(),
                    &self.component,
                    callback,
                )
            } == 1
    }
}

fn close_domain_handles(handles: &[i32]) {
    for handle in handles {
        if *handle >= 0 {
            unsafe {
                let _ = close(*handle);
            }
        }
    }
}

pub(crate) fn invoke_domain_v1<E: From<String>>(
    instance: *mut c_void,
    dispatch: impl FnOnce(*mut c_void, *const FfiDomainRequestV1,
        *mut FfiDomainResponseV1) -> Result<i32, E>,
    operation: u32,
    payload: &[u8],
    handles: &[i32],
    host_context: *mut c_void,
    host_dispatch: Option<FfiDomainDispatchV1>,
) -> Result<DomainCallResult, E> {
    if payload.len() > DOMAIN_MAX_PAYLOAD_SIZE || handles.len() > DOMAIN_MAX_HANDLES {
        return Err("Native application domain request exceeds its V1 bounds".to_owned().into());
    }
    let payload_size = u64::try_from(payload.len())
        .map_err(|_| "Native application domain request size overflow".to_owned())?;
    let handle_count = u32::try_from(handles.len())
        .map_err(|_| "Native application domain handle count overflow".to_owned())?;
    let request = FfiDomainRequestV1 {
        struct_size: std::mem::size_of::<FfiDomainRequestV1>() as u32,
        operation,
        payload: if payload.is_empty() {
            std::ptr::null()
        } else {
            payload.as_ptr()
        },
        payload_size,
        handles: if handles.is_empty() {
            std::ptr::null()
        } else {
            handles.as_ptr()
        },
        handle_count,
        reserved: 0,
        host_context,
        host_dispatch,
    };
    let mut response_payload = vec![0_u8; DOMAIN_MAX_PAYLOAD_SIZE];
    let mut response_handles = vec![-1_i32; DOMAIN_MAX_HANDLES];
    let mut error_buffer = vec![0_u8; DOMAIN_ERROR_BUFFER_SIZE];
    let mut response = FfiDomainResponseV1 {
        struct_size: std::mem::size_of::<FfiDomainResponseV1>() as u32,
        reserved: 0,
        payload: response_payload.as_mut_ptr(),
        payload_capacity: response_payload.len() as u64,
        payload_size: 0,
        handles: response_handles.as_mut_ptr(),
        handle_capacity: response_handles.len() as u32,
        handle_count: 0,
        error_buffer: error_buffer.as_mut_ptr(),
        error_capacity: error_buffer.len() as u32,
        error_size: 0,
    };
    let status = match dispatch(instance, &request, &mut response) {
        Ok(status) => status,
        Err(failure) => {
            close_domain_handles(&response_handles);
            return Err(failure);
        }
    };
    let response_shape_valid = response.struct_size
        == std::mem::size_of::<FfiDomainResponseV1>() as u32
        && response.reserved == 0
        && response.payload == response_payload.as_mut_ptr()
        && response.payload_capacity == response_payload.len() as u64
        && response.handles == response_handles.as_mut_ptr()
        && response.handle_capacity == response_handles.len() as u32
        && response.error_buffer == error_buffer.as_mut_ptr()
        && response.error_capacity == error_buffer.len() as u32;
    let payload_size = usize::try_from(response.payload_size).ok();
    let handle_count = usize::try_from(response.handle_count).ok();
    let error_size = usize::try_from(response.error_size).ok();
    if !response_shape_valid
        || payload_size.map_or(true, |size| size > response_payload.len())
        || handle_count.map_or(true, |count| count > response_handles.len())
        || error_size.map_or(true, |size| size > error_buffer.len())
    {
        close_domain_handles(&response_handles);
        return Err("Native application domain returned a malformed V1 response".to_owned().into());
    }
    let payload_size = payload_size.expect("validated payload size");
    let handle_count = handle_count.expect("validated handle count");
    let error_size = error_size.expect("validated error size");
    close_domain_handles(&response_handles[handle_count..]);
    response_payload.truncate(payload_size);
    response_handles.truncate(handle_count);
    error_buffer.truncate(error_size);
    let error = std::str::from_utf8(&error_buffer)
        .map_err(|_| {
            close_domain_handles(&response_handles);
            "Native application domain returned a non-UTF-8 error".to_owned()
        })?
        .to_owned();
    if error.as_bytes().contains(&0) {
        close_domain_handles(&response_handles);
        return Err("Native application domain returned a NUL-containing error".to_owned().into());
    }
    if status == HOST_OK && !error.is_empty() {
        close_domain_handles(&response_handles);
        return Err("Native application domain returned an error on a success path".to_owned().into());
    }
    if status != HOST_OK && !response_handles.is_empty() {
        close_domain_handles(&response_handles);
        response_handles.clear();
        return Err("Native application domain returned handles on an error path".to_owned().into());
    }
    Ok(DomainCallResult {
        status,
        payload: response_payload,
        handles: response_handles,
        error,
    })
}

/// Strict decoder for the one exact managed-uncaught-crash outcome defined by the V2 app-image
/// lifecycle ABI.  It deliberately does not reuse the UTF-8 domain decoder: Java strings are
/// raw UTF-16 here, including unpaired surrogate code units, and the field order/nullability is
/// the API-34 `ApplicationErrorReport.ParcelableCrashInfo` Parcel order.
struct ParcelableCrashInfoDecoder<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ParcelableCrashInfoDecoder<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(size)
            .ok_or_else(|| "Native application exact crash payload offset overflow".to_owned())?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| "Native application exact crash payload is truncated".to_owned())?;
        self.offset = end;
        Ok(value)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("four-byte slice"),
        ))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(
            self.take(4)?.try_into().expect("four-byte slice"),
        ))
    }

    fn optional_utf16(&mut self) -> Result<Option<Vec<u16>>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => {
                let count = usize::try_from(self.u32()?).map_err(|_| {
                    "Native application exact crash UTF-16 length overflows usize".to_owned()
                })?;
                let byte_count =
                    count
                        .checked_mul(std::mem::size_of::<u16>())
                        .ok_or_else(|| {
                            "Native application exact crash UTF-16 byte length overflow".to_owned()
                        })?;
                let bytes = self.take(byte_count)?;
                let mut utf16 = Vec::with_capacity(count);
                for code_unit in bytes.chunks_exact(std::mem::size_of::<u16>()) {
                    utf16.push(u16::from_le_bytes(
                        code_unit.try_into().expect("two-byte UTF-16 code unit"),
                    ));
                }
                Ok(Some(utf16))
            }
            _ => Err(
                "Native application exact crash has an invalid UTF-16 presence marker".to_owned(),
            ),
        }
    }

    fn finish(self) -> Result<(), String> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err("Native application exact crash payload has trailing bytes".to_owned())
        }
    }
}

fn require_nonempty_exact_crash_field(
    name: &'static str,
    value: Option<Vec<u16>>,
) -> Result<Vec<u16>, String> {
    match value {
        Some(value) if !value.is_empty() => Ok(value),
        _ => Err(format!(
            "Native application exact crash is missing required {name}"
        )),
    }
}

fn validate_sanitized_exact_crash_field(
    name: &'static str,
    value: Option<&[u16]>,
) -> Result<(), String> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.len() <= CRASH_INFO_SANITIZED_LIMIT_UTF16 {
        return Ok(());
    }

    let replacement_end = value
        .len()
        .checked_sub(CRASH_INFO_SANITIZED_EDGE_UTF16)
        .ok_or_else(|| format!("Native application exact crash has invalid {name}"))?;
    let replacement = value
        .get(CRASH_INFO_SANITIZED_EDGE_UTF16..replacement_end)
        .ok_or_else(|| format!("Native application exact crash has invalid {name}"))?;
    const PREFIX: &[u8] = b"\n[TRUNCATED ";
    const SUFFIX: &[u8] = b" CHARS]\n";
    if replacement.len() <= PREFIX.len() + SUFFIX.len()
        || !replacement.get(..PREFIX.len()).map_or(false, |actual| {
            actual
                .iter()
                .copied()
                .eq(PREFIX.iter().copied().map(u16::from))
        })
        || !replacement
            .get(replacement.len() - SUFFIX.len()..)
            .map_or(false, |actual| {
                actual
                    .iter()
                    .copied()
                    .eq(SUFFIX.iter().copied().map(u16::from))
            })
    {
        return Err(format!(
            "Native application exact crash {name} bypassed API-34 sanitization"
        ));
    }
    let digits = &replacement[PREFIX.len()..replacement.len() - SUFFIX.len()];
    if digits.first() == Some(&u16::from(b'0')) {
        return Err(format!(
            "Native application exact crash {name} has a non-canonical truncation count"
        ));
    }
    let mut truncated = 0_u32;
    for digit in digits {
        if !(u16::from(b'0')..=u16::from(b'9')).contains(digit) {
            return Err(format!(
                "Native application exact crash {name} has an invalid truncation count"
            ));
        }
        truncated = truncated
            .checked_mul(10)
            .and_then(|count| count.checked_add(u32::from(*digit - u16::from(b'0'))))
            .ok_or_else(|| {
                format!("Native application exact crash {name} truncation count overflows")
            })?;
    }
    if truncated == 0
        || truncated
            > u32::try_from(i32::MAX as usize - CRASH_INFO_SANITIZED_LIMIT_UTF16)
                .expect("API-34 sanitized length bound fits u32")
    {
        return Err(format!(
            "Native application exact crash {name} has an impossible truncation count"
        ));
    }
    Ok(())
}

pub(crate) fn decode_exact_uncaught_crash(
    payload: &[u8],
) -> Result<NativeAppImageParcelableCrashInfo, String> {
    let mut decoder = ParcelableCrashInfoDecoder::new(payload);
    if decoder.u32()? != PARCELABLE_CRASH_INFO_SCHEMA_V1 {
        return Err("Native application exact crash has an unsupported schema".to_owned());
    }
    let exception_handler_class_name =
        require_nonempty_exact_crash_field("exceptionHandlerClassName", decoder.optional_utf16()?)?;
    let exception_class_name =
        require_nonempty_exact_crash_field("exceptionClassName", decoder.optional_utf16()?)?;
    let exception_message = decoder.optional_utf16()?;
    let throw_file_name = decoder.optional_utf16()?;
    let throw_class_name =
        require_nonempty_exact_crash_field("throwClassName", decoder.optional_utf16()?)?;
    let throw_method_name =
        require_nonempty_exact_crash_field("throwMethodName", decoder.optional_utf16()?)?;
    let throw_line_number = decoder.i32()?;
    let stack_trace = require_nonempty_exact_crash_field("stackTrace", decoder.optional_utf16()?)?;
    let crash_tag = decoder.optional_utf16()?;
    if crash_tag.is_some() {
        return Err("Native application exact crash unexpectedly carries crashTag".to_owned());
    }
    decoder.finish()?;
    validate_sanitized_exact_crash_field("exceptionMessage", exception_message.as_deref())?;
    validate_sanitized_exact_crash_field("stackTrace", Some(&stack_trace))?;
    Ok(NativeAppImageParcelableCrashInfo {
        exception_handler_class_name,
        exception_class_name,
        exception_message,
        throw_file_name,
        throw_class_name,
        throw_method_name,
        throw_line_number,
        stack_trace,
        crash_tag,
    })
}

fn release_lifecycle_response_binder(binder: *mut c_void) {
    if !binder.is_null() {
        unsafe { aibinder_dec_strong(binder.cast()) };
    }
}

pub(crate) fn invoke_activity_lifecycle_v2(
    component: &NativeAppImageComponent,
    dispatch: FfiActivityLifecycleDispatchV2,
    request: &FfiActivityLifecycleRequestV2,
) -> Result<(), ActivityThreadStartupError> {
    if request.struct_size != std::mem::size_of::<FfiActivityLifecycleRequestV2>() as u32
        // V2 also carries restart, save, restore, PiP-requested (16), and
        // user-leave-hint (17) at the original Activity lifecycle boundary.
        // Only create, post-create, save and restore carry state.
        || !(1..=17).contains(&request.operation)
        || (!matches!(request.operation, 1 | 7 | 14 | 15)
            && (!request.state.is_null() || !request.persistent_state.is_null()
                || request.persistent_overload))
        || !component.callback_owned_by_image(dispatch as *const c_void)
    {
        return Err("invalid Native Activity lifecycle request".into());
    }
    let failure = unsafe { dispatch(component.instance(), request) };
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }.into())
    }
}

// Keep the existing lifecycle arguments and their borrowed API leases explicit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn invoke_lifecycle_v2(
    component: &NativeAppImageComponent,
    dispatch: Option<FfiLifecycleDispatchV2>,
    operation: u32,
    payload: &[u8],
    host_context: *const c_void,
    host_dispatch: Option<FfiLifecycleHostDispatchV2>,
    typed_dispatch: Option<FfiServiceLifecycleDispatchV3>,
    outer_application_reference: *const native_application_abi::Reference,
    receiver_context: *const native_application_abi::Context,
    source_binding: *const native_application_abi::SourceBinding,
) -> Result<LifecycleCallResult, String> {
    if payload.len() > DOMAIN_MAX_PAYLOAD_SIZE
        || (host_context.is_null() != host_dispatch.is_none())
        || (dispatch.is_none() && typed_dispatch.is_none())
        || dispatch.map_or(false, |callback| !component.callback_owned_by_image(callback as *const c_void))
        || typed_dispatch.map_or(false, |callback| !component.callback_owned_by_image(callback as *const c_void))
    {
        return Err("invalid Native application lifecycle V2 request".to_owned());
    }
    let request = FfiLifecycleRequestV2 {
        struct_size: std::mem::size_of::<FfiLifecycleRequestV2>() as u32,
        operation,
        payload: if payload.is_empty() {
            std::ptr::null()
        } else {
            payload.as_ptr()
        },
        payload_size: payload.len() as u64,
        host_context,
        host_dispatch,
        outer_application_reference,
        receiver_context,
        source_binding,
    };
    let mut response_payload = vec![0_u8; DOMAIN_MAX_PAYLOAD_SIZE];
    let mut error_buffer = vec![0_u8; DOMAIN_ERROR_BUFFER_SIZE];
    let mut response = FfiLifecycleResponseV2 {
        struct_size: std::mem::size_of::<FfiLifecycleResponseV2>() as u32,
        reserved: 0,
        payload: response_payload.as_mut_ptr(),
        payload_capacity: response_payload.len() as u64,
        payload_size: 0,
        error_buffer: error_buffer.as_mut_ptr(),
        error_capacity: error_buffer.len() as u32,
        error_size: 0,
        binder: std::ptr::null_mut(),
    };
    let mut status = NATIVE_APP_IMAGE_LIFECYCLE_ERROR;
    let failure = if let Some(dispatch) = typed_dispatch {
        let failure = unsafe { dispatch(component.instance(), &request, &mut response, &mut status) };
        if failure.is_null() { None } else { Some(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure)
        }) }
    } else { status = unsafe { dispatch.expect("validated lifecycle dispatcher")(
        component.instance(), &request, &mut response) }; None };
    let shape_valid = response.struct_size == std::mem::size_of::<FfiLifecycleResponseV2>() as u32
        && response.reserved == 0
        && response.payload == response_payload.as_mut_ptr()
        && response.payload_capacity == response_payload.len() as u64
        && response.error_buffer == error_buffer.as_mut_ptr()
        && response.error_capacity == error_buffer.len() as u32;
    let payload_size = usize::try_from(response.payload_size).ok();
    let error_size = usize::try_from(response.error_size).ok();
    if !shape_valid
        || payload_size.map_or(true, |size| size > response_payload.len())
        || error_size.map_or(true, |size| size > error_buffer.len())
    {
        release_lifecycle_response_binder(response.binder);
        return Err("Native application lifecycle returned a malformed V2 response".to_owned());
    }
    response_payload.truncate(payload_size.expect("validated lifecycle payload size"));
    error_buffer.truncate(error_size.expect("validated lifecycle error size"));
    let error = std::str::from_utf8(&error_buffer)
        .map_err(|_| {
            release_lifecycle_response_binder(response.binder);
            "Native application lifecycle returned a non-UTF-8 error".to_owned()
        })?
        .to_owned();
    if error.as_bytes().contains(&0)
        || (status == NATIVE_APP_IMAGE_LIFECYCLE_OK && !error.is_empty())
    {
        release_lifecycle_response_binder(response.binder);
        return Err("Native application lifecycle returned an invalid error result".to_owned());
    }
    if let Some(failure) = failure {
        release_lifecycle_response_binder(response.binder);
        if status != NATIVE_APP_IMAGE_LIFECYCLE_ERROR || !response_payload.is_empty() {
            return Err("Native Service typed failure returned incompatible success/payload".to_owned());
        }
        return Ok(LifecycleCallResult::OriginalFailure(failure));
    }
    if status == NATIVE_APP_IMAGE_LIFECYCLE_UNCAUGHT_CRASH {
        if !error.is_empty() {
            release_lifecycle_response_binder(response.binder);
            return Err(
                "Native application exact crash returned a string error instead of an exact payload"
                    .to_owned(),
            );
        }
        if !response.binder.is_null() {
            release_lifecycle_response_binder(response.binder);
            return Err("Native application exact crash returned a Binder".to_owned());
        }
        return decode_exact_uncaught_crash(&response_payload)
            .map(LifecycleCallResult::ExactUncaughtCrash);
    }
    if status != NATIVE_APP_IMAGE_LIFECYCLE_OK && !response.binder.is_null() {
        release_lifecycle_response_binder(response.binder);
        return Err("Native application lifecycle returned a Binder on an error path".to_owned());
    }
    if status == NATIVE_APP_IMAGE_LIFECYCLE_ERROR && !response_payload.is_empty() {
        return Err("Native application lifecycle returned a payload on an error path".to_owned());
    }
    let binder = if response.binder.is_null() {
        None
    } else {
        Some(unsafe {
            new_spibinder(response.binder.cast())
                .expect("non-null transferred AIBinder must construct an SpIBinder")
        })
    };
    Ok(LifecycleCallResult::Returned {
        status,
        payload: response_payload,
        error,
        binder,
    })
}

pub(crate) struct DomainEncoder {
    bytes: Vec<u8>,
}

impl DomainEncoder {
    pub fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    fn extend(&mut self, bytes: &[u8]) -> Result<(), String> {
        let new_len = self
            .bytes
            .len()
            .checked_add(bytes.len())
            .ok_or_else(|| "Native application domain payload size overflow".to_owned())?;
        if new_len > DOMAIN_MAX_PAYLOAD_SIZE {
            return Err("Native application domain payload exceeds its V1 bound".to_owned());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    pub fn u8(&mut self, value: u8) -> Result<(), String> {
        self.extend(&[value])
    }

    pub fn bool(&mut self, value: bool) -> Result<(), String> {
        self.u8(u8::from(value))
    }

    pub fn u32(&mut self, value: u32) -> Result<(), String> {
        self.extend(&value.to_le_bytes())
    }

    pub fn i32(&mut self, value: i32) -> Result<(), String> {
        self.extend(&value.to_le_bytes())
    }

    pub fn u64(&mut self, value: u64) -> Result<(), String> {
        self.extend(&value.to_le_bytes())
    }

    pub fn i64(&mut self, value: i64) -> Result<(), String> {
        self.extend(&value.to_le_bytes())
    }

    pub fn bytes(&mut self, value: &[u8]) -> Result<(), String> {
        let size = u32::try_from(value.len())
            .map_err(|_| "Native application domain byte string is too large".to_owned())?;
        self.u32(size)?;
        self.extend(value)
    }

    pub fn string(&mut self, value: &str) -> Result<(), String> {
        if value.as_bytes().contains(&0) {
            return Err("Native application domain string contains NUL".to_owned());
        }
        self.bytes(value.as_bytes())
    }

    pub fn optional_string(&mut self, value: Option<&str>) -> Result<(), String> {
        self.bool(value.is_some())?;
        if let Some(value) = value {
            self.string(value)?;
        }
        Ok(())
    }

    pub fn count(&mut self, count: usize) -> Result<(), String> {
        self.u32(
            u32::try_from(count)
                .map_err(|_| "Native application domain collection is too large".to_owned())?,
        )
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

pub(crate) struct DomainDecoder<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> DomainDecoder<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() > DOMAIN_MAX_PAYLOAD_SIZE {
            return Err("Native application domain response exceeds its V1 bound".to_owned());
        }
        Ok(Self { bytes, offset: 0 })
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(size)
            .ok_or_else(|| "Native application domain response offset overflow".to_owned())?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| "Native application domain response is truncated".to_owned())?;
        self.offset = end;
        Ok(value)
    }

    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    pub fn bool(&mut self) -> Result<bool, String> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("Native application domain response has an invalid boolean".to_owned()),
        }
    }

    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("four-byte slice"),
        ))
    }

    pub fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(
            self.take(4)?.try_into().expect("four-byte slice"),
        ))
    }

    pub fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("eight-byte slice"),
        ))
    }

    pub fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(
            self.take(8)?.try_into().expect("eight-byte slice"),
        ))
    }

    pub fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let size = usize::try_from(self.u32()?)
            .map_err(|_| "Native application domain byte length overflow".to_owned())?;
        Ok(self.take(size)?.to_vec())
    }

    pub fn string(&mut self) -> Result<String, String> {
        let value = self.bytes()?;
        if value.contains(&0) {
            return Err("Native application domain response string contains NUL".to_owned());
        }
        String::from_utf8(value)
            .map_err(|_| "Native application domain response string is not UTF-8".to_owned())
    }

    pub fn optional_string(&mut self) -> Result<Option<String>, String> {
        if self.bool()? {
            Ok(Some(self.string()?))
        } else {
            Ok(None)
        }
    }

    pub fn count(&mut self) -> Result<usize, String> {
        let count = usize::try_from(self.u32()?)
            .map_err(|_| "Native application domain collection count overflow".to_owned())?;
        if count > self.bytes.len() {
            return Err(
                "Native application domain collection count exceeds payload bound".to_owned(),
            );
        }
        Ok(count)
    }

    pub fn finish(self) -> Result<(), String> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err("Native application domain response has trailing bytes".to_owned())
        }
    }
}

impl Drop for NativeAppImageComponent {
    fn drop(&mut self) {
        // Observe the real allocating image's release, not merely onDestroy or
        // an outer wrapper's Drop entry. Keep only scalar correlation data; the
        // callback/host may unload code and invalidate all component pointers.
        let observed = rustutils::system_properties::read_bool("debug.native.lifetime", false)
            .unwrap_or(false).then_some((self.component.instance as usize,
                self.component.operations as usize, self.component.interface_abi_version));
        if let Some((instance, operations, abi)) = observed {
            crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeLifetime",
                &format!("event=component_release boundary=enter instance=0x{instance:x} operations=0x{operations:x} abi={abi}"));
        }
        unsafe {
            native_android_app_image_host_component_destroy_v2(
                self.host.as_ptr(),
                &mut self.component,
            );
        }
        if let Some((instance, operations, abi)) = observed {
            crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeLifetime",
                &format!("event=component_release boundary=return instance=0x{instance:x} operations=0x{operations:x} abi={abi}"));
        }
    }
}

/// One host wrapper around the exact loaded image descriptor.
///
/// A production implementation retains the C++ loader owner for at least the lifetime of this
/// object. Every constructor dispatches through callbacks in that same descriptor; an
/// implementation must never substitute a process-global or default factory.
pub(crate) trait NativeAppImageFactory: Send + Sync + 'static {
    fn descriptor_identity(&self) -> &NativeAppImageDescriptorIdentity;

    // Only the actual C++ loader can supply a resident library handle. Test descriptors
    // without a platform load cannot issue the SettingsProvider image loan.
    fn platform_library(&self) -> Option<NonNull<c_void>>;
    fn mark_code_entered(&self);

    fn instantiate_application(
        &self,
        payload: &[u8],
        host_context: *const c_void,
        host_dispatch: Option<FfiLifecycleHostDispatchV2>,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError>;

    fn instantiate_service(
        &self,
        class_name: &str,
        payload: &[u8],
        host_context: *const c_void,
        host_dispatch: FfiLifecycleHostDispatchV2,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError>;

    fn instantiate_receiver(
        &self,
        class_name: &str,
        payload: &[u8],
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError>;

    fn instantiate_activity(
        &self,
        class_name: &str,
        payload: &[u8],
    ) -> Result<NativeActivityComponent, ActivityThreadStartupError>;

    fn instantiate_provider(
        &self,
        class_name: &str,
        split_name: Option<&str>,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError>;

    fn instantiate_backup_agent(
        &self,
        declared_agent_name: Option<&str>,
    ) -> Result<NativeAppImageComponent, String>;
}

/// Stateless Rust adapter for the owner-local C++ linker host.
pub(crate) struct PlatformNativeAppImageHost;

struct PlatformNativeAppImageFactory {
    host: NonNull<FfiHost>,
    descriptor: NativeAppImageDescriptorIdentity,
}

// The opaque owner contains only immutable descriptor/linker state and an atomic lifetime count.
// Application callbacks remain synchronous; the C++ host performs no background work.
unsafe impl Send for PlatformNativeAppImageFactory {}
unsafe impl Sync for PlatformNativeAppImageFactory {}

impl Drop for PlatformNativeAppImageFactory {
    fn drop(&mut self) {
        unsafe {
            native_android_app_image_host_release_v2(self.host.as_ptr());
        }
    }
}

impl PlatformNativeAppImageFactory {
    fn instantiate_lifecycle(
        &self,
        mut request: FfiFactoryRequestV2,
        call: impl FnOnce(*const FfiFactoryRequestV2, *mut FfiComponent, *mut c_char, usize) -> i32,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        // This slot is mutated through the request by the synchronous C++/APP
        // call. Issue its raw pointer from this cell, without an exclusive Rust
        // reference spanning that foreign write or a later reborrow of the slot.
        let original_failure = UnsafeCell::new(std::ptr::null_mut());
        request.original_failure = original_failure.get();
        let mut status = HOST_OK;
        let result = self.instantiate(|component, error, error_size| {
            status = call(&request, component, error, error_size);
            status
        });
        // The host does not retain the request/slot. The foreign call has
        // returned, so take its owned output once, leaving the slot empty.
        let original = unsafe { original_failure.get().replace(std::ptr::null_mut()) };
        if !original.is_null() {
            // The synchronous same-image constructor transfers this lease once.
            // Even a rejected status must retire its output while self's loader
            // is alive, never stringify it or leave it for a second adopter.
            let original = unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(
                original) };
            if status == 3 { return Err(ActivityThreadStartupError::Original(original)); }
            drop(result);
            drop(original);
            return Err("Native constructor failure/status ownership mismatch".into());
        }
        result.map_err(ActivityThreadStartupError::from)
    }

    fn instantiate(
        &self,
        call: impl FnOnce(*mut FfiComponent, *mut c_char, usize) -> i32,
    ) -> Result<NativeAppImageComponent, String> {
        let mut component = FfiComponent {
            struct_size: 0,
            interface_abi_version: 0,
            interface_struct_size: 0,
            reserved: 0,
            instance: std::ptr::null_mut(),
            operations: std::ptr::null(),
            destroy_instance: None,
            application_base: native_application_abi::ReferenceTransfer::empty(),
        };
        let mut error = [0 as c_char; HOST_ERROR_BUFFER_SIZE];
        let status = call(&mut component, error.as_mut_ptr(), HOST_ERROR_BUFFER_SIZE);
        if status != HOST_OK {
            return Err(ffi_error(status, &error));
        }
        NativeAppImageComponent::from_ffi(self.host, component)
    }
}

impl NativeAppImageFactory for PlatformNativeAppImageFactory {
    fn descriptor_identity(&self) -> &NativeAppImageDescriptorIdentity {
        &self.descriptor
    }

    fn platform_library(&self) -> Option<NonNull<c_void>> {
        unsafe { NonNull::new(native_android_app_image_host_library_v2(self.host.as_ptr())) }
    }

    fn mark_code_entered(&self) {
        unsafe { native_android_app_image_host_mark_code_entered_v2(self.host.as_ptr()) };
    }

    fn instantiate_application(
        &self,
        payload: &[u8],
        host_context: *const c_void,
        host_dispatch: Option<FfiLifecycleHostDispatchV2>,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        let request = FfiFactoryRequestV2 {
            struct_size: std::mem::size_of::<FfiFactoryRequestV2>() as u32,
            reserved: 0,
            class_name: FfiUtf8View::from_bytes(&[]),
            payload: payload.as_ptr(),
            payload_size: payload.len() as u64,
            host_context,
            host_dispatch,
            original_failure: std::ptr::null_mut(),
        };
        self.instantiate_lifecycle(request, |request, component, error, error_size| unsafe {
            native_android_app_image_host_instantiate_application_v2(
                self.host.as_ptr(),
                request,
                component,
                error,
                error_size,
            )
        })
    }

    fn instantiate_service(
        &self,
        class_name: &str,
        payload: &[u8],
        host_context: *const c_void,
        host_dispatch: FfiLifecycleHostDispatchV2,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        let request = FfiFactoryRequestV2 {
            struct_size: std::mem::size_of::<FfiFactoryRequestV2>() as u32,
            reserved: 0,
            class_name: FfiUtf8View::from_bytes(class_name.as_bytes()),
            payload: payload.as_ptr(),
            payload_size: payload.len() as u64,
            host_context,
            host_dispatch: Some(host_dispatch),
            original_failure: std::ptr::null_mut(),
        };
        self.instantiate_lifecycle(request, |request, component, error, error_size| unsafe {
            native_android_app_image_host_instantiate_service_v2(
                self.host.as_ptr(),
                request,
                component,
                error,
                error_size,
            )
        })
    }

    fn instantiate_receiver(
        &self,
        class_name: &str,
        payload: &[u8],
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        let request = FfiFactoryRequestV2 {
            struct_size: std::mem::size_of::<FfiFactoryRequestV2>() as u32,
            reserved: 0,
            class_name: FfiUtf8View::from_bytes(class_name.as_bytes()),
            payload: payload.as_ptr(),
            payload_size: payload.len() as u64,
            host_context: std::ptr::null(),
            host_dispatch: None,
            original_failure: std::ptr::null_mut(),
        };
        self.instantiate_lifecycle(request, |request, component, error, error_size| unsafe {
            native_android_app_image_host_instantiate_receiver_v2(
                self.host.as_ptr(),
                request,
                component,
                error,
                error_size,
            )
        })
    }

    fn instantiate_activity(
        &self,
        class_name: &str,
        payload: &[u8],
    ) -> Result<NativeActivityComponent, ActivityThreadStartupError> {
        let request = FfiActivityFactoryRequestV2 {
            struct_size: std::mem::size_of::<FfiActivityFactoryRequestV2>() as u32,
            interface_abi_version: 6,
            class_name: FfiUtf8View::from_bytes(class_name.as_bytes()),
            payload: payload.as_ptr(),
            payload_size: payload.len() as u64,
        };
        let mut result = FfiActivityFactoryResultV2 {
            struct_size: std::mem::size_of::<FfiActivityFactoryResultV2>() as u32,
            base_present: 0,
            component: FfiComponent {
                struct_size: 0, interface_abi_version: 0, interface_struct_size: 0, reserved: 0,
                instance: std::ptr::null_mut(), operations: std::ptr::null(), destroy_instance: None,
                application_base: native_application_abi::ReferenceTransfer::empty(),
            },
            base: FfiActivityBaseReference::empty(),
            actual_class_name: std::ptr::null(), actual_class_name_length: 0,
        };
        let mut failure = std::ptr::null_mut();
        let mut error = [0 as c_char; HOST_ERROR_BUFFER_SIZE];
        let status = unsafe {
            native_android_app_image_host_instantiate_activity_v2(
                self.host.as_ptr(), &request, &mut result, &mut failure,
                error.as_mut_ptr(), HOST_ERROR_BUFFER_SIZE,
            )
        };
        if !failure.is_null() {
            // The host destroys every rejected component/base output before transferring this lease.
            // It never substitutes a diagnostic for a producer's original constructor failure.
            return Err(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(failure)
            }.into());
        }
        if status != HOST_OK { return Err(ffi_error(status, &error).into()); }
        // The same-cohort C++ host validates the result header, presence and constructor
        // provenance, and cleans rejected outputs. A success reference comes only from the
        // real APP's Activity() superclass construction, never a host/H substitute.
        let base = unsafe { result.base.take() }.expect("host validated the Activity reference");
        let base = match unsafe { crate::native_activity::ActivityBaseReference::from_owned_reference(base) } {
            Ok(base) => base,
            Err(reference) => {
                // Resident original operations release this rejected lease. The component
                // is destroyed while this host/image is still held at the constructor call.
                let mut rejected = result.component;
                unsafe { native_android_app_image_host_component_destroy_v2(self.host.as_ptr(),
                    &mut rejected); }
                drop(reference);
                return Err("Native Activity factory base owner mismatch".into());
            }
        };
        // The host checks the borrowed non-null UTF16 range while the actual component is
        // alive. Copy before adopting/dropping either output; no requested-name fallback.
        let actual_class_name = unsafe { std::slice::from_raw_parts(
            result.actual_class_name, result.actual_class_name_length) }.to_vec();
        let component = NativeAppImageComponent::from_ffi(self.host, result.component)
            .map_err(ActivityThreadStartupError::from)?;
        Ok(NativeActivityComponent { component, base, actual_class_name })
    }

    fn instantiate_provider(
        &self,
        class_name: &str,
        split_name: Option<&str>,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        let mut original_failure = std::ptr::null_mut();
        let request = FfiProviderRequest {
            struct_size: std::mem::size_of::<FfiProviderRequest>() as u32,
            reserved: 0,
            class_name: FfiUtf8View::from_bytes(class_name.as_bytes()),
            split_name: FfiUtf8View::from_bytes(split_name.unwrap_or_default().as_bytes()),
            original_failure: &mut original_failure,
        };
        let result = self.instantiate(|component, error, error_size| unsafe {
            native_android_app_image_host_instantiate_provider_v2(
                self.host.as_ptr(),
                &request,
                component,
                error,
                error_size,
            )
        });
        if !original_failure.is_null() {
            return Err(ActivityThreadStartupError::Original(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(original_failure)
            }));
        }
        result.map_err(ActivityThreadStartupError::from)
    }

    fn instantiate_backup_agent(
        &self,
        declared_agent_name: Option<&str>,
    ) -> Result<NativeAppImageComponent, String> {
        let request = FfiBackupAgentRequest {
            struct_size: std::mem::size_of::<FfiBackupAgentRequest>() as u32,
            reserved: 0,
            declared_agent_name: FfiUtf8View::from_bytes(
                declared_agent_name.unwrap_or_default().as_bytes(),
            ),
        };
        self.instantiate(|component, error, error_size| unsafe {
            native_android_app_image_host_instantiate_backup_agent_v2(
                self.host.as_ptr(),
                &request,
                component,
                error,
                error_size,
            )
        })
    }
}

/// Proof supplied by the real C++ host after loading the exact Package-selected artifact.
///
/// `entry_symbol_identity` is the process-local address of the verified V2 entry symbol and is the
/// real loaded-image identity used to close registry races. The three booleans are receipts for
/// target-dependent operations Rust cannot reproduce without becoming a second linker owner.
pub(crate) struct NativeAppImageHostReceipt {
    pub image: Arc<dyn NativeAppImageFactory>,
    pub entry_symbol_identity: NonZeroUsize,
    pub descriptor_layout_verified: bool,
    pub entry_symbol_owner_verified: bool,
    pub read_only_system_image_verified: bool,
}

/// The sole external loading seam. Implementations may call the platform dynamic linker but must
/// not retain a second package/image registry. ActivityThread invokes this before a registry lock.
pub(crate) trait NativeAppImageHost: Send + Sync + 'static {
    fn load_verified_image(
        &self,
        expected: &NativeAppImageIdentity,
    ) -> Result<NativeAppImageHostReceipt, NativeAppImageError>;
}

impl NativeAppImageHost for PlatformNativeAppImageHost {
    fn load_verified_image(
        &self,
        expected: &NativeAppImageIdentity,
    ) -> Result<NativeAppImageHostReceipt, NativeAppImageError> {
        let namespace=super::native_library::package_namespace(
            &expected.native_libraries,&expected.canonical_image_path,expected.namespace_own_package)
            .map_err(NativeAppImageError::Original)?;
        let request = FfiHostLoadRequest {
            struct_size: std::mem::size_of::<FfiHostLoadRequest>() as u32,
            reserved: 0,
            package_name: FfiUtf8View::from_bytes(expected.package_name.as_bytes()),
            user_id: expected.user_id,
            uid: expected.uid,
            package_generation: expected.package_generation,
            selected_isa: FfiUtf8View::from_bytes(expected.selected_isa.as_bytes()),
            canonical_image_path: FfiUtf8View::from_bytes(
                expected.canonical_image_path.as_os_str().as_bytes(),
            ),
            image_id: expected.image_id,
            namespace,
        };
        let mut result = FfiHostLoadResult {
            struct_size: 0,
            descriptor_abi_version: 0,
            host: std::ptr::null_mut(),
            entry_symbol_identity: 0,
        };
        let mut error = [0 as c_char; HOST_ERROR_BUFFER_SIZE];
        let status = unsafe {
            native_android_app_image_host_load_v2(
                &request,
                &mut result,
                error.as_mut_ptr(),
                HOST_ERROR_BUFFER_SIZE,
            )
        };
        if status != HOST_OK {
            let message=ffi_error(status,&error);
            return Err(if status==-5{NativeAppImageError::Original(
                super::native_library::unsatisfied_link_error(&message))}else{NativeAppImageError::Host(message)});
        }
        let host = match NonNull::new(result.host) {
            Some(host) => host,
            None => return Err("Native application image host returned no owner".to_owned().into()),
        };
        let entry_symbol_identity = match NonZeroUsize::new(result.entry_symbol_identity) {
            Some(identity) => identity,
            None => {
                unsafe { native_android_app_image_host_release_v2(host.as_ptr()) };
                return Err(
                    "Native application image host returned no loaded-image identity".to_owned().into(),
                );
            }
        };
        if result.struct_size < std::mem::size_of::<FfiHostLoadResult>() as u32 {
            unsafe { native_android_app_image_host_release_v2(host.as_ptr()) };
            return Err("Native application image host returned a truncated result".to_owned().into());
        }
        let descriptor = NativeAppImageDescriptorIdentity {
            abi_version: result.descriptor_abi_version,
            package_name: expected.package_name.clone(),
            selected_isa: expected.selected_isa.clone(),
            image_id: expected.image_id,
        };
        Ok(NativeAppImageHostReceipt {
            image: Arc::new(PlatformNativeAppImageFactory { host, descriptor }),
            entry_symbol_identity,
            descriptor_layout_verified: true,
            entry_symbol_owner_verified: true,
            read_only_system_image_verified: true,
        })
    }
}

/// Strong generation-bound handle retained by exactly one `ProcessLoadedPackage` entry.
pub(crate) struct NativeAppImageHandle {
    identity: NativeAppImageIdentity,
    loaded_image_identity: NonZeroUsize,
    image: Arc<dyn NativeAppImageFactory>,
}

/// Retained loan of the exact ActivityThread-loaded SettingsProvider image.
///
/// Only the real registration can bind this to its LoadedPackage image. Clones retain the
/// same descriptor, verified FD and C++ loader host; they do not load or reopen a library.
#[derive(Clone)]
pub struct NativeSettingsProviderImage {
    image: Arc<NativeAppImageHandle>,
}

impl NativeSettingsProviderImage {
    pub(crate) fn new(image: Arc<NativeAppImageHandle>) -> Result<Self, ActivityThreadStartupError> {
        if image.image.platform_library().is_none() {
            return Err("SettingsProvider requires the verified platform image host".into());
        }
        Ok(Self { image })
    }

    /// Returns the verified generic entry's live address as the same-DSO ownership witness.
    pub fn entry_symbol_identity(&self) -> usize {
        self.image.loaded_image_identity().get()
    }

    /// Borrows the same verified DSO for the owner-specific C++ operation-table verifier.
    ///
    /// # Safety
    /// The borrower must keep this loan alive through every use and callback RETURN. It must
    /// neither close the handle nor keep the raw handle without retaining this same loan.
    pub unsafe fn library_handle(&self) -> *mut c_void {
        self.image.image.platform_library()
            .expect("the admitted immutable platform host retains its library").as_ptr()
    }

    /// Keeps code resident before the first validated owner-specific constructor can escape it.
    pub fn mark_code_entered(&self) {
        self.image.image.mark_code_entered();
    }
}

impl NativeAppImageHandle {
    /// Loads and verifies an image without holding the LoadedPackage registry lock.
    pub fn load(
        host: &dyn NativeAppImageHost,
        expected: NativeAppImageIdentity,
    ) -> Result<Arc<Self>, NativeAppImageError> {
        expected.validate()?;
        let receipt = host.load_verified_image(&expected)?;
        if !receipt.descriptor_layout_verified
            || !receipt.entry_symbol_owner_verified
            || !receipt.read_only_system_image_verified
        {
            return Err(NativeAppImageError::UnverifiedHostReceipt);
        }
        let descriptor = receipt.image.descriptor_identity();
        if descriptor.abi_version != NATIVE_APP_IMAGE_ABI_VERSION {
            return Err(NativeAppImageError::AbiVersionMismatch {
                actual: descriptor.abi_version,
            });
        }
        if descriptor.package_name != expected.package_name
            || descriptor.selected_isa != expected.selected_isa
            || descriptor.image_id != expected.image_id
        {
            return Err(NativeAppImageError::DescriptorIdentityMismatch);
        }
        Ok(Arc::new(Self {
            identity: expected,
            loaded_image_identity: receipt.entry_symbol_identity,
            image: receipt.image,
        }))
    }

    pub fn identity(&self) -> &NativeAppImageIdentity {
        &self.identity
    }

    pub fn loaded_image_identity(&self) -> NonZeroUsize {
        self.loaded_image_identity
    }

    pub fn instantiate_application(
        self: &Arc<Self>,
        payload: &[u8],
        host_context: *const c_void,
        host_dispatch: Option<FfiLifecycleHostDispatchV2>,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        self.image
            .instantiate_application(payload, host_context, host_dispatch)
            .map_err(|error| self.constructor_failure("Application", None, error))
    }

    pub fn instantiate_service(
        self: &Arc<Self>,
        class_name: &str,
        payload: &[u8],
        host_context: *const c_void,
        host_dispatch: FfiLifecycleHostDispatchV2,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        self.image
            .instantiate_service(class_name, payload, host_context, host_dispatch)
            .map_err(|error| self.constructor_failure("Service", Some(class_name), error))
    }

    pub fn instantiate_receiver(
        self: &Arc<Self>,
        class_name: &str,
        payload: &[u8],
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        self.image.instantiate_receiver(class_name, payload)
            .map_err(|error| self.constructor_failure("BroadcastReceiver", Some(class_name), error))
    }

    fn constructor_boundary(&self, kind: &str, requested_class: Option<&str>, detail: String)
        -> ActivityThreadStartupError {
        // Existing Native failure channel, not a new log/probe or inferred
        // ClassNotFoundException. These are this actual caller's arguments and
        // SAME LoadedImage's already validated immutable Package/ELF tuple.
        // Application's wire class is absent; its encoded class is owned by
        // NativeImageApplication's actual data and added at that caller below.
        ActivityThreadStartupError::NativeBoundary(format!(
            "{detail}; Native constructor request kind={kind}, requested_class={requested_class:?}, loaded_image={:?}",
            self.identity))
    }

    fn constructor_failure(self: &Arc<Self>, kind: &str, requested_class: Option<&str>,
        error: ActivityThreadStartupError)
        -> ActivityThreadStartupError {
        match error {
            ActivityThreadStartupError::NativeBoundary(detail) =>
                self.constructor_boundary(kind, requested_class, detail),
            boundary => boundary,
        }
    }

    #[allow(dead_code)] // H has not yet received a real LaunchActivityItem from ATMS.
    pub fn instantiate_activity(
        self: &Arc<Self>,
        class_name: &str,
        payload: &[u8],
    ) -> Result<NativeActivityComponent, ActivityThreadStartupError> {
        self.image.instantiate_activity(class_name, payload)
            .map_err(|error| self.constructor_failure("Activity", Some(class_name), error))
    }

    pub fn instantiate_provider(
        self: &Arc<Self>,
        class_name: &str,
        split_name: Option<&str>,
    ) -> Result<NativeAppImageComponent, ActivityThreadStartupError> {
        self.image.instantiate_provider(class_name, split_name).map_err(|error| match error {
            ActivityThreadStartupError::NativeBoundary(detail) =>
                self.constructor_boundary("ContentProvider", Some(class_name), detail),
            boundary => boundary,
        })
    }

    pub fn instantiate_backup_agent(
        &self,
        declared_agent_name: Option<&str>,
    ) -> Result<NativeAppImageComponent, String> {
        self.image.instantiate_backup_agent(declared_agent_name)
    }
}

impl fmt::Debug for NativeAppImageHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeAppImageHandle")
            .field("identity", &self.identity)
            .field("loaded_image_identity", &self.loaded_image_identity)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) enum NativeAppImageError {
    InvalidExpectedIdentity,
    ImagePathNotReadOnlySystemImage,
    Host(String),
    Original(native_handler_runtime::CallbackFailure),
    UnverifiedHostReceipt,
    AbiVersionMismatch { actual: u32 },
    DescriptorIdentityMismatch,
}

impl fmt::Display for NativeAppImageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidExpectedIdentity => {
                formatter.write_str("invalid Native application image identity")
            }
            Self::ImagePathNotReadOnlySystemImage => formatter
                .write_str("Native application image path is not a canonical system image path"),
            Self::Original(failure) => fmt::Display::fmt(failure,formatter),
            Self::Host(message) => write!(formatter, "Native application image host: {message}"),
            Self::UnverifiedHostReceipt => {
                formatter.write_str("Native application image host receipt is incomplete")
            }
            Self::AbiVersionMismatch { actual } => write!(
                formatter,
                "Native application image ABI is {actual}, expected {NATIVE_APP_IMAGE_ABI_VERSION}"
            ),
            Self::DescriptorIdentityMismatch => formatter
                .write_str("Native application image descriptor does not match Package identity"),
        }
    }
}

impl std::error::Error for NativeAppImageError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_codec_is_fixed_width_little_endian_and_exact() {
        let mut encoder = DomainEncoder::new();
        encoder.u32(0x7856_3412).unwrap();
        encoder.i64(-7).unwrap();
        encoder.bool(true).unwrap();
        encoder.optional_string(Some("agent")).unwrap();
        encoder.bytes(&[0, 1, 2]).unwrap();
        let payload = encoder.finish();
        assert_eq!(&payload[..4], &[0x12, 0x34, 0x56, 0x78]);

        let mut decoder = DomainDecoder::new(&payload).unwrap();
        assert_eq!(decoder.u32().unwrap(), 0x7856_3412);
        assert_eq!(decoder.i64().unwrap(), -7);
        assert!(decoder.bool().unwrap());
        assert_eq!(decoder.optional_string().unwrap().as_deref(), Some("agent"));
        assert_eq!(decoder.bytes().unwrap(), vec![0, 1, 2]);
        decoder.finish().unwrap();
    }

    #[test]
    fn domain_codec_rejects_malformed_and_oversized_input() {
        assert!(DomainDecoder::new(&vec![0; DOMAIN_MAX_PAYLOAD_SIZE + 1]).is_err());
        assert!(DomainDecoder::new(&[2]).unwrap().bool().is_err());

        let mut trailing = DomainDecoder::new(&[0, 1]).unwrap();
        assert!(!trailing.bool().unwrap());
        assert!(trailing.finish().is_err());

        let count = u32::MAX.to_le_bytes();
        assert!(DomainDecoder::new(&count).unwrap().count().is_err());
    }
}

impl From<String> for NativeAppImageError {fn from(value:String)->Self{Self::Host(value)}}
impl From<NativeAppImageError> for super::ActivityThreadStartupError {
    fn from(error:NativeAppImageError)->Self{match error {
        NativeAppImageError::Original(error)=>Self::Original(error),
        other=>Self::NativeBoundary(other.to_string()),
    }}
}
