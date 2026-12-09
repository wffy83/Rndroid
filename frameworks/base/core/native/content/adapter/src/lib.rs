// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated-Rust Binder adapters for the Native API-34 Content path.
//!
//! This crate owns wire conversion and Binder-object lifetime only. Provider data, observer state,
//! provider lifecycle, permissions and process state remain in their frozen owners.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_attribution_source_client;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_attribution_source_client;
#[cfg(not(native_framework_libcore))]
extern crate self as native_content_adapter;
#[cfg(not(native_framework_libcore))]
extern crate native_slice;
#[cfg(not(native_framework_libcore))]
extern crate native_slice_spec;
#[cfg(not(native_framework_libcore))]
extern crate native_sqlite_runtime;

#[cfg(target_os = "android")]
mod cursor_transport;
#[cfg(target_os = "android")]
mod cursor_notification;
mod service_stub;
pub use service_stub::create_content_service_binder;

use binder::binder_impl::IBinderInternal;
use binder::binder_impl::{BorrowedParcel, ParcelableMetadata};
use binder::{
    BinderFeatures, DeathRecipient, IBinder, Interface, ParcelFileDescriptor, SpIBinder, Status,
    StatusCode, Strong, WpIBinder,
};
use crate::native_application_thread_client::ContentProviderInfoWireCodec;
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
#[cfg(target_os = "android")]
use native_handler_runtime::CallbackFailure;
use native_content_aidl::aidl::android::content::nativecontent::INativeContentObserver::{
    BnNativeContentObserver, INativeContentObserver,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProvider::{
    INativeContentProvider,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderConnection::BnNativeContentProviderConnection;
pub use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderConnection::INativeContentProviderConnection;
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderLifecycle::{
    BnNativeContentProviderLifecycle, INativeContentProviderLifecycle,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderPublication::{
    BnNativeContentProviderPublication, INativeContentProviderPublication,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentService::{
    INativeContentService,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeExternalProviderToken::BnNativeExternalProviderToken;
pub use native_content_aidl::aidl::android::content::nativecontent::INativeExternalProviderToken::INativeExternalProviderToken;
use native_content_aidl::aidl::android::content::nativecontent::NativeAcquiredProvider::NativeAcquiredProvider as WireAcquiredProvider;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderNotFound::NativeContentProviderNotFound as WireProviderNotFound;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderReference::NativeContentProviderReference as WireProviderReference;
use native_content_aidl::aidl::android::content::nativecontent::NativeCountedProviderReference::NativeCountedProviderReference as WireCountedReference;
use native_content_aidl::aidl::android::content::nativecontent::NativeLocalAcquiredProvider::NativeLocalAcquiredProvider as WireLocalAcquiredProvider;
use native_content_aidl::aidl::android::content::nativecontent::NativeNoReleaseProviderReference::NativeNoReleaseProviderReference as WireNoReleaseReference;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentAttribution::NativeContentAttribution as WireAttribution;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentCallResult::NativeContentCallResult as WireCallResult;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentMetaDataEntry::NativeContentMetaDataEntry as WireMetaDataEntry;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentMetaDataValue::NativeContentMetaDataValue as WireMetaDataValue;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentMutationResult::NativeContentMutationResult as WireMutationResult;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentNamedValue::NativeContentNamedValue as WireNamedValue;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentQueryResult::NativeContentQueryResult as WireQueryResult;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentUri::NativeContentUri as WireUri;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentValue::NativeContentValue as WireValue;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderPathPermission::NativeContentProviderPathPermission as WireProviderPathPermission;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderPattern::NativeContentProviderPattern as WireProviderPattern;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderProcessSeed::NativeContentProviderProcessSeed as WireProviderProcessSeed;
pub use native_content_aidl::aidl::android::content::nativecontent::NativeAcquiredExternalProvider::NativeAcquiredExternalProvider as NativeAcquiredExternalProviderWire;
pub use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderAcquireResult::NativeContentProviderAcquireResult as NativeContentProviderAcquireResultWire;
pub use native_content_aidl::aidl::android::content::nativecontent::NativePublishedContentProvider::NativePublishedContentProvider as NativePublishedContentProviderWire;
use crate::native_content_runtime::{
    AcquiredExternalProvider, AcquiredProvider, ContentArguments, ContentAttribution, ContentCall,
    ContentCallResult, ContentError, ContentFileDescriptor, ContentMutation, ContentMutationResult,
    ContentObserverBinder, ContentObserverChange, ContentObserverDispatch, ContentObserverDispatchFactory,
    ContentObserverServiceEndpoint, ContentObserverTransport,
    ContentObserverServiceNotifyRequest, ContentProviderConnection, ContentProviderEndpoint,
    ContentProviderLaunchSpec,
    ContentProviderLifecycleAuthority, ContentProviderProcessToken,
    ContentProviderPublicationAuthority, ContentQuery, ContentQueryResult,
    ContentRuntimeDiagnostics, ContentUri, ContentValue, ExternalProviderToken, MutationKind,
    ProviderDeathAuthority, ProviderDeathRegistration, ProviderReference,
    PublishedContentProvider,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::path::{Component, Path};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderInfo::NativeContentProviderInfo as NativeContentProviderInfoWire;

type WireProviderInfo = NativeContentProviderInfoWire;
type WireAcquiredExternalProvider = NativeAcquiredExternalProviderWire;
type WireAcquireResult = NativeContentProviderAcquireResultWire;
type WirePublishedProvider = NativePublishedContentProviderWire;

const VALUE_NULL: i32 = 0;
const VALUE_STRING: i32 = 1;
const VALUE_INTEGER: i32 = 2;
const VALUE_DOUBLE: i32 = 3;
const VALUE_BOOLEAN: i32 = 4;
const VALUE_BLOB: i32 = 5;
const VALUE_STRING_ARRAY: i32 = 6;
const VALUE_MEMORY_INT_ARRAY: i32 = 7;
const VALUE_PARCELABLE_LIST: i32 = 8;
const VALUE_INT_ARRAY: i32 = 11;
const VALUE_PARCELABLE: i32 = 12;

#[cfg(target_os = "android")]
mod content_parcelables;

#[derive(Debug, Default)]
struct ParcelableListParcel(Option<native_bundle_object_client::ParcelableList>);
impl ParcelableMetadata for ParcelableListParcel {
    fn get_descriptor() -> &'static str { "android.content.nativecontent.ParcelableListValue" }
}
impl binder::Parcelable for ParcelableListParcel {
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        self.0.as_ref().ok_or(StatusCode::UNEXPECTED_NULL)?.write_to_parcel(parcel)
            .map_err(|error| match error {
                native_bundle_object_client::WriteError::Parcel(status) => status,
                // This existing native Binder serializer cannot transport arbitrary callback
                // Throwables in its StatusCode return; do not fabricate a successful payload.
                native_bundle_object_client::WriteError::Callback(_) => StatusCode::FAILED_TRANSACTION,
            })
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        #[cfg(target_os = "android")]
        {
            self.0 = content_parcelables::read_list(parcel)?;
        }
        #[cfg(not(target_os = "android"))]
        {
            self.0 = native_bundle_object_client::ParcelableList::read_from_parcel(parcel)?;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct ParcelableParcel(Option<native_bundle_object_client::Parcelable>);
impl ParcelableMetadata for ParcelableParcel {
    fn get_descriptor() -> &'static str { "android.content.nativecontent.ParcelableValue" }
}
impl binder::Parcelable for ParcelableParcel {
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let value = self.0.as_ref().ok_or(StatusCode::UNEXPECTED_NULL)?;
        parcel.write(&Some(value.class_name().to_owned()))?;
        let result = value.write(parcel, 0);
        if !result.failure.is_null() {
            let original = unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(result.failure)
            };
            drop(original);
            return Err(StatusCode::FAILED_TRANSACTION);
        }
        binder::binder_impl::status_result(result.status)
    }

    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        #[cfg(target_os = "android")]
        {
            self.0 = content_parcelables::read(parcel)?;
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = parcel;
            return Err(StatusCode::INVALID_OPERATION);
        }
        #[cfg(target_os = "android")]
        Ok(())
    }
}

/// A typed Content value carried by the existing Binder ParcelableHolder. Local
/// calls retain the original MemoryIntArray object; only Parcel serialization
/// duplicates an FD and deserialization constructs a read-only mapping.
#[derive(Debug, Default)]
struct MemoryIntArrayParcel(Option<crate::native_content_runtime::MemoryIntArray>);

impl ParcelableMetadata for MemoryIntArrayParcel {
    fn get_descriptor() -> &'static str { "android.content.nativecontent.MemoryIntArrayValue" }
}
impl binder::Parcelable for MemoryIntArrayParcel {
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let array = self.0.as_ref().ok_or(StatusCode::UNEXPECTED_NULL)?;
        let fd = array.duplicate_fd().map_err(|_| StatusCode::BAD_VALUE)?;
        parcel.write(&ParcelFileDescriptor::new(File::from(fd)))
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let descriptor: ParcelFileDescriptor = parcel.read()?;
        let file = File::from(descriptor);
        self.0 = Some(crate::native_content_runtime::MemoryIntArray::from_owned_fd(file.into())
            .map_err(|_| StatusCode::BAD_VALUE)?);
        Ok(())
    }
}

const MUTATION_INSERT: i32 = 0;
const MUTATION_UPDATE: i32 = 1;
const MUTATION_DELETE: i32 = 2;

const REFERENCE_STABLE: i32 = 0;
const REFERENCE_UNSTABLE: i32 = 1;

use crate::native_content_runtime::binder_error::{content_error, content_status};

static NEXT_ADAPTER_ID: AtomicU64 = AtomicU64::new(1);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn arc_data_ptr_eq<T: ?Sized>(left: &Arc<T>, right: &Arc<T>) -> bool {
    std::ptr::eq(
        Arc::as_ptr(left) as *const (),
        Arc::as_ptr(right) as *const (),
    )
}

/// Allocates a wire-adapter object identity from the original process-shared sequence.
pub fn next_adapter_id(what: &str) -> Result<u64, ContentError> {
    let id = NEXT_ADAPTER_ID.fetch_add(1, Ordering::Relaxed);
    if id == 0 || id > i64::MAX as u64 {
        Err(ContentError::Operation(format!(
            "Native Content {what} identity space exhausted"
        )))
    } else {
        Ok(id)
    }
}

/// Reserves one process-wide ContentProvider endpoint identity for a local component host.
///
/// ActivityThread normally receives this identity from an imported Binder endpoint. The
/// SettingsProvider system-process image must know the same value before it constructs that
/// Binder, so Integration reserves it first and hands it to both sides. This is only identity
/// allocation; it creates no provider, registry entry, authority, or lifecycle state.
pub fn allocate_content_provider_endpoint_id() -> Result<u64, ContentError> {
    next_adapter_id("provider")
}


fn nonnegative_generation(value: i64, what: &str) -> Result<u64, ContentError> {
    u64::try_from(value).map_err(|_| ContentError::Operation(format!("negative {what} generation")))
}

fn wire_generation(value: u64, what: &str) -> Result<i64, ContentError> {
    i64::try_from(value)
        .map_err(|_| ContentError::Operation(format!("{what} generation does not fit AIDL long")))
}

const PATTERN_LITERAL: i32 = 0;
const PATTERN_PREFIX: i32 = 1;
const PATTERN_SIMPLE_GLOB: i32 = 2;
const PATTERN_ADVANCED_GLOB: i32 = 3;
const PATTERN_SUFFIX: i32 = 4;

const META_DATA_STRING: i32 = 0;
const META_DATA_BOOLEAN: i32 = 1;
const META_DATA_INTEGER: i32 = 2;
const META_DATA_FLOAT_BITS: i32 = 3;
const META_DATA_RESOURCE: i32 = 4;

const APPLICATION_FLAG_SYSTEM: u32 = 1 << 0;
const APPLICATION_FLAG_UPDATED_SYSTEM_APP: u32 = 1 << 7;
const PROVIDER_FLAG_SINGLE_USER: u32 = 0x4000_0000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPermissionPattern {
    pub pattern: String,
    pub kind: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPublicationPathPermission {
    pub pattern: String,
    pub kind: i32,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContentProviderMetaDataValue {
    String(String),
    Boolean(bool),
    Integer(i32),
    FloatBits(u32),
    Resource(u32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPublicationProcessSeed {
    pub package_name: String,
    pub process_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub runtime_path: String,
    pub target_sdk_version: i32,
    pub persistent: bool,
    pub debuggable: bool,
    pub profileable_from_shell: bool,
    pub system_app: bool,
    pub gwp_asan_mode: i32,
    pub memtag_mode: i32,
    pub native_heap_zero_initialized: i32,
    pub denied_permissions: Vec<String>,
    pub se_info: String,
}

/// Cross-package LoadedApk inputs joined from one Package generation and one live Storage
/// generation. This is a typed transport value only; ActivityThread owns the sole LoadedPackage
/// record and neither AMS nor this adapter retains it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderLoadedPackageInfo {
    pub selected_isa: String,
    pub native_image_path: String,
    pub native_image_id: [u8; 32],
    pub base_resource_path: String,
    pub split_resource_paths: Vec<String>,
    pub shared_library_resource_paths: Vec<String>,
    pub overlay_paths: Vec<String>,
    pub base_configuration_split_indices: Option<Vec<usize>>,
    pub storage_generation: u64,
    pub base_code_path: String,
    pub split_code_paths: BTreeMap<String, String>,
    pub shared_uid: bool,
    pub data_dir: String,
    pub credential_protected_data_dir: String,
    pub device_protected_data_dir: String,
    pub default_to_device_protected_storage: bool,
    pub app_data_allowed: bool,
    pub app_data_paths_verified: bool,
    pub credential_encrypted_storage_unlocked: bool,
    pub credential_protected_data_prepared: bool,
    pub device_protected_data_prepared: bool,
}

/// ApplicationInfo code and data paths from the same Package snapshot as ProviderInfo.
/// These describe paths, not filesystem existence, user-key state, or app-data preparation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderApplicationInfo {
    pub native_libraries: crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo,
    pub shared_uid: bool,
    pub base_code_path: String,
    pub split_code_paths: BTreeMap<String, String>,
    pub data_dir: String,
    pub credential_protected_data_dir: Option<String>,
    pub device_protected_data_dir: Option<String>,
    pub default_to_device_protected_storage: bool,
}

/// ProviderInfo/ApplicationInfo facts delivered to ActivityThread by the Package/AMS attach path.
/// This adapter validates and transports them but never treats them as authoritative state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderPublicationInfo {
    pub package_generation: u64,
    pub application_info: ContentProviderApplicationInfo,
    pub package_name: String,
    pub class_name: String,
    pub process_name: String,
    pub split_name: Option<String>,
    pub attribution_tags: Vec<String>,
    pub declared_raw_authority: String,
    pub declared_authority_segments: Vec<String>,
    pub registered_authority: Option<String>,
    pub registered_authority_segments: Vec<String>,
    pub user_id: i32,
    pub uid: u32,
    pub installed: bool,
    pub hidden: bool,
    pub stopped: bool,
    pub instant_app: bool,
    pub suspended: bool,
    pub virtual_preload: bool,
    pub component_manifest_enabled: bool,
    pub component_effective_enabled: bool,
    pub application_manifest_enabled: bool,
    pub application_effective_enabled: bool,
    pub exported: bool,
    pub direct_boot_aware: bool,
    pub visible_to_instant_apps: bool,
    pub read_permission: Option<String>,
    pub write_permission: Option<String>,
    pub grant_uri_permissions: bool,
    pub force_uri_permissions: bool,
    pub uri_permission_patterns: Vec<ContentProviderPermissionPattern>,
    pub path_permissions: Vec<ContentProviderPublicationPathPermission>,
    pub multiprocess: bool,
    pub init_order: i32,
    pub provider_flags: u32,
    pub single_user: bool,
    pub syncable: bool,
    pub system_app: bool,
    pub updated_system_app: bool,
    pub safe_mode_eligible: bool,
    pub target_sdk_version: i32,
    pub application_flags: u32,
    pub application_private_flags: u32,
    pub provider_meta_data: BTreeMap<String, ContentProviderMetaDataValue>,
    pub application_meta_data: BTreeMap<String, ContentProviderMetaDataValue>,
    /// `None` for the bound package. Cross-package local providers must carry the exact Package +
    /// Storage join needed to create their process-local LoadedPackage context.
    pub loaded_package: Option<ContentProviderLoadedPackageInfo>,
    pub process: ContentProviderPublicationProcessSeed,
}

pub struct PublishedContentProviderBinder {
    pub info: ContentProviderPublicationInfo,
    /// Exact Binder returned by the installed provider; publication never substitutes a proxy.
    pub provider: Strong<dyn INativeContentProvider>,
}

/// Retains the original nullable holder fields without acquiring another AMS reference.
/// Generated structured parcelables are not Clone; Binder leases keep their same identities.
pub fn retain_provider_holder(holder: &WireAcquiredProvider) -> WireAcquiredProvider {
    WireAcquiredProvider {
        r#provider: holder.r#provider.clone(),
        r#authorities: holder.r#authorities.clone(),
        r#reference: match &holder.r#reference {
            WireProviderReference::Counted(counted) =>
                WireProviderReference::Counted(WireCountedReference {
                    r#connection: counted.r#connection.clone(),
                    r#generation: counted.r#generation,
                    r#referenceKind: counted.r#referenceKind,
                }),
            WireProviderReference::NoRelease(_) =>
                WireProviderReference::NoRelease(WireNoReleaseReference::default()),
        },
    }
}

/// Remote result returned by AMS. `connection_generation` is the AMS connection identity used to
/// reject stale/ABA holders; the Binder adapter never substitutes its own registry identity.
#[derive(Clone)]
pub struct RemoteContentProviderAcquireResult {
    pub acquired: AcquiredProvider,
    pub reference: Option<ProviderReference>,
    pub connection_generation: Option<u64>,
}

/// Original remote holder before its provider is published. AMS already owns its reference;
/// ActivityThread, not the AMS Binder thread, waits for the matching publication callback.
#[derive(Clone)]
pub struct PendingContentProviderAcquireResult {
    pub authorities: Vec<String>,
    pub connection: Option<Arc<dyn ContentProviderConnection>>,
    pub no_release_needed: bool,
    pub reference: Option<ProviderReference>,
    pub connection_generation: Option<u64>,
}

/// API-34 `ContentProviderRecord.canRunHere()` result. There is intentionally no endpoint,
/// connection or reference count in this type: ActivityThread must instantiate from `info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalContentProviderAcquireResult {
    pub process_generation: u64,
    pub package_generation: u64,
    pub info: ContentProviderPublicationInfo,
}

#[derive(Clone)]
pub enum ContentProviderAcquireResult {
    NotFound,
    Remote(RemoteContentProviderAcquireResult),
    Pending(PendingContentProviderAcquireResult),
    Local(LocalContentProviderAcquireResult),
}

/// AMS's generation-bound acquire edge. Implementations evaluate visibility/permission and
/// `ContentProviderRecord.canRunHere()` against the same live caller and Package snapshot. A Local
/// result is valid only for `info.multiprocess || info.process_name == caller.process_name`, with
/// provider UID equal to the live caller application's UID. This adapter owns no such state.
pub trait ContentProviderAcquireAuthority: Send + Sync + 'static {
    /// A normal invisible/unresolvable lookup returns `NotFound`; permission, readiness and Binder
    /// failures remain `Err` so callers can never confuse them with absence.
    fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
        ready_timeout_millis: u64,
    ) -> Result<ContentProviderAcquireResult, ContentError>;
}

/// Live Package/AMS comparison edge. Implementations perform one generation-bound Package query,
/// compare this complete ordered batch against existing launch records, and enforce API-34's
/// isolated/SDK-sandbox publication rejection. The Binder adapter never caches those facts.
pub trait ContentProviderPublicationFactsAuthority: Send + Sync + 'static {
    fn validate_batch_for_publication(
        &self,
        process: &Arc<dyn ContentProviderProcessToken>,
        process_generation: u64,
        package_generation: u64,
        providers: &[ContentProviderPublicationInfo],
    ) -> Result<(), ContentError>;
}

/// Stateless D05 owner codec injected into the ActivityThread bindApplication carrier helpers.
///
/// Both directions call the same complete conversion used by provider publication and local
/// acquisition. The codec therefore owns no Package facts, generation cache, or ordering state.
/// Conversion errors retain the exact D05 diagnostic string; ActivityThread's batch helper adds
/// the original ordered index in `ProviderBindBatchWireError::ProviderInfo`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeContentProviderInfoWireCodec;

impl NativeContentProviderInfoWireCodec {
    pub const fn new() -> Self {
        Self
    }

    pub fn encode(
        &self,
        info: &ContentProviderPublicationInfo,
    ) -> Result<NativeContentProviderInfoWire, ContentError> {
        publication_info_to_wire(info)
    }

    pub fn decode(
        &self,
        wire: &NativeContentProviderInfoWire,
    ) -> Result<ContentProviderPublicationInfo, ContentError> {
        publication_info_from_wire(wire)
    }
}

impl ContentProviderInfoWireCodec for NativeContentProviderInfoWireCodec {
    type ProviderInfo = ContentProviderPublicationInfo;

    fn encode_provider_info(&self, info: &Self::ProviderInfo) -> Result<WireProviderInfo, String> {
        self.encode(info).map_err(|error| error.to_string())
    }

    fn decode_provider_info(&self, wire: &WireProviderInfo) -> Result<Self::ProviderInfo, String> {
        self.decode(wire).map_err(|error| error.to_string())
    }
}

fn valid_pattern_kind(kind: i32) -> bool {
    matches!(
        kind,
        PATTERN_LITERAL
            | PATTERN_PREFIX
            | PATTERN_SIMPLE_GLOB
            | PATTERN_ADVANCED_GLOB
            | PATTERN_SUFFIX
    )
}

fn valid_wire_string(value: &str, allow_empty: bool) -> bool {
    (allow_empty || !value.is_empty()) && !value.as_bytes().contains(&0)
}

fn valid_optional_wire_string(value: Option<&str>) -> bool {
    value.map_or(true, |value| valid_wire_string(value, true))
}

fn valid_absolute_normal_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\0') {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

/// Original ProviderInfo/ApplicationThread authority splitting, including dropped trailing empties.
pub fn java_provider_authority_split(value: &str) -> Vec<String> {
    if value.is_empty() {
        return vec![String::new()];
    }
    let mut values = value.split(';').map(str::to_owned).collect::<Vec<_>>();
    while values.last().map(String::is_empty).unwrap_or(false) {
        values.pop();
    }
    values
}

fn meta_data_value_to_wire(value: &ContentProviderMetaDataValue) -> WireMetaDataValue {
    match value {
        ContentProviderMetaDataValue::String(value) => WireMetaDataValue {
            r#kind: META_DATA_STRING,
            r#stringValue: Some(value.clone()),
            r#booleanValue: false,
            r#integerValue: 0,
            r#floatBits: 0,
            r#resourceId: 0,
        },
        ContentProviderMetaDataValue::Boolean(value) => WireMetaDataValue {
            r#kind: META_DATA_BOOLEAN,
            r#stringValue: None,
            r#booleanValue: *value,
            r#integerValue: 0,
            r#floatBits: 0,
            r#resourceId: 0,
        },
        ContentProviderMetaDataValue::Integer(value) => WireMetaDataValue {
            r#kind: META_DATA_INTEGER,
            r#stringValue: None,
            r#booleanValue: false,
            r#integerValue: *value,
            r#floatBits: 0,
            r#resourceId: 0,
        },
        ContentProviderMetaDataValue::FloatBits(value) => WireMetaDataValue {
            r#kind: META_DATA_FLOAT_BITS,
            r#stringValue: None,
            r#booleanValue: false,
            r#integerValue: 0,
            r#floatBits: *value as i32,
            r#resourceId: 0,
        },
        ContentProviderMetaDataValue::Resource(value) => WireMetaDataValue {
            r#kind: META_DATA_RESOURCE,
            r#stringValue: None,
            r#booleanValue: false,
            r#integerValue: 0,
            r#floatBits: 0,
            r#resourceId: *value as i32,
        },
    }
}

fn meta_data_value_from_wire(
    value: &WireMetaDataValue,
) -> Result<ContentProviderMetaDataValue, ContentError> {
    let no_string = value.r#stringValue.is_none();
    match value.r#kind {
        META_DATA_STRING
            if !value.r#booleanValue
                && value.r#integerValue == 0
                && value.r#floatBits == 0
                && value.r#resourceId == 0 =>
        {
            value
                .r#stringValue
                .clone()
                .filter(|value| valid_wire_string(value, true))
                .map(ContentProviderMetaDataValue::String)
                .ok_or_else(|| {
                    ContentError::Operation("invalid string manifest meta-data".to_owned())
                })
        }
        META_DATA_BOOLEAN
            if no_string
                && value.r#integerValue == 0
                && value.r#floatBits == 0
                && value.r#resourceId == 0 =>
        {
            Ok(ContentProviderMetaDataValue::Boolean(value.r#booleanValue))
        }
        META_DATA_INTEGER
            if no_string
                && !value.r#booleanValue
                && value.r#floatBits == 0
                && value.r#resourceId == 0 =>
        {
            Ok(ContentProviderMetaDataValue::Integer(value.r#integerValue))
        }
        META_DATA_FLOAT_BITS
            if no_string
                && !value.r#booleanValue
                && value.r#integerValue == 0
                && value.r#resourceId == 0 =>
        {
            Ok(ContentProviderMetaDataValue::FloatBits(
                value.r#floatBits as u32,
            ))
        }
        META_DATA_RESOURCE
            if no_string
                && !value.r#booleanValue
                && value.r#integerValue == 0
                && value.r#floatBits == 0
                && value.r#resourceId != 0 =>
        {
            Ok(ContentProviderMetaDataValue::Resource(
                value.r#resourceId as u32,
            ))
        }
        _ => Err(ContentError::Operation(
            "invalid or ambiguous manifest meta-data value".to_owned(),
        )),
    }
}

fn meta_data_to_wire(
    values: &BTreeMap<String, ContentProviderMetaDataValue>,
) -> Vec<WireMetaDataEntry> {
    values
        .iter()
        .map(|(name, value)| WireMetaDataEntry {
            r#name: name.clone(),
            r#value: meta_data_value_to_wire(value),
        })
        .collect()
}

fn meta_data_from_wire(
    values: &[WireMetaDataEntry],
) -> Result<BTreeMap<String, ContentProviderMetaDataValue>, ContentError> {
    let mut result = BTreeMap::new();
    for entry in values {
        if !valid_wire_string(&entry.r#name, false) {
            return Err(ContentError::Operation(
                "manifest meta-data has an invalid name".to_owned(),
            ));
        }
        if result
            .insert(
                entry.r#name.clone(),
                meta_data_value_from_wire(&entry.r#value)?,
            )
            .is_some()
        {
            return Err(ContentError::Operation(format!(
                "duplicate manifest meta-data {:?}",
                entry.r#name
            )));
        }
    }
    Ok(result)
}

fn process_seed_to_wire(
    process: &ContentProviderPublicationProcessSeed,
) -> Result<WireProviderProcessSeed, ContentError> {
    Ok(WireProviderProcessSeed {
        r#packageName: process.package_name.clone(),
        r#processName: process.process_name.clone(),
        r#uid: i32::try_from(process.uid)
            .map_err(|_| ContentError::Operation("process UID does not fit AIDL int".to_owned()))?,
        r#userId: i32::try_from(process.user_id).map_err(|_| {
            ContentError::Operation("process user ID does not fit AIDL int".to_owned())
        })?,
        r#runtimePath: process.runtime_path.clone(),
        r#targetSdkVersion: process.target_sdk_version,
        r#persistent: process.persistent,
        r#debuggable: process.debuggable,
        r#profileableFromShell: process.profileable_from_shell,
        r#systemApp: process.system_app,
        r#gwpAsanMode: process.gwp_asan_mode,
        r#memtagMode: process.memtag_mode,
        r#nativeHeapZeroInitialized: process.native_heap_zero_initialized,
        r#deniedPermissions: process.denied_permissions.clone(),
        r#seInfo: process.se_info.clone(),
    })
}

fn process_seed_from_wire(
    process: &WireProviderProcessSeed,
) -> Result<ContentProviderPublicationProcessSeed, ContentError> {
    Ok(ContentProviderPublicationProcessSeed {
        package_name: process.r#packageName.clone(),
        process_name: process.r#processName.clone(),
        uid: u32::try_from(process.r#uid)
            .map_err(|_| ContentError::Operation("process UID is negative".to_owned()))?,
        user_id: u32::try_from(process.r#userId)
            .map_err(|_| ContentError::Operation("process user ID is negative".to_owned()))?,
        runtime_path: process.r#runtimePath.clone(),
        target_sdk_version: process.r#targetSdkVersion,
        persistent: process.r#persistent,
        debuggable: process.r#debuggable,
        profileable_from_shell: process.r#profileableFromShell,
        system_app: process.r#systemApp,
        gwp_asan_mode: process.r#gwpAsanMode,
        memtag_mode: process.r#memtagMode,
        native_heap_zero_initialized: process.r#nativeHeapZeroInitialized,
        denied_permissions: process.r#deniedPermissions.clone(),
        se_info: process.r#seInfo.clone(),
    })
}

impl ContentProviderLoadedPackageInfo {
    fn validate(&self, split_name: Option<&str>) -> bool {
        let code_paths_are_valid = valid_absolute_normal_path(&self.base_code_path)
            && self.split_code_paths.iter().all(|(name, path)| {
                valid_wire_string(name, false) && valid_absolute_normal_path(path)
            })
            && split_name.map_or(true, |split| self.split_code_paths.contains_key(split));
        let storage_is_valid = if self.app_data_allowed {
            valid_absolute_normal_path(&self.data_dir)
                && valid_absolute_normal_path(&self.credential_protected_data_dir)
                && valid_absolute_normal_path(&self.device_protected_data_dir)
                && self.credential_protected_data_dir != self.device_protected_data_dir
                && self.data_dir
                    == if self.default_to_device_protected_storage {
                        self.device_protected_data_dir.as_str()
                    } else {
                        self.credential_protected_data_dir.as_str()
                    }
        } else {
            self.data_dir.is_empty()
                && self.credential_protected_data_dir.is_empty()
                && self.device_protected_data_dir.is_empty()
                && !self.app_data_paths_verified
                && !self.credential_protected_data_prepared
                && !self.device_protected_data_prepared
        };
        let image_valid = valid_wire_string(&self.selected_isa, false)
            && !self.selected_isa.contains('/')
            && valid_absolute_normal_path(&self.native_image_path)
            && self.native_image_id.iter().any(|byte| *byte != 0);
        let resources_valid = valid_absolute_normal_path(&self.base_resource_path)
            && self.split_resource_paths.iter().chain(self.shared_library_resource_paths.iter())
                .chain(self.overlay_paths.iter()).all(|path| valid_absolute_normal_path(path))
            && self.base_configuration_split_indices.as_ref().map_or(true, |indices|
                indices.iter().all(|index| *index > 0 && *index <= self.split_resource_paths.len()));
        self.storage_generation != 0 && self.shared_uid && code_paths_are_valid && storage_is_valid
            && image_valid && resources_valid
    }
}

impl ContentProviderApplicationInfo {
    fn validate(&self, package_name: &str, split_name: Option<&str>) -> bool {
        let mut paths = BTreeSet::new();
        paths.insert(&self.base_code_path);
        let code_valid = valid_absolute_normal_path(&self.base_code_path)
            && self.split_code_paths.iter().all(|(name, path)| {
                valid_wire_string(name, false)
                    && valid_absolute_normal_path(path)
                    && paths.insert(path)
            })
            && split_name.map_or(true, |split| self.split_code_paths.contains_key(split));
        let data_valid = match (
            self.credential_protected_data_dir.as_deref(),
            self.device_protected_data_dir.as_deref(),
        ) {
            (None, None) => package_name == "android",
            (Some(ce), Some(de)) => {
                valid_absolute_normal_path(ce) && valid_absolute_normal_path(de) && ce != de
                    && self.data_dir == if self.default_to_device_protected_storage { de } else { ce }
            }
            _ => false,
        };
        code_valid && valid_absolute_normal_path(&self.data_dir) && data_valid
    }
}

impl ContentProviderPublicationInfo {
    fn validate(&self) -> Result<(), ContentError> {
        let required_strings_are_valid = valid_wire_string(&self.package_name, false)
            && valid_wire_string(&self.class_name, false)
            && valid_wire_string(&self.process_name, false)
            && valid_wire_string(&self.declared_raw_authority, false)
            && valid_wire_string(&self.process.runtime_path, false)
            && valid_wire_string(&self.process.se_info, false);
        let authority_segments_are_valid = self
            .declared_authority_segments
            .iter()
            .chain(self.registered_authority_segments.iter())
            .all(|authority| {
                valid_wire_string(authority, true) && !authority.as_bytes().contains(&b';')
            })
            && self.declared_authority_segments
                == java_provider_authority_split(&self.declared_raw_authority)
            && match self.registered_authority.as_deref() {
                Some(authority) => {
                    valid_wire_string(authority, true)
                        && self.registered_authority_segments
                            == java_provider_authority_split(authority)
                }
                None => self.registered_authority_segments.is_empty(),
            };
        let tags_are_valid = self
            .attribution_tags
            .iter()
            .all(|tag| valid_wire_string(tag, true));
        let process_strings_are_valid = self
            .process
            .denied_permissions
            .iter()
            .all(|permission| valid_wire_string(permission, false));
        let process_matches_provider = self.process.package_name == self.package_name
            && self.process.process_name == self.process_name
            && self.process.uid == self.uid
            && u32::try_from(self.user_id) == Ok(self.process.user_id)
            && self.process.target_sdk_version == self.target_sdk_version
            && self.process.system_app == self.system_app;
        let flags_are_consistent = self.system_app
            == (self.application_flags & APPLICATION_FLAG_SYSTEM != 0)
            && self.updated_system_app
                == (self.application_flags & APPLICATION_FLAG_UPDATED_SYSTEM_APP != 0)
            && self.single_user == (self.provider_flags & PROVIDER_FLAG_SINGLE_USER != 0);
        let split_is_valid = self
            .split_name
            .as_deref()
            .map_or(true, |split| valid_wire_string(split, false));
        let meta_data_is_valid = self
            .provider_meta_data
            .iter()
            .chain(self.application_meta_data.iter())
            .all(|(name, value)| {
                valid_wire_string(name, false)
                    && match value {
                        ContentProviderMetaDataValue::String(value) => {
                            valid_wire_string(value, true)
                        }
                        ContentProviderMetaDataValue::Resource(value) => *value != 0,
                        _ => true,
                    }
            });
        let patterns_are_valid = self.uri_permission_patterns.iter().all(|pattern| {
            valid_pattern_kind(pattern.kind) && valid_wire_string(&pattern.pattern, true)
        }) && self.path_permissions.iter().all(|permission| {
            valid_pattern_kind(permission.kind)
                && valid_wire_string(&permission.pattern, true)
                && valid_optional_wire_string(permission.read_permission.as_deref())
                && valid_optional_wire_string(permission.write_permission.as_deref())
        });
        let loaded_package_is_valid = self.loaded_package.as_ref().map_or(true, |loaded| {
            loaded.validate(self.split_name.as_deref())
        });
        if self.package_generation == 0
            || !self.application_info.validate(&self.package_name, self.split_name.as_deref())
            || self.user_id < 0
            || !required_strings_are_valid
            || !authority_segments_are_valid
            || !tags_are_valid
            || !process_strings_are_valid
            || !process_matches_provider
            || !flags_are_consistent
            || !split_is_valid
            || !valid_optional_wire_string(self.read_permission.as_deref())
            || !valid_optional_wire_string(self.write_permission.as_deref())
            || !patterns_are_valid
            || !meta_data_is_valid
            || !loaded_package_is_valid
        {
            return Err(ContentError::Operation(
                "invalid NativeContentProviderInfo publication facts".to_owned(),
            ));
        }
        Ok(())
    }

    fn launch_spec(&self) -> ContentProviderLaunchSpec {
        ContentProviderLaunchSpec {
            component_package: self.package_name.clone(),
            component_class: self.class_name.clone(),
            authorities: self.registered_authority_segments.clone(),
            user_id: self.user_id,
            process_name: self.process_name.clone(),
        }
    }
}

fn publication_info_to_wire(
    info: &ContentProviderPublicationInfo,
) -> Result<WireProviderInfo, ContentError> {
    info.validate()?;
    let loaded_split_names = info
        .loaded_package
        .as_ref()
        .map(|loaded| loaded.split_code_paths.keys().cloned().collect())
        .unwrap_or_default();
    let loaded_split_code_paths = info
        .loaded_package
        .as_ref()
        .map(|loaded| loaded.split_code_paths.values().cloned().collect())
        .unwrap_or_default();
    Ok(WireProviderInfo {
        r#packageGeneration: wire_generation(info.package_generation, "provider package")?,
        r#applicationSharedUid: info.application_info.shared_uid,
        r#applicationBaseCodePath: info.application_info.base_code_path.clone(),
        r#applicationSplitNames: info.application_info.split_code_paths.keys().cloned().collect(),
        r#applicationSplitCodePaths: info.application_info.split_code_paths.values().cloned().collect(),
        r#applicationDataDir: info.application_info.data_dir.clone(),
        r#applicationCredentialProtectedDataDir: info.application_info.credential_protected_data_dir.clone(),
        r#applicationDeviceProtectedDataDir: info.application_info.device_protected_data_dir.clone(),
        r#applicationDefaultToDeviceProtectedStorage: info.application_info.default_to_device_protected_storage,
        r#packageName: info.package_name.clone(),
        r#className: info.class_name.clone(),
        r#processName: info.process_name.clone(),
        r#splitName: info.split_name.clone(),
        r#attributionTags: info.attribution_tags.clone(),
        r#declaredRawAuthority: info.declared_raw_authority.clone(),
        r#declaredAuthoritySegments: info.declared_authority_segments.clone(),
        r#registeredAuthority: info.registered_authority.clone(),
        r#registeredAuthoritySegments: info.registered_authority_segments.clone(),
        r#userId: info.user_id,
        r#uid: i32::try_from(info.uid).map_err(|_| {
            ContentError::Operation("provider UID does not fit AIDL int".to_owned())
        })?,
        r#installed: info.installed,
        r#hidden: info.hidden,
        r#stopped: info.stopped,
        r#instantApp: info.instant_app,
        r#suspended: info.suspended,
        r#virtualPreload: info.virtual_preload,
        r#componentManifestEnabled: info.component_manifest_enabled,
        r#componentEffectiveEnabled: info.component_effective_enabled,
        r#applicationManifestEnabled: info.application_manifest_enabled,
        r#applicationEffectiveEnabled: info.application_effective_enabled,
        r#exported: info.exported,
        r#directBootAware: info.direct_boot_aware,
        r#visibleToInstantApps: info.visible_to_instant_apps,
        r#readPermission: info.read_permission.clone(),
        r#writePermission: info.write_permission.clone(),
        r#grantUriPermissions: info.grant_uri_permissions,
        r#forceUriPermissions: info.force_uri_permissions,
        r#uriPermissionPatterns: info
            .uri_permission_patterns
            .iter()
            .map(|pattern| WireProviderPattern {
                r#pattern: pattern.pattern.clone(),
                r#type: pattern.kind,
            })
            .collect(),
        r#pathPermissions: info
            .path_permissions
            .iter()
            .map(|permission| WireProviderPathPermission {
                r#pattern: permission.pattern.clone(),
                r#type: permission.kind,
                r#readPermission: permission.read_permission.clone(),
                r#writePermission: permission.write_permission.clone(),
            })
            .collect(),
        r#multiprocess: info.multiprocess,
        r#initOrder: info.init_order,
        r#providerFlags: info.provider_flags as i32,
        r#singleUser: info.single_user,
        r#syncable: info.syncable,
        r#systemApp: info.system_app,
        r#updatedSystemApp: info.updated_system_app,
        r#safeModeEligible: info.safe_mode_eligible,
        r#targetSdkVersion: info.target_sdk_version,
        r#applicationFlags: info.application_flags as i32,
        r#applicationPrivateFlags: info.application_private_flags as i32,
        r#providerMetaData: meta_data_to_wire(&info.provider_meta_data),
        r#applicationMetaData: meta_data_to_wire(&info.application_meta_data),
        r#applicationNativeLibraries: info.application_info.native_libraries.to_wire(),
        r#loadedPackageContextPresent: info.loaded_package.is_some(),
        r#loadedPackageSelectedIsa: info.loaded_package.as_ref()
            .map(|loaded| loaded.selected_isa.clone()).unwrap_or_default(),
        r#loadedPackageNativeImagePath: info.loaded_package.as_ref()
            .map(|loaded| loaded.native_image_path.clone()).unwrap_or_default(),
        r#loadedPackageNativeImageId: info.loaded_package.as_ref()
            .map(|loaded| loaded.native_image_id.to_vec()).unwrap_or_default(),
        r#loadedPackageBaseResourcePath: info.loaded_package.as_ref()
            .map(|loaded| loaded.base_resource_path.clone()).unwrap_or_default(),
        r#loadedPackageSplitResourcePaths: info.loaded_package.as_ref()
            .map(|loaded| loaded.split_resource_paths.clone()).unwrap_or_default(),
        r#loadedPackageSharedLibraryResourcePaths: info.loaded_package.as_ref()
            .map(|loaded| loaded.shared_library_resource_paths.clone()).unwrap_or_default(),
        r#loadedPackageOverlayPaths: info.loaded_package.as_ref()
            .map(|loaded| loaded.overlay_paths.clone()).unwrap_or_default(),
        r#loadedPackageHasBaseConfigurationSplits: info.loaded_package.as_ref()
            .map_or(false, |loaded| loaded.base_configuration_split_indices.is_some()),
        r#loadedPackageBaseConfigurationSplitIndices: info.loaded_package.as_ref()
            .and_then(|loaded| loaded.base_configuration_split_indices.as_ref())
            .map(|indices| indices.iter().map(|index| i32::try_from(*index)
                .map_err(|_| ContentError::Operation("provider split index exceeds Android int".to_owned())))
                .collect::<Result<Vec<_>, _>>()).transpose()?.unwrap_or_default(),
        r#loadedPackageStorageGeneration: info
            .loaded_package
            .as_ref()
            .map(|loaded| wire_generation(loaded.storage_generation, "loaded package Storage"))
            .transpose()?
            .unwrap_or_default(),
        r#loadedPackageBaseCodePath: info
            .loaded_package
            .as_ref()
            .map(|loaded| loaded.base_code_path.clone())
            .unwrap_or_default(),
        r#loadedPackageSplitNames: loaded_split_names,
        r#loadedPackageSplitCodePaths: loaded_split_code_paths,
        r#loadedPackageSharedUid: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.shared_uid),
        r#loadedPackageDataDir: info
            .loaded_package
            .as_ref()
            .map(|loaded| loaded.data_dir.clone())
            .unwrap_or_default(),
        r#loadedPackageCredentialProtectedDataDir: info
            .loaded_package
            .as_ref()
            .map(|loaded| loaded.credential_protected_data_dir.clone())
            .unwrap_or_default(),
        r#loadedPackageDeviceProtectedDataDir: info
            .loaded_package
            .as_ref()
            .map(|loaded| loaded.device_protected_data_dir.clone())
            .unwrap_or_default(),
        r#loadedPackageDefaultToDeviceProtectedStorage: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.default_to_device_protected_storage),
        r#loadedPackageAppDataAllowed: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.app_data_allowed),
        r#loadedPackageAppDataPathsVerified: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.app_data_paths_verified),
        r#loadedPackageCredentialEncryptedStorageUnlocked: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.credential_encrypted_storage_unlocked),
        r#loadedPackageCredentialProtectedDataPrepared: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.credential_protected_data_prepared),
        r#loadedPackageDeviceProtectedDataPrepared: info
            .loaded_package
            .as_ref()
            .map_or(false, |loaded| loaded.device_protected_data_prepared),
        r#process: process_seed_to_wire(&info.process)?,
    })
}

fn publication_info_from_wire(
    info: &WireProviderInfo,
) -> Result<ContentProviderPublicationInfo, ContentError> {
    if info.r#applicationSplitNames.len() != info.r#applicationSplitCodePaths.len() {
        return Err(ContentError::Operation("ApplicationInfo split names and paths have different lengths".to_owned()));
    }
    let application_split_code_paths = info.r#applicationSplitNames.iter().cloned()
        .zip(info.r#applicationSplitCodePaths.iter().cloned()).collect::<BTreeMap<_, _>>();
    if application_split_code_paths.len() != info.r#applicationSplitNames.len() {
        return Err(ContentError::Operation("ApplicationInfo contains duplicate split names".to_owned()));
    }
    let loaded_package = if info.r#loadedPackageContextPresent {
        if info.r#loadedPackageSplitNames.len() != info.r#loadedPackageSplitCodePaths.len() {
            return Err(ContentError::Operation(
                "loaded package split names and paths have different lengths".to_owned(),
            ));
        }
        let split_code_paths = info
            .r#loadedPackageSplitNames
            .iter()
            .cloned()
            .zip(info.r#loadedPackageSplitCodePaths.iter().cloned())
            .collect::<BTreeMap<_, _>>();
        if split_code_paths.len() != info.r#loadedPackageSplitNames.len() {
            return Err(ContentError::Operation(
                "loaded package contains duplicate split names".to_owned(),
            ));
        }
        Some(ContentProviderLoadedPackageInfo {
            selected_isa: info.r#loadedPackageSelectedIsa.clone(),
            native_image_path: info.r#loadedPackageNativeImagePath.clone(),
            native_image_id: info.r#loadedPackageNativeImageId.as_slice().try_into()
                .map_err(|_| ContentError::Operation("provider image identity must be 32 bytes".to_owned()))?,
            base_resource_path: info.r#loadedPackageBaseResourcePath.clone(),
            split_resource_paths: info.r#loadedPackageSplitResourcePaths.clone(),
            shared_library_resource_paths: info.r#loadedPackageSharedLibraryResourcePaths.clone(),
            overlay_paths: info.r#loadedPackageOverlayPaths.clone(),
            base_configuration_split_indices: if info.r#loadedPackageHasBaseConfigurationSplits {
                Some(info.r#loadedPackageBaseConfigurationSplitIndices.iter().map(|index|
                    usize::try_from(*index).map_err(|_| ContentError::Operation(
                        "provider split index is negative".to_owned())))
                    .collect::<Result<Vec<_>, _>>()?)
            } else {
                if !info.r#loadedPackageBaseConfigurationSplitIndices.is_empty() {
                    return Err(ContentError::Operation("provider split indices lack presence".to_owned()));
                }
                None
            },
            storage_generation: nonnegative_generation(
                info.r#loadedPackageStorageGeneration,
                "loaded package Storage",
            )?,
            base_code_path: info.r#loadedPackageBaseCodePath.clone(),
            split_code_paths,
            shared_uid: info.r#loadedPackageSharedUid,
            data_dir: info.r#loadedPackageDataDir.clone(),
            credential_protected_data_dir: info.r#loadedPackageCredentialProtectedDataDir.clone(),
            device_protected_data_dir: info.r#loadedPackageDeviceProtectedDataDir.clone(),
            default_to_device_protected_storage: info
                .r#loadedPackageDefaultToDeviceProtectedStorage,
            app_data_allowed: info.r#loadedPackageAppDataAllowed,
            app_data_paths_verified: info.r#loadedPackageAppDataPathsVerified,
            credential_encrypted_storage_unlocked: info
                .r#loadedPackageCredentialEncryptedStorageUnlocked,
            credential_protected_data_prepared: info.r#loadedPackageCredentialProtectedDataPrepared,
            device_protected_data_prepared: info.r#loadedPackageDeviceProtectedDataPrepared,
        })
    } else {
        let absent_payload_is_empty = info.r#loadedPackageStorageGeneration == 0
            && info.r#loadedPackageSelectedIsa.is_empty()
            && info.r#loadedPackageNativeImagePath.is_empty()
            && info.r#loadedPackageNativeImageId.is_empty()
            && info.r#loadedPackageBaseResourcePath.is_empty()
            && info.r#loadedPackageSplitResourcePaths.is_empty()
            && info.r#loadedPackageSharedLibraryResourcePaths.is_empty()
            && info.r#loadedPackageOverlayPaths.is_empty()
            && !info.r#loadedPackageHasBaseConfigurationSplits
            && info.r#loadedPackageBaseConfigurationSplitIndices.is_empty()
            && info.r#loadedPackageBaseCodePath.is_empty()
            && info.r#loadedPackageSplitNames.is_empty()
            && info.r#loadedPackageSplitCodePaths.is_empty()
            && !info.r#loadedPackageSharedUid
            && info.r#loadedPackageDataDir.is_empty()
            && info.r#loadedPackageCredentialProtectedDataDir.is_empty()
            && info.r#loadedPackageDeviceProtectedDataDir.is_empty()
            && !info.r#loadedPackageDefaultToDeviceProtectedStorage
            && !info.r#loadedPackageAppDataAllowed
            && !info.r#loadedPackageAppDataPathsVerified
            && !info.r#loadedPackageCredentialEncryptedStorageUnlocked
            && !info.r#loadedPackageCredentialProtectedDataPrepared
            && !info.r#loadedPackageDeviceProtectedDataPrepared;
        if !absent_payload_is_empty {
            return Err(ContentError::Operation(
                "absent loaded package context carried hidden facts".to_owned(),
            ));
        }
        None
    };
    let info = ContentProviderPublicationInfo {
        package_generation: nonnegative_generation(info.r#packageGeneration, "provider package")?,
        application_info: ContentProviderApplicationInfo {
            native_libraries: crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo::from_wire(&info.applicationNativeLibraries).map_err(ContentError::Operation)?,
            shared_uid: info.r#applicationSharedUid,
            base_code_path: info.r#applicationBaseCodePath.clone(),
            split_code_paths: application_split_code_paths,
            data_dir: info.r#applicationDataDir.clone(),
            credential_protected_data_dir: info.r#applicationCredentialProtectedDataDir.clone(),
            device_protected_data_dir: info.r#applicationDeviceProtectedDataDir.clone(),
            default_to_device_protected_storage: info.r#applicationDefaultToDeviceProtectedStorage,
        },
        package_name: info.r#packageName.clone(),
        class_name: info.r#className.clone(),
        process_name: info.r#processName.clone(),
        split_name: info.r#splitName.clone(),
        attribution_tags: info.r#attributionTags.clone(),
        declared_raw_authority: info.r#declaredRawAuthority.clone(),
        declared_authority_segments: info.r#declaredAuthoritySegments.clone(),
        registered_authority: info.r#registeredAuthority.clone(),
        registered_authority_segments: info.r#registeredAuthoritySegments.clone(),
        user_id: info.r#userId,
        uid: u32::try_from(info.r#uid)
            .map_err(|_| ContentError::Operation("provider UID is negative".to_owned()))?,
        installed: info.r#installed,
        hidden: info.r#hidden,
        stopped: info.r#stopped,
        instant_app: info.r#instantApp,
        suspended: info.r#suspended,
        virtual_preload: info.r#virtualPreload,
        component_manifest_enabled: info.r#componentManifestEnabled,
        component_effective_enabled: info.r#componentEffectiveEnabled,
        application_manifest_enabled: info.r#applicationManifestEnabled,
        application_effective_enabled: info.r#applicationEffectiveEnabled,
        exported: info.r#exported,
        direct_boot_aware: info.r#directBootAware,
        visible_to_instant_apps: info.r#visibleToInstantApps,
        read_permission: info.r#readPermission.clone(),
        write_permission: info.r#writePermission.clone(),
        grant_uri_permissions: info.r#grantUriPermissions,
        force_uri_permissions: info.r#forceUriPermissions,
        uri_permission_patterns: info
            .r#uriPermissionPatterns
            .iter()
            .map(|pattern| ContentProviderPermissionPattern {
                pattern: pattern.r#pattern.clone(),
                kind: pattern.r#type,
            })
            .collect(),
        path_permissions: info
            .r#pathPermissions
            .iter()
            .map(|permission| ContentProviderPublicationPathPermission {
                pattern: permission.r#pattern.clone(),
                kind: permission.r#type,
                read_permission: permission.r#readPermission.clone(),
                write_permission: permission.r#writePermission.clone(),
            })
            .collect(),
        multiprocess: info.r#multiprocess,
        init_order: info.r#initOrder,
        provider_flags: info.r#providerFlags as u32,
        single_user: info.r#singleUser,
        syncable: info.r#syncable,
        system_app: info.r#systemApp,
        updated_system_app: info.r#updatedSystemApp,
        safe_mode_eligible: info.r#safeModeEligible,
        target_sdk_version: info.r#targetSdkVersion,
        application_flags: info.r#applicationFlags as u32,
        application_private_flags: info.r#applicationPrivateFlags as u32,
        provider_meta_data: meta_data_from_wire(&info.r#providerMetaData)?,
        application_meta_data: meta_data_from_wire(&info.r#applicationMetaData)?,
        loaded_package,
        process: process_seed_from_wire(&info.r#process)?,
    };
    info.validate()?;
    Ok(info)
}

fn local_acquire_from_wire(
    local: WireLocalAcquiredProvider,
    authority: &str,
) -> Result<LocalContentProviderAcquireResult, ContentError> {
    if !local.r#local {
        return Err(ContentError::Operation(
            "local provider result does not carry local=true".to_owned(),
        ));
    }
    let process_generation =
        nonnegative_generation(local.r#processGeneration, "local provider caller process")?;
    let package_generation =
        nonnegative_generation(local.r#packageGeneration, "local provider package")?;
    if process_generation == 0 || package_generation == 0 {
        return Err(ContentError::Operation(
            "local provider result has a zero process or Package generation".to_owned(),
        ));
    }
    let info = publication_info_from_wire(&local.r#info)?;
    if info.package_generation != package_generation {
        return Err(ContentError::Operation(
            "local ProviderInfo does not match its Package snapshot generation".to_owned(),
        ));
    }
    if authority.is_empty() {
        return Err(ContentError::Operation(
            "local provider result has an empty requested authority".to_owned(),
        ));
    }
    Ok(LocalContentProviderAcquireResult {
        process_generation,
        package_generation,
        info,
    })
}

fn local_acquire_to_wire(
    local: LocalContentProviderAcquireResult,
) -> Result<WireLocalAcquiredProvider, ContentError> {
    if local.process_generation == 0
        || local.package_generation == 0
        || local.info.package_generation != local.package_generation
    {
        return Err(ContentError::Operation(
            "local provider result is not bound to one live process and Package generation"
                .to_owned(),
        ));
    }
    Ok(WireLocalAcquiredProvider {
        r#local: true,
        r#processGeneration: wire_generation(
            local.process_generation,
            "local provider caller process",
        )?,
        r#packageGeneration: wire_generation(local.package_generation, "local provider package")?,
        r#info: publication_info_to_wire(&local.info)?,
    })
}

fn validate_publication_batch_package_generation(
    generation: u64,
    providers: &[ContentProviderPublicationInfo],
) -> Result<(), ContentError> {
    if generation == 0
        || providers
            .iter()
            .any(|provider| provider.package_generation != generation)
    {
        return Err(ContentError::Operation(
            "publication batch has a zero or inconsistent Package snapshot generation".to_owned(),
        ));
    }
    Ok(())
}

/// Imports the original URI wire value, preserving ContentUri's parse error.
pub fn uri_from_wire(uri: &WireUri) -> Result<ContentUri, ContentError> {
    ContentUri::parse(uri.r#encoded.clone())
}

/// Exports the original encoded URI through the shared Content wire contract.
pub fn uri_to_wire(uri: &ContentUri) -> WireUri {
    WireUri {
        r#encoded: uri.encoded().to_owned(),
    }
}

fn attribution_from_wire(
    attribution: &WireAttribution,
    transaction: &BinderTransactionContext,
) -> Result<ContentAttribution, ContentError> {
    #[cfg(target_os = "android")]
    if let Some(source) = &attribution.attributionSource {
        let source = native_attribution_source_client::from_parcel_state(
            native_attribution_source_client::copy_state(source)).map_err(ContentError::Original)?;
        let attribution = ContentAttribution { calling_pid: source.pid, calling_uid: source.uid as u32,
            calling_package: source.packageName.clone().unwrap_or_default(),
            attribution_tag: source.attributionTag.clone(),
            attribution_source: Some(native_attribution_source_client::StateObject::from_wire(source)) };
        return Ok(attribution);
    }
    let attribution = ContentAttribution {
        calling_pid: transaction.calling_pid(),
        calling_uid: transaction.calling_uid(),
        calling_package: attribution.r#packageName.clone(),
        attribution_tag: attribution.r#attributionTag.clone(),
        #[cfg(target_os = "android")]
        attribution_source: None,
    };
    attribution.validate()?;
    Ok(attribution)
}

fn attribution_to_wire(attribution: &ContentAttribution) -> WireAttribution {
    WireAttribution {
        r#packageName: attribution.calling_package.clone(),
        r#attributionTag: attribution.attribution_tag.clone(),
        #[cfg(target_os = "android")]
        r#attributionSource: attribution.attribution_source.as_deref()
            .map(|source| source.to_wire()),
        #[cfg(not(target_os = "android"))]
        r#attributionSource: None,
    }
}

fn value_from_wire(value: &WireValue) -> Result<ContentValue, ContentError> {
    if value.r#kind!=10 && value.r#binderValue.is_some(){
        return Err(ContentError::Operation("inactive IBinder ContentValue payload".into()));
    }
    if value.r#kind != 9 && value.r#remoteCallbackValue.is_some() {
        return Err(ContentError::Operation("inactive RemoteCallback ContentValue payload".to_owned()));
    }
    let list = value.r#parcelableListValue.get_parcelable::<ParcelableListParcel>()
        .map_err(|error| content_error(error.into(), None))?;
    if value.r#kind != VALUE_PARCELABLE_LIST && list.is_some() {
        return Err(ContentError::Operation("inactive ParcelableList ContentValue payload".to_owned()));
    }
    let object = value.r#parcelableValue.get_parcelable::<ParcelableParcel>()
        .map_err(|error| content_error(error.into(), None))?;
    if value.r#kind != VALUE_PARCELABLE && object.is_some() {
        return Err(ContentError::Operation("inactive Parcelable ContentValue payload".to_owned()));
    }
    let memory = value.r#memoryIntArrayValue.get_parcelable::<MemoryIntArrayParcel>()
        .map_err(|error| content_error(error.into(), None))?;
    if value.r#kind != VALUE_MEMORY_INT_ARRAY && memory.is_some() {
        return Err(ContentError::Operation("inactive MemoryIntArray ContentValue payload".to_owned()));
    }
    if value.r#kind != VALUE_STRING_ARRAY && value.r#stringArrayValue.is_some() {
        return Err(ContentError::Operation("inactive String[] ContentValue payload".to_owned()));
    }
    if value.r#kind != VALUE_INT_ARRAY && value.r#intArrayValue.is_some() {
        return Err(ContentError::Operation("inactive int[] ContentValue payload".to_owned()));
    }
    let inactive_scalar =
        value.r#integerValue != 0 || value.r#doubleValue != 0.0 || value.r#booleanValue;
    match value.r#kind {
        VALUE_NULL
            if value.r#stringValue.is_none() && value.r#blobValue.is_none() && !inactive_scalar =>
        {
            Ok(ContentValue::Null)
        }
        VALUE_STRING
            if value.r#blobValue.is_none()
                && value.r#integerValue == 0
                && value.r#doubleValue == 0.0
                && !value.r#booleanValue =>
        {
            value
                .r#stringValue
                .clone()
                .map(ContentValue::String)
                .ok_or_else(|| ContentError::Operation("string ContentValue is null".to_owned()))
        }
        VALUE_INTEGER
            if value.r#stringValue.is_none()
                && value.r#blobValue.is_none()
                && value.r#doubleValue == 0.0
                && !value.r#booleanValue =>
        {
            Ok(ContentValue::Integer(value.r#integerValue))
        }
        VALUE_DOUBLE
            if value.r#stringValue.is_none()
                && value.r#blobValue.is_none()
                && value.r#integerValue == 0
                && !value.r#booleanValue =>
        {
            Ok(ContentValue::Float(value.r#doubleValue))
        }
        VALUE_BOOLEAN
            if value.r#stringValue.is_none()
                && value.r#blobValue.is_none()
                && value.r#integerValue == 0
                && value.r#doubleValue == 0.0 =>
        {
            Ok(ContentValue::Boolean(value.r#booleanValue))
        }
        VALUE_BLOB
            if value.r#stringValue.is_none()
                && value.r#integerValue == 0
                && value.r#doubleValue == 0.0
                && !value.r#booleanValue =>
        {
            value
                .r#blobValue
                .clone()
                .map(ContentValue::Blob)
                .ok_or_else(|| ContentError::Operation("blob ContentValue is null".to_owned()))
        }
        VALUE_INT_ARRAY if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && value.r#stringArrayValue.is_none() && !inactive_scalar => {
            value.r#intArrayValue.clone().map(ContentValue::IntArray)
                .ok_or_else(|| ContentError::Operation("int[] ContentValue is null".to_owned()))
        }
        VALUE_STRING_ARRAY if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && !inactive_scalar => {
            value.r#stringArrayValue.as_ref().map(|values| ContentValue::StringArray(
                values.iter().map(|value| value.as_ref().and_then(|value| value.r#codeUnits.clone())).collect()
            )).ok_or_else(|| ContentError::Operation("String[] ContentValue is null".to_owned()))
        }
        VALUE_MEMORY_INT_ARRAY if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && value.r#stringArrayValue.is_none() && !inactive_scalar => {
            memory.and_then(|value| value.0.clone()).map(ContentValue::MemoryIntArray)
                .ok_or_else(|| ContentError::Operation("MemoryIntArray ContentValue is null".to_owned()))
        }
        VALUE_PARCELABLE_LIST if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && value.r#stringArrayValue.is_none() && !inactive_scalar => {
            list.and_then(|value| value.0.clone()).map(ContentValue::ParcelableList)
                .ok_or_else(|| ContentError::Operation("ParcelableList ContentValue is null".to_owned()))
        }
        VALUE_PARCELABLE if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && value.r#stringArrayValue.is_none() && !inactive_scalar => {
            object.and_then(|value| value.0.clone()).map(ContentValue::Parcelable)
                .ok_or_else(|| ContentError::Operation("Parcelable ContentValue is null".to_owned()))
        }
        #[cfg(target_os = "android")]
        9 if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && value.r#stringArrayValue.is_none() && !inactive_scalar => {
            value.r#remoteCallbackValue.clone().map(ContentValue::RemoteCallback)
                .ok_or_else(|| ContentError::Operation("RemoteCallback ContentValue is null".to_owned()))
        }
        #[cfg(target_os = "android")]
        10 if value.r#stringValue.is_none() && value.r#blobValue.is_none()
            && value.r#stringArrayValue.is_none() && !inactive_scalar=>{
            value.r#binderValue.clone().map(|binder|{
                let declaration=crate::native_framework_binder::local_object_declaration(&binder);
                if let Some(logical)=crate::native_framework_binder::logical_from_binder(&binder){
                    ContentValue::Binder(unsafe{native_content_types::BinderObject::from_logical_parts(logical,declaration)})
                }else{
                    ContentValue::Binder(unsafe{native_content_types::BinderObject::from_owned_parts(binder,declaration)})
                }
            }).ok_or_else(||ContentError::Operation("IBinder ContentValue is null".into()))
        },
        _ => Err(ContentError::Operation(
            "invalid or ambiguous NativeContentValue".to_owned(),
        )),
    }
}

fn value_to_wire(value: &ContentValue) -> Result<WireValue,ContentError> {
    let mut wire = WireValue::default();
    match value {
        ContentValue::Null => wire.r#kind = VALUE_NULL,
        ContentValue::String(value) => {
            wire.r#kind = VALUE_STRING; wire.r#stringValue = Some(value.clone());
        }
        ContentValue::Integer(value) => {
            wire.r#kind = VALUE_INTEGER; wire.r#integerValue = *value;
        }
        ContentValue::Float(value) => {
            wire.r#kind = VALUE_DOUBLE; wire.r#doubleValue = *value;
        }
        ContentValue::Boolean(value) => {
            wire.r#kind = VALUE_BOOLEAN; wire.r#booleanValue = *value;
        }
        ContentValue::Blob(value) => {
            wire.r#kind = VALUE_BLOB; wire.r#blobValue = Some(value.clone());
        }
        ContentValue::IntArray(values) => {
            wire.r#kind = VALUE_INT_ARRAY; wire.r#intArrayValue = Some(values.clone());
        }
        ContentValue::StringArray(values) => {
            use native_content_aidl::aidl::android::content::nativecontent::NativeContentStringUtf16::NativeContentStringUtf16;
            wire.r#kind = VALUE_STRING_ARRAY;
            wire.r#stringArrayValue = Some(values.iter().map(|units| units.as_ref().map(|units| NativeContentStringUtf16 {
                r#codeUnits: Some(units.clone()),
            })).collect());
        }
        ContentValue::MemoryIntArray(array) => {
            wire.r#kind = VALUE_MEMORY_INT_ARRAY;
            wire.r#memoryIntArrayValue.set_parcelable(Arc::new(MemoryIntArrayParcel(Some(array.clone()))))
                .expect("local MemoryIntArray carrier matches Content holder stability");
        }
        ContentValue::ParcelableList(list) => {
            wire.r#kind = VALUE_PARCELABLE_LIST;
            wire.r#parcelableListValue.set_parcelable(Arc::new(ParcelableListParcel(Some(list.clone()))))
                .expect("local ParcelableList carrier matches Content holder stability");
        }
        ContentValue::Parcelable(object) => {
            wire.r#kind = VALUE_PARCELABLE;
            wire.r#parcelableValue.set_parcelable(Arc::new(ParcelableParcel(Some(object.clone()))))
                .expect("local Parcelable carrier matches Content holder stability");
        }
        #[cfg(target_os = "android")]
        ContentValue::RemoteCallback(callback) => {
            wire.r#kind = 9;
            wire.r#remoteCallbackValue = Some(callback.clone());
        }
        #[cfg(target_os = "android")]
        ContentValue::Binder(value)=>{
            wire.r#kind=10;
            wire.r#binderValue=Some(if let Some(logical)=value.logical_reference(){
                crate::native_framework_binder::binder_from_logical(logical).map_err(ContentError::Original)?
            }else{value.native_binder().expect("native or logical original Binder").clone()});
        }
    }
    Ok(wire)
}

fn named_values_from_wire(
    values: &[WireNamedValue],
) -> Result<BTreeMap<String, ContentValue>, ContentError> {
    let mut result = BTreeMap::new();
    for value in values {
        if value.r#name.is_empty() || value.r#name.as_bytes().contains(&0) {
            return Err(ContentError::Operation(
                "NativeContentNamedValue has an invalid name".to_owned(),
            ));
        }
        let converted = value_from_wire(&value.r#value)?;
        if result.insert(value.r#name.clone(), converted).is_some() {
            return Err(ContentError::Operation(format!(
                "duplicate NativeContentNamedValue {:?}",
                value.r#name
            )));
        }
    }
    Ok(result)
}

fn nullable_named_values_from_wire(
    values: Option<&[Option<WireNamedValue>]>,
) -> Result<Option<BTreeMap<String, ContentValue>>, ContentError> {
    let Some(values) = values else {
        return Ok(None);
    };
    let mut result = BTreeMap::new();
    for value in values {
        let value = value.as_ref().ok_or_else(|| {
            ContentError::Operation("NativeContentNamedValue array contains null".to_owned())
        })?;
        if value.r#name.is_empty() || value.r#name.as_bytes().contains(&0) {
            return Err(ContentError::Operation(
                "NativeContentNamedValue has an invalid name".to_owned(),
            ));
        }
        if result
            .insert(value.r#name.clone(), value_from_wire(&value.r#value)?)
            .is_some()
        {
            return Err(ContentError::Operation(format!(
                "duplicate NativeContentNamedValue {:?}",
                value.r#name
            )));
        }
    }
    Ok(Some(result))
}

fn named_values_to_wire(values: &BTreeMap<String, ContentValue>) -> Result<Vec<WireNamedValue>,ContentError> {
    values
        .iter()
        .map(|(name, value)| Ok(WireNamedValue {
            r#name: name.clone(),
            r#value: value_to_wire(value)?,
        }))
        .collect()
}

fn projection_from_wire(
    projection: Option<&[Option<String>]>,
) -> Result<Option<Vec<String>>, ContentError> {
    projection
        .map(|projection| {
            projection
                .iter()
                .map(|column| {
                    column
                        .clone()
                        .filter(|column| !column.as_bytes().contains(&0))
                        .ok_or_else(|| {
                            ContentError::Operation(
                                "projection contains null/invalid column".to_owned(),
                            )
                        })
                })
                .collect()
        })
        .transpose()
}

fn query_result_to_wire(result: &ContentQueryResult) -> Result<WireQueryResult, ContentError> {
    if result
        .rows
        .iter()
        .any(|row| row.len() != result.columns.len())
    {
        return Err(ContentError::Operation(
            "provider query returned a ragged row set".to_owned(),
        ));
    }
    Ok(WireQueryResult {
        r#columns: result.columns.clone(),
        r#cells: result
            .rows
            .iter()
            .flat_map(|row| row.iter().map(value_to_wire))
            .collect::<Result<_,_>>()?,
        r#rowCount: i32::try_from(result.rows.len())
            .map_err(|_| ContentError::Operation("query row count does not fit int".to_owned()))?,
        r#generation: wire_generation(result.generation, "query")?,
    })
}

fn query_result_from_wire(result: &WireQueryResult) -> Result<ContentQueryResult, ContentError> {
    let row_count = usize::try_from(result.r#rowCount)
        .map_err(|_| ContentError::Operation("negative query row count".to_owned()))?;
    let cell_count = row_count
        .checked_mul(result.r#columns.len())
        .ok_or_else(|| ContentError::Operation("query result dimensions overflow".to_owned()))?;
    if result.r#cells.len() != cell_count {
        return Err(ContentError::Operation(
            "query result cell count does not match dimensions".to_owned(),
        ));
    }
    let cells = result
        .r#cells
        .iter()
        .map(value_from_wire)
        .collect::<Result<Vec<_>, _>>()?;
    let rows = if result.r#columns.is_empty() {
        if row_count != 0 {
            return Err(ContentError::Operation(
                "query result has rows but no columns".to_owned(),
            ));
        }
        Vec::new()
    } else {
        cells
            .chunks(result.r#columns.len())
            .map(|row| row.to_vec())
            .collect()
    };
    Ok(ContentQueryResult {
        columns: result.r#columns.clone(),
        rows,
        generation: nonnegative_generation(result.r#generation, "query")?,
    })
}

fn call_result_to_wire(result: &ContentCallResult) -> Result<WireCallResult, ContentError> {
    Ok(WireCallResult {
        r#hasValues: result.values.is_some(),
        r#values: result
            .values
            .as_ref()
            .map(|values| named_values_to_wire(&values.0))
            .transpose()?.unwrap_or_default(),
        r#generation: wire_generation(result.generation, "call")?,
    })
}

fn call_result_from_wire(result: &WireCallResult) -> Result<ContentCallResult, ContentError> {
    if !result.r#hasValues && !result.r#values.is_empty() {
        return Err(ContentError::Operation(
            "NativeContentCallResult has values while hasValues is false".to_owned(),
        ));
    }
    Ok(ContentCallResult {
        values: result
            .r#hasValues
            .then(|| named_values_from_wire(&result.r#values))
            .transpose()?
            .map(ContentArguments),
        generation: nonnegative_generation(result.r#generation, "call")?,
    })
}

fn mutation_kind_from_wire(kind: i32) -> Result<MutationKind, ContentError> {
    match kind {
        MUTATION_INSERT => Ok(MutationKind::Insert),
        MUTATION_UPDATE => Ok(MutationKind::Update),
        MUTATION_DELETE => Ok(MutationKind::Delete),
        _ => Err(ContentError::Operation(format!(
            "unknown content mutation kind {kind}"
        ))),
    }
}

fn mutation_kind_to_wire(kind: MutationKind) -> i32 {
    match kind {
        MutationKind::Insert => MUTATION_INSERT,
        MutationKind::Update => MUTATION_UPDATE,
        MutationKind::Delete => MUTATION_DELETE,
    }
}

fn mutation_result_to_wire(
    result: &ContentMutationResult,
) -> Result<WireMutationResult, ContentError> {
    Ok(WireMutationResult {
        r#affectedRows: result.affected_rows,
        r#insertedUri: result.inserted_uri.as_ref().map(uri_to_wire),
        r#generation: wire_generation(result.generation, "mutation")?,
    })
}

fn mutation_result_from_wire(
    result: &WireMutationResult,
) -> Result<ContentMutationResult, ContentError> {
    Ok(ContentMutationResult {
        affected_rows: result.r#affectedRows,
        inserted_uri: result
            .r#insertedUri
            .as_ref()
            .map(uri_from_wire)
            .transpose()?,
        generation: nonnegative_generation(result.r#generation, "mutation")?,
    })
}

struct ParcelContentFileDescriptor(ParcelFileDescriptor);

impl ContentFileDescriptor for ParcelContentFileDescriptor {
    fn raw_fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
}

fn duplicate_descriptor(
    descriptor: &dyn ContentFileDescriptor,
) -> Result<ParcelFileDescriptor, ContentError> {
    let duplicated = unsafe { libc::fcntl(descriptor.raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if duplicated < 0 {
        return Err(ContentError::Operation(format!(
            "duplicating provider file descriptor failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    let file = unsafe { File::from_raw_fd(duplicated) };
    Ok(ParcelFileDescriptor::new(file))
}

struct NativeContentProviderBinder {
    endpoint: Arc<dyn ContentProviderEndpoint>,
}

impl Interface for NativeContentProviderBinder {}

impl INativeContentProvider for NativeContentProviderBinder {
    fn r#getType(
        &self,
        attribution: &WireAttribution,
        uri: &WireUri,
    ) -> binder::Result<Option<String>> {
        let transaction = BinderTransactionContext::capture();
        let uri = uri_from_wire(uri)
            .and_then(|uri| uri.without_user_id())
            .map_err(content_status)?;
        self.endpoint
            .get_type(
                &attribution_from_wire(attribution, &transaction).map_err(content_status)?,
                &uri,
            )
            .map_err(content_status)
    }

    fn r#query(
        &self,
        attribution: &WireAttribution,
        uri: &WireUri,
        projection: Option<&[Option<String>]>,
        arguments: Option<&[Option<WireNamedValue>]>,
    ) -> binder::Result<Option<WireQueryResult>> {
        let transaction = BinderTransactionContext::capture();
        let query = ContentQuery {
            uri: uri_from_wire(uri).map_err(content_status)?,
            projection: projection_from_wire(projection).map_err(content_status)?,
            arguments: nullable_named_values_from_wire(arguments)
                .map_err(content_status)?
                .map(ContentArguments),
        };
        self.endpoint
            .query(
                &attribution_from_wire(attribution, &transaction).map_err(content_status)?,
                &query,
            )
            .and_then(|result| result.as_ref().map(query_result_to_wire).transpose())
            .map_err(content_status)
    }

    fn r#call(
        &self,
        attribution: &WireAttribution,
        authority: &str,
        method: &str,
        argument: Option<&str>,
        extras: Option<&[Option<WireNamedValue>]>,
    ) -> binder::Result<Option<WireCallResult>> {
        let transaction = BinderTransactionContext::capture();
        let call = ContentCall {
            authority: authority.to_owned(),
            method: method.to_owned(),
            argument: argument.map(str::to_owned),
            extras: nullable_named_values_from_wire(extras)
                .map_err(content_status)?
                .map(ContentArguments),
        };
        self.endpoint
            .call(
                &attribution_from_wire(attribution, &transaction).map_err(content_status)?,
                &call,
            )
            .and_then(|result| result.as_ref().map(call_result_to_wire).transpose())
            .map_err(content_status)
    }

    fn r#mutate(
        &self,
        attribution: &WireAttribution,
        kind: i32,
        uri: &WireUri,
        values: &[WireNamedValue],
        arguments: Option<&[Option<WireNamedValue>]>,
    ) -> binder::Result<WireMutationResult> {
        let transaction = BinderTransactionContext::capture();
        let mutation = ContentMutation {
            kind: mutation_kind_from_wire(kind).map_err(content_status)?,
            uri: uri_from_wire(uri).map_err(content_status)?,
            values: named_values_from_wire(values).map_err(content_status)?,
            arguments: nullable_named_values_from_wire(arguments)
                .map_err(content_status)?
                .map(ContentArguments),
        };
        self.endpoint
            .mutate(
                &attribution_from_wire(attribution, &transaction).map_err(content_status)?,
                &mutation,
            )
            .and_then(|result| mutation_result_to_wire(&result))
            .map_err(content_status)
    }

    fn r#openFile(
        &self,
        attribution: &WireAttribution,
        uri: &WireUri,
        mode: &str,
    ) -> binder::Result<Option<ParcelFileDescriptor>> {
        let transaction = BinderTransactionContext::capture();
        let uri = uri_from_wire(uri)
            .and_then(|uri| uri.without_user_id())
            .map_err(content_status)?;
        let descriptor = self
            .endpoint
            .open_file(
                &attribution_from_wire(attribution, &transaction).map_err(content_status)?,
                &uri,
                mode,
            )
            .map_err(content_status)?;
        // Core returns an owned descriptor. Keep its ownership untouched and return a CLOEXEC
        // duplicate; generated Binder parceling transfers another owned duplicate to the client.
        descriptor
            .as_deref()
            .map(duplicate_descriptor)
            .transpose()
            .map_err(content_status)
    }
}

/// Exports a provider owner without moving its state into this adapter.
pub fn export_content_provider(
    endpoint: Arc<dyn ContentProviderEndpoint>,
) -> Strong<dyn INativeContentProvider> {
    #[cfg(target_os = "android")]
    { return cursor_transport::export(endpoint); }
    #[cfg(not(target_os = "android"))]
    BnNativeContentProvider::new_binder(
        NativeContentProviderBinder { endpoint },
        BinderFeatures::default(),
    )
}

struct ProviderProxyEntry {
    endpoint: Weak<dyn ContentProviderEndpoint>,
    proxy: binder::Weak<dyn INativeContentProvider>,
}

#[derive(Default)]
struct ProviderProxyRegistry {
    entries: Mutex<BTreeMap<u64, ProviderProxyEntry>>,
}

impl ProviderProxyRegistry {
    fn import(
        &self,
        proxy: Strong<dyn INativeContentProvider>,
    ) -> Result<Arc<dyn ContentProviderEndpoint>, ContentError> {
        let target = proxy.as_binder();
        let mut entries = lock_unpoisoned(&self.entries);
        entries.retain(|_, entry| entry.endpoint.strong_count() != 0);
        if let Some(endpoint) = entries.values().find_map(|entry| {
            let existing_proxy = entry.proxy.upgrade().ok()?;
            (existing_proxy.as_binder() == target)
                .then(|| entry.endpoint.upgrade())
                .flatten()
        }) {
            return Ok(endpoint);
        }
        let id = next_adapter_id("provider")?;
        let endpoint: Arc<dyn ContentProviderEndpoint> = Arc::new(BinderContentProviderEndpoint {
            id,
            proxy: proxy.clone(),
        });
        entries.insert(
            id,
            ProviderProxyEntry {
                endpoint: Arc::downgrade(&endpoint),
                proxy: Strong::downgrade(&proxy),
            },
        );
        Ok(endpoint)
    }

    fn proxy(
        &self,
        endpoint: &Arc<dyn ContentProviderEndpoint>,
    ) -> Result<Strong<dyn INativeContentProvider>, ContentError> {
        let mut entries = lock_unpoisoned(&self.entries);
        entries.retain(|_, entry| entry.endpoint.strong_count() != 0);
        let entry = entries.get(&endpoint.endpoint_id()).ok_or_else(|| {
            ContentError::Operation(
                "provider endpoint has no original INativeContentProvider Binder".to_owned(),
            )
        })?;
        let registered = entry.endpoint.upgrade().ok_or(ContentError::ProviderDead)?;
        if !arc_data_ptr_eq(&registered, endpoint) {
            return Err(ContentError::Operation(
                "provider endpoint identity was reused".to_owned(),
            ));
        }
        entry
            .proxy
            .upgrade()
            .map_err(|_| ContentError::ProviderDead)
    }
}

struct BinderContentProviderEndpoint {
    id: u64,
    proxy: Strong<dyn INativeContentProvider>,
}

impl ContentProviderEndpoint for BinderContentProviderEndpoint {
    #[cfg(target_os = "android")]
    fn get_type_utf16(&self, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference)
        -> Result<Option<Vec<u16>>, crate::native_database_cursor::contract::CursorFailure> {
        cursor_transport::get_type(&self.proxy.as_binder(), Some(attribution), uri)
    }
    #[cfg(target_os = "android")]
    fn get_type_anonymous(&self, uri: &native_uri_abi::UriReference)
        -> Result<Option<Vec<u16>>, crate::native_database_cursor::contract::CursorFailure> {
        cursor_transport::get_type(&self.proxy.as_binder(), None, uri)
    }
    fn endpoint_id(&self) -> u64 {
        self.id
    }

    fn is_alive(&self) -> bool {
        self.proxy.as_binder().is_binder_alive()
    }

    #[cfg(target_os = "android")]
    fn query_cursor(&self, attribution: &ContentAttribution,
        query: &crate::native_content_runtime::ContentCursorQuery)
        -> Result<Option<Arc<dyn crate::native_database_cursor::contract::CrossProcessCursor>>,
            crate::native_database_cursor::contract::CursorFailure> {
        cursor_transport::query(&self.proxy.as_binder(), attribution, query)
    }

    #[cfg(target_os = "android")]
    fn insert_values(&self, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference,
        values: Option<Arc<crate::native_content_values::ContentValues>>)
        -> Result<Option<native_uri_abi::UriReference>, crate::native_database_cursor::contract::CursorFailure> {
        cursor_transport::insert(&self.proxy.as_binder(), attribution, uri, values)
    }

    #[cfg(target_os = "android")]
    fn delete_selection(&self, attribution: &ContentAttribution, uri: &native_uri_abi::UriReference,
        selection: Option<&[u16]>, arguments: Option<&[Option<Vec<u16>>]>)
        -> Result<i32, crate::native_database_cursor::contract::CursorFailure> {
        cursor_transport::delete(&self.proxy.as_binder(), attribution, uri, selection, arguments)
    }

    fn get_type(
        &self,
        attribution: &ContentAttribution,
        uri: &ContentUri,
    ) -> Result<Option<String>, ContentError> {
        #[cfg(target_os = "android")]
        if let Some(endpoint) = cursor_transport::local(&self.proxy.as_binder()) {
            return endpoint.get_type(&cursor_transport::local_attribution(attribution)?, uri);
        }
        self.proxy
            .r#getType(&attribution_to_wire(attribution), &uri_to_wire(uri))
            .map_err(|status| content_error(status, Some((uri.authority(), uri.user_id_or(-1)))))
    }

    fn query(
        &self,
        attribution: &ContentAttribution,
        query: &ContentQuery,
    ) -> Result<Option<ContentQueryResult>, ContentError> {
        let projection = query.projection.as_ref().map(|projection| {
            projection
                .iter()
                .cloned()
                .map(Some)
                .collect::<Vec<Option<String>>>()
        });
        let arguments = query.arguments.as_ref().map(|arguments| {
            Ok::<_,ContentError>(named_values_to_wire(&arguments.0)?
                .into_iter()
                .map(Some)
                .collect::<Vec<_>>())
        }).transpose()?;
        self.proxy
            .r#query(
                &attribution_to_wire(attribution),
                &uri_to_wire(&query.uri),
                projection.as_deref(),
                arguments.as_deref(),
            )
            .map_err(|status| {
                content_error(
                    status,
                    Some((query.uri.authority(), query.uri.user_id_or(-1))),
                )
            })?
            .as_ref()
            .map(query_result_from_wire)
            .transpose()
    }

    fn call(
        &self,
        attribution: &ContentAttribution,
        call: &ContentCall,
    ) -> Result<Option<ContentCallResult>, ContentError> {
        let extras = call.extras.as_ref().map(|extras| {
            Ok::<_,ContentError>(named_values_to_wire(&extras.0)?
                .into_iter()
                .map(Some)
                .collect::<Vec<_>>())
        }).transpose()?;
        self.proxy
            .r#call(
                &attribution_to_wire(attribution),
                &call.authority,
                &call.method,
                call.argument.as_deref(),
                extras.as_deref(),
            )
            .map_err(|status| {
                #[cfg(target_os = "android")]
                let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeContentDiag",
                    &format!("DIAG error typed_interface=INativeContentProvider method=call authority={:?} user=UNKNOWN binder_remote={} argument_present={} extras_present={} payload=REDACTED",
                        call.authority, self.proxy.as_binder().is_remote(), call.argument.is_some(), call.extras.is_some()));
                content_error(status, None)
            })?
            .as_ref()
            .map(call_result_from_wire)
            .transpose()
    }

    fn mutate(
        &self,
        attribution: &ContentAttribution,
        mutation: &ContentMutation,
    ) -> Result<ContentMutationResult, ContentError> {
        let values = named_values_to_wire(&mutation.values)?;
        let arguments = mutation.arguments.as_ref().map(|arguments| {
            Ok::<_,ContentError>(named_values_to_wire(&arguments.0)?
                .into_iter()
                .map(Some)
                .collect::<Vec<_>>())
        }).transpose()?;
        let result = self
            .proxy
            .r#mutate(
                &attribution_to_wire(attribution),
                mutation_kind_to_wire(mutation.kind),
                &uri_to_wire(&mutation.uri),
                &values,
                arguments.as_deref(),
            )
            .map_err(|status| content_error(status, None))?;
        mutation_result_from_wire(&result)
    }

    fn open_file(
        &self,
        attribution: &ContentAttribution,
        uri: &ContentUri,
        mode: &str,
    ) -> Result<Option<Box<dyn ContentFileDescriptor>>, ContentError> {
        let descriptor = self
            .proxy
            .r#openFile(&attribution_to_wire(attribution), &uri_to_wire(uri), mode)
            .map_err(|status| content_error(status, None))?;
        Ok(descriptor.map(|descriptor| {
            Box::new(ParcelContentFileDescriptor(descriptor)) as Box<dyn ContentFileDescriptor>
        }))
    }
}

struct BinderProviderDeathRegistration {
    binder: SpIBinder,
    recipient: Option<DeathRecipient>,
    dead: Arc<AtomicBool>,
}

impl ProviderDeathRegistration for BinderProviderDeathRegistration {}

impl Drop for BinderProviderDeathRegistration {
    fn drop(&mut self) {
        if self.dead.load(Ordering::Acquire) {
            self.recipient.take();
        } else if let Some(mut recipient) = self.recipient.take() {
            let _ = self.binder.unlink_to_death(&mut recipient);
        }
    }
}

#[derive(Clone, Default)]
pub struct ContentProviderBinderAdapter {
    providers: Arc<ProviderProxyRegistry>,
}

impl ContentProviderBinderAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Imports the original provider Binder. Lifecycle publication and acquisition must share
    /// this adapter so AMS can return that exact Binder rather than proxying provider calls.
    pub fn import_provider(
        &self,
        proxy: Strong<dyn INativeContentProvider>,
    ) -> Result<Arc<dyn ContentProviderEndpoint>, ContentError> {
        self.providers.import(proxy)
    }

    /// Returns the exact provider Binder previously imported by this adapter.
    ///
    /// AMS uses this narrow read-only projection for the canonical
    /// `IApplicationThread.unstableProviderDied(IBinder)` callback. It deliberately fails when
    /// the endpoint did not originate in this adapter; callers must never substitute the
    /// adapter-local numeric endpoint ID for Binder identity.
    pub fn original_provider(
        &self,
        endpoint: &Arc<dyn ContentProviderEndpoint>,
    ) -> Result<Strong<dyn INativeContentProvider>, ContentError> {
        self.providers.proxy(endpoint)
    }
}

/// Adapts one already-owned local provider Binder to the endpoint identity reserved before its
/// construction.
///
/// This is the system-process SettingsProvider handoff: the image constructed the original
/// Binder with `endpoint_id`, while ActivityThread needs a Rust endpoint implementing the same
/// transport. No proxy registry or replacement identity is created, and the caller remains
/// responsible for the image's exact detach lifecycle.
pub fn import_content_provider_with_endpoint_id(
    proxy: Strong<dyn INativeContentProvider>,
    endpoint_id: u64,
) -> Result<Arc<dyn ContentProviderEndpoint>, ContentError> {
    if endpoint_id == 0 || endpoint_id > i64::MAX as u64 || !proxy.as_binder().is_binder_alive() {
        return Err(ContentError::Operation(
            "invalid pre-reserved ContentProvider endpoint identity or dead Binder".to_owned(),
        ));
    }
    Ok(Arc::new(BinderContentProviderEndpoint {
        id: endpoint_id,
        proxy,
    }))
}

impl ProviderDeathAuthority for ContentProviderBinderAdapter {
    fn link_endpoint_death(
        &self,
        endpoint: Arc<dyn ContentProviderEndpoint>,
        callback: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn ProviderDeathRegistration>>, ContentError> {
        let proxy = self.original_provider(&endpoint)?;
        let mut binder = proxy.as_binder();
        if !binder.is_remote() {
            return Ok(None);
        }
        let dead = Arc::new(AtomicBool::new(false));
        let dead_for_callback = Arc::clone(&dead);
        let mut recipient = DeathRecipient::new(move || {
            dead_for_callback.store(true, Ordering::Release);
            callback();
        });
        binder.link_to_death(&mut recipient).map_err(|status| {
            if status == StatusCode::DEAD_OBJECT {
                ContentError::ProviderDead
            } else {
                ContentError::Operation(format!("linking provider Binder death failed: {status:?}"))
            }
        })?;
        if dead.load(Ordering::Acquire) || !binder.is_binder_alive() {
            let _ = binder.unlink_to_death(&mut recipient);
            return Err(ContentError::ProviderDead);
        }
        Ok(Some(Box::new(BinderProviderDeathRegistration {
            binder,
            recipient: Some(recipient),
            dead,
        })))
    }
}

impl ContentRuntimeDiagnostics for ContentProviderBinderAdapter {
    fn record(&self, detail: &str) {
        log::error!("Native Content Binder: {detail}");
    }
}

struct NativeContentObserverBinder {
    observer: Arc<dyn ContentObserverDispatch>,
}

impl Interface for NativeContentObserverBinder {}

impl INativeContentObserver for NativeContentObserverBinder {
    fn r#onChange(
        &self,
        self_change: bool,
        uris: &[WireUri],
        flags: i32,
        user_id: i32,
    ) -> binder::Result<()> {
        let flags = flags as u32;
        let uris = uris
            .iter()
            .map(uri_from_wire)
            .collect::<Result<Vec<_>, _>>()
            .map_err(content_status)?;
        self.observer
            .dispatch(ContentObserverChange {
                self_change,
                uris,
                flags,
                user_id,
            })
            .map_err(content_status)
    }
}

struct ClientObserverEntry {
    observer: Weak<dyn ContentObserverTransport>,
}

struct BinderContentObserver {
    id: u64,
    dispatch: Arc<ContentObserverDispatchFactory>,
    // Original JavaBBinderHolder caches wp<JavaBBinder>, not the GlobalRef
    // carrying native Binder itself. A strong cache would close an owner cycle.
    binder: Mutex<Option<WpIBinder>>,
}

impl ContentObserverBinder for BinderContentObserver {
    fn observer_id(&self) -> u64 { self.id }
    fn as_binder(&self) -> Result<SpIBinder, ContentError> {
        let mut cached = lock_unpoisoned(&self.binder);
        if let Some(binder) = cached.as_ref().and_then(WpIBinder::promote) {
            return Ok(binder);
        }
        let observer = (self.dispatch)()?;
        // This real native Binder's user data holds the same whole callback
        // until its final local/remote reference drops; mTransport holds only
        // the weak bridge above. No registration-success/rollback guess occurs.
        let binder = BnNativeContentObserver::new_binder(
            NativeContentObserverBinder { observer }, BinderFeatures::default());
        let mut binder = binder.as_binder();
        *cached = Some(binder.downgrade());
        Ok(binder)
    }
}

struct ContentServiceBinderClient {
    proxy: Strong<dyn INativeContentService>,
    observers: Mutex<BTreeMap<u64, ClientObserverEntry>>,
}

impl ContentServiceBinderClient {
    fn observer_binder(
        &self,
        observer: &Arc<dyn ContentObserverTransport>,
    ) -> Result<Strong<dyn INativeContentObserver>, ContentError> {
        let id = observer.observer_id();
        if id == 0 {
            return Err(ContentError::Operation(
                "ContentObserver identity is zero".to_owned(),
            ));
        }
        // The Binder belongs to ContentObserver.mTransport, not this service wrapper.
        // The logical Transport persists across calls. Its original native
        // holder creates/promotes the real strongly owner-rooted Binder only
        // for an outward reference, like JavaBBinderHolder.get.
        let transport = observer.get_content_observer(&|dispatch| Arc::new(BinderContentObserver {
            id, dispatch, binder: Mutex::new(None),
        }))?;
        let binder = transport.as_binder()?.into_interface::<dyn INativeContentObserver>()
            .map_err(|status| content_error(Status::from(status), None))?;
        // Only the existing notify-by-id lookup still uses this endpoint-local weak projection.
        // It neither owns Binder identity nor gates registration or unregistration.
        let mut observers = lock_unpoisoned(&self.observers);
        observers.retain(|_, entry| entry.observer.strong_count() != 0);
        observers.insert(id, ClientObserverEntry {
            observer: Arc::downgrade(observer),
        });
        Ok(binder)
    }

    fn register_observer(&self, uri: &ContentUri, notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>, user_id: i32, target_sdk: i32,
        rethrow_remote: bool) -> Result<bool, ContentError> {
        let binder = self.observer_binder(&observer)?;
        #[cfg(target_os = "android")]
        if crate::native_log_output::is_debug_loggable(c"NativeContentDiag") {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeContentDiag",
                &format!("DIAG request typed_interface=INativeContentService method=registerContentObserver aidl_slot=0 binder_remote={} authority={:?} user={} descendants={} target_sdk={} rethrow_remote={} payload=REDACTED",
                    self.proxy.as_binder().is_remote(), uri.authority(), user_id,
                    notify_for_descendants, target_sdk, rethrow_remote));
        }
        match self.proxy.r#registerContentObserver(
            &uri_to_wire(uri), notify_for_descendants, &binder, user_id, target_sdk,
        ) {
            Ok(accepted) => Ok(accepted),
            Err(status) => {
                crate::native_content_runtime::binder_error::diagnostic_status(
                    "INativeContentService.registerContentObserver", Some((uri.authority(), user_id)), &status);
                let status = if rethrow_remote
                    && native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                Err(content_error(status, Some((uri.authority(), user_id))))
            }
        }
    }

    fn unregister_observer(&self, observer: Arc<dyn ContentObserverBinder>, retained: bool)
        -> Result<(), ContentError> {
        // The resolver already released mTransport before lookup/IPC. Preserve that owned
        // Binder even across a new endpoint wrapper, remote error or repeated registration.
        let binder = observer.as_binder()?.into_interface::<dyn INativeContentObserver>()
            .map_err(|status| content_error(Status::from(status), None))?;
        self.proxy.r#unregisterContentObserver(&binder).map_err(|status| {
            let status = if retained
                && native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            content_error(status, None)
        })
    }
}

impl ContentObserverServiceEndpoint for ContentServiceBinderClient {
    fn register(
        &self,
        uri: &ContentUri,
        notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>,
        user_id: i32,
        target_sdk: i32,
    ) -> Result<bool, ContentError> {
        self.register_observer(uri, notify_for_descendants, observer, user_id, target_sdk, false)
    }

    fn register_retained(&self, uri: &ContentUri, notify_for_descendants: bool,
        observer: Arc<dyn ContentObserverTransport>, user_id: i32, target_sdk: i32)
        -> Result<bool, ContentError> {
        self.register_observer(uri, notify_for_descendants, observer, user_id, target_sdk, true)
    }

    fn unregister(&self, observer: Arc<dyn ContentObserverBinder>) -> Result<(), ContentError> {
        self.unregister_observer(observer, false)
    }

    fn unregister_retained(&self, observer: Arc<dyn ContentObserverBinder>) -> Result<(), ContentError> {
        self.unregister_observer(observer, true)
    }

    fn notify_change(
        &self,
        request: ContentObserverServiceNotifyRequest<'_>,
    ) -> Result<(), ContentError> {
        let ContentObserverServiceNotifyRequest {
            uris,
            source_observer_id,
            source_wants_self,
            flags,
            user_id,
            target_sdk,
            calling_package,
        } = request;
        let source = source_observer_id
            .map(|id| {
                lock_unpoisoned(&self.observers)
                    .get(&id)
                    .and_then(|entry| entry.observer.upgrade())
                    .ok_or_else(|| {
                        ContentError::Operation("unknown source ContentObserver".to_owned())
                    })
            })
            .transpose()?;
        let source = source.as_ref().map(|observer| self.observer_binder(observer)).transpose()?;
        let flags = flags as i32;
        let uris = uris.iter().map(uri_to_wire).collect::<Vec<_>>();
        self.proxy
            .r#notifyChange(
                &uris,
                source.as_ref(),
                source_wants_self,
                flags,
                user_id,
                target_sdk,
                calling_package,
            )
            .map_err(crate::native_content_runtime::binder_error::notification_error)
    }
}


pub fn connect_content_service(
    proxy: Strong<dyn INativeContentService>,
) -> Arc<dyn ContentObserverServiceEndpoint> {
    Arc::new(ContentServiceBinderClient {
        proxy,
        observers: Mutex::new(BTreeMap::new()),
    })
}

/// ContentResolver.getContentService uses its process-shared Framework cache. This adapter
/// retains only observer wire identities, never a service authority or a second service cache.
pub fn framework_content_service() -> binder::Result<Arc<dyn ContentObserverServiceEndpoint>> {
    extern "C" { fn native_content_resolver_get_service(failure: *mut *mut std::ffi::c_void)
        -> *mut binder::unstable_api::AIBinder; }
    let mut failure = std::ptr::null_mut();
    let raw = unsafe { native_content_resolver_get_service(&mut failure) };
    if !failure.is_null() { return Err(native_binder_death::failure::callback_failure_to_status(
        unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })); }
    let service = unsafe { binder::unstable_api::new_spibinder(raw) }
        .expect("successful canonical Content service lookup returned one strong Binder");
    Ok(connect_content_service(service.into_interface::<dyn INativeContentService>().map_err(Status::from)?))
}

/// ContentResolver.getSyncAdapterPackageAsUser's static service-cache route.
/// The C accessor retains the one process-shared ContentResolver service Binder;
/// this function creates no second cache or SyncManager shortcut.
pub fn framework_sync_adapter_package_as_user(account_type: &str, authority: &str,
    user_id: i32) -> binder::Result<Option<String>> {
    extern "C" { fn native_content_resolver_get_service(failure: *mut *mut std::ffi::c_void)
        -> *mut binder::unstable_api::AIBinder; }
    let mut failure = std::ptr::null_mut();
    let raw = unsafe { native_content_resolver_get_service(&mut failure) };
    if !failure.is_null() { return Err(native_binder_death::failure::callback_failure_to_status(
        unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })); }
    let service = unsafe { binder::unstable_api::new_spibinder(raw) }
        .expect("successful canonical Content service lookup returned one strong Binder");
    let proxy = service.into_interface::<dyn INativeContentService>()
        .map_err(Status::from)?;
    proxy.r#getSyncAdapterPackageAsUser(account_type, authority, user_id).map_err(|error| {
        if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error }
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CapturedContentCallingIdentity {
    pub pid: i32,
    pub uid: u32,
}

thread_local! {
    static CONTENT_CALLING_IDENTITY: RefCell<Vec<CapturedContentCallingIdentity>> =
        const { RefCell::new(Vec::new()) };
}

/// Transaction-scoped caller source injected into AMS ContentProviderHelper. It contains no
/// process state; the lifecycle Stub pushes the captured caller before clearing Binder identity.
#[derive(Clone, Default)]
pub struct BinderContentCallingIdentitySource;

struct ContentCallingIdentityScope {
    identity: CapturedContentCallingIdentity,
    _thread_affinity: std::marker::PhantomData<Rc<()>>,
}

/// Unforgeable, transaction-thread-affine capability retained only while one embedded or
/// standalone ContentProvider dispatch is executing. Field order is deliberate: Binder identity
/// is restored before the D05 caller scope and transaction work-source scope are released.
struct ContentDispatchTransaction {
    caller: CapturedContentCallingIdentity,
    _cleared_identity: BinderCallingIdentity,
    _caller_scope: ContentCallingIdentityScope,
    _transaction: BinderTransactionContext,
}

impl BinderContentCallingIdentitySource {
    pub fn new() -> Self {
        Self
    }

    pub fn calling_identity(&self) -> Result<CapturedContentCallingIdentity, String> {
        CONTENT_CALLING_IDENTITY.with(|stack| {
            stack
                .borrow()
                .last()
                .copied()
                .ok_or_else(|| "Content lifecycle call has no captured Binder identity".to_owned())
        })
    }

    fn enter(&self, transaction: &BinderTransactionContext) -> ContentCallingIdentityScope {
        self.enter_captured(CapturedContentCallingIdentity {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
        })
    }

    fn enter_captured(
        &self,
        identity: CapturedContentCallingIdentity,
    ) -> ContentCallingIdentityScope {
        CONTENT_CALLING_IDENTITY.with(|stack| stack.borrow_mut().push(identity));
        ContentCallingIdentityScope {
            identity,
            _thread_affinity: std::marker::PhantomData,
        }
    }

    fn bind_transaction(
        &self,
        transaction: BinderTransactionContext,
    ) -> ContentDispatchTransaction {
        let caller = CapturedContentCallingIdentity {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
        };
        let caller_scope = self.enter(&transaction);
        let cleared_identity = BinderCallingIdentity::clear();
        ContentDispatchTransaction {
            caller,
            _cleared_identity: cleared_identity,
            _caller_scope: caller_scope,
            _transaction: transaction,
        }
    }
}

impl Drop for ContentCallingIdentityScope {
    fn drop(&mut self) {
        CONTENT_CALLING_IDENTITY.with(|stack| {
            let popped = stack.borrow_mut().pop();
            debug_assert_eq!(popped, Some(self.identity));
        });
    }
}

struct ClientConnectionEntry {
    connection: Weak<dyn ContentProviderConnection>,
    binder: Strong<dyn INativeContentProviderConnection>,
}

#[derive(Default)]
struct ClientConnectionRegistry {
    entries: Mutex<BTreeMap<u64, ClientConnectionEntry>>,
}

struct BinderProviderConnection {
    id: u64,
    // Initial pending holders own only this local Binder lease, not a registry entry or
    // another AMS count. The publication holder imports the retained runtime capability.
    _pending_binder: Option<Strong<dyn INativeContentProviderConnection>>,
}

impl ContentProviderConnection for BinderProviderConnection {
    fn binder_identity(&self) -> u64 {
        self.id
    }
}

impl ClientConnectionRegistry {
    fn import(
        &self,
        binder: Strong<dyn INativeContentProviderConnection>,
        pending_holder: bool,
    ) -> Result<Arc<dyn ContentProviderConnection>, ContentError> {
        let id = next_adapter_id("client connection")?;
        let connection: Arc<dyn ContentProviderConnection> =
            Arc::new(BinderProviderConnection {
                id, _pending_binder: pending_holder.then(|| binder.clone()),
            });
        if !pending_holder {
            lock_unpoisoned(&self.entries).insert(
                id,
                ClientConnectionEntry {
                    connection: Arc::downgrade(&connection),
                    binder,
                },
            );
        }
        Ok(connection)
    }

    fn binder(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<Strong<dyn INativeContentProviderConnection>, ContentError> {
        let entries = lock_unpoisoned(&self.entries);
        let entry = entries
            .get(&connection.binder_identity())
            .ok_or_else(|| ContentError::Operation("unissued provider connection".to_owned()))?;
        let issued = entry.connection.upgrade().ok_or_else(|| {
            ContentError::Operation("expired provider connection capability".to_owned())
        })?;
        if !arc_data_ptr_eq(&issued, connection) {
            return Err(ContentError::Operation(
                "provider connection identity was reused".to_owned(),
            ));
        }
        Ok(entry.binder.clone())
    }

    fn remove(&self, connection: &Arc<dyn ContentProviderConnection>) {
        lock_unpoisoned(&self.entries).remove(&connection.binder_identity());
    }
}

struct ServerConnectionToken {
    _connection: Arc<dyn ContentProviderConnection>,
}

impl Interface for ServerConnectionToken {}
impl INativeContentProviderConnection for ServerConnectionToken {}

struct ServerConnectionEntry {
    binder: binder::Weak<dyn INativeContentProviderConnection>,
    connection: Weak<dyn ContentProviderConnection>,
}

#[derive(Default)]
struct ServerConnectionRegistry {
    entries: Mutex<Vec<ServerConnectionEntry>>,
}

/// Shared projection of the existing AMS connection-Binder table. Requests and publication
/// notifications must export through this same table, never through a second connection owner.
#[derive(Clone, Default)]
pub struct ContentProviderConnectionBinderAdapter {
    registry: Arc<ServerConnectionRegistry>,
}

impl ServerConnectionRegistry {
    fn export(
        &self,
        connection: Arc<dyn ContentProviderConnection>,
    ) -> Strong<dyn INativeContentProviderConnection> {
        let mut entries = lock_unpoisoned(&self.entries);
        entries.retain(|entry| entry.binder.upgrade().is_ok());
        if let Some(binder) = entries.iter().find_map(|entry| {
            let existing = entry.connection.upgrade()?;
            if existing.binder_identity() == connection.binder_identity() {
                entry.binder.upgrade().ok()
            } else { None }
        }) {
            return binder;
        }
        let binder = BnNativeContentProviderConnection::new_binder(
            ServerConnectionToken {
                _connection: Arc::clone(&connection),
            },
            BinderFeatures::default(),
        );
        entries.push(ServerConnectionEntry {
            binder: Strong::downgrade(&binder),
            connection: Arc::downgrade(&connection),
        });
        binder
    }

    fn resolve(
        &self,
        binder: &Strong<dyn INativeContentProviderConnection>,
    ) -> Result<Arc<dyn ContentProviderConnection>, ContentError> {
        let target = binder.as_binder();
        let mut entries = lock_unpoisoned(&self.entries);
        entries.retain(|entry| entry.binder.upgrade().is_ok());
        entries
            .iter()
            .find(|entry| {
                entry
                    .binder
                    .upgrade()
                    .map_or(false, |existing| existing.as_binder() == target)
            })
            .and_then(|entry| entry.connection.upgrade())
            .ok_or_else(|| {
                ContentError::PermissionDenied(
                    "provider connection was not issued by this AMS Stub".to_owned(),
                )
            })
    }

    fn remove(&self, binder: &Strong<dyn INativeContentProviderConnection>) {
        let target = binder.as_binder();
        lock_unpoisoned(&self.entries).retain(|entry| {
            entry
                .binder
                .upgrade()
                .map_or(false, |existing| existing.as_binder() != target)
        });
    }
}

struct ClientExternalTokenBinder;
impl Interface for ClientExternalTokenBinder {}
impl INativeExternalProviderToken for ClientExternalTokenBinder {}

struct ClientExternalEntry {
    token: Weak<dyn ExternalProviderToken>,
    binder: Strong<dyn INativeExternalProviderToken>,
    handles: u32,
}

#[derive(Default)]
struct ClientExternalRegistry {
    entries: Mutex<BTreeMap<u64, ClientExternalEntry>>,
}

impl ClientExternalRegistry {
    fn binder(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        require_alive: bool,
    ) -> Result<Strong<dyn INativeExternalProviderToken>, ContentError> {
        if require_alive && !token.is_alive() {
            return Err(ContentError::ProviderDead);
        }
        let id = token.binder_identity();
        if id == 0 {
            return Err(ContentError::Operation(
                "external provider token identity is zero".to_owned(),
            ));
        }
        let mut entries = lock_unpoisoned(&self.entries);
        entries.retain(|_, entry| entry.token.strong_count() != 0);
        if let Some(entry) = entries.get(&id) {
            let issued = entry.token.upgrade().ok_or(ContentError::ProviderDead)?;
            if !arc_data_ptr_eq(&issued, token) {
                return Err(ContentError::Operation(
                    "external provider token identity was reused".to_owned(),
                ));
            }
            return Ok(entry.binder.clone());
        }
        let binder = BnNativeExternalProviderToken::new_binder(
            ClientExternalTokenBinder,
            BinderFeatures::default(),
        );
        entries.insert(
            id,
            ClientExternalEntry {
                token: Arc::downgrade(token),
                binder: binder.clone(),
                handles: 0,
            },
        );
        Ok(binder)
    }

    fn retain_handle(&self, token: &Arc<dyn ExternalProviderToken>) -> Result<(), ContentError> {
        let mut entries = lock_unpoisoned(&self.entries);
        let entry = entries.get_mut(&token.binder_identity()).ok_or_else(|| {
            ContentError::Operation("external token disappeared during acquire".to_owned())
        })?;
        entry.handles = entry.handles.checked_add(1).ok_or_else(|| {
            ContentError::Operation("external token handle count overflow".to_owned())
        })?;
        Ok(())
    }

    fn release_handle(&self, token: &Arc<dyn ExternalProviderToken>) {
        let mut entries = lock_unpoisoned(&self.entries);
        if let Some(entry) = entries.get_mut(&token.binder_identity()) {
            entry.handles = entry.handles.saturating_sub(1);
        }
    }

    fn discard_if_unused(&self, _token: &Arc<dyn ExternalProviderToken>) {
        // Keep one Binder capability per live core token even with no active handles. Reusing the
        // exact Binder is what lets AMS reject a stale generation after a later reacquire. Dead
        // core tokens are pruned on the next registry operation.
    }
}

struct BinderExternalProviderToken {
    id: u64,
    binder: Mutex<SpIBinder>,
    alive: AtomicBool,
    death: Mutex<Option<DeathRecipient>>,
}

impl ExternalProviderToken for BinderExternalProviderToken {
    fn binder_identity(&self) -> u64 {
        self.id
    }

    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire) && lock_unpoisoned(&self.binder).is_binder_alive()
    }
}

impl Drop for BinderExternalProviderToken {
    fn drop(&mut self) {
        if let Some(mut death) = self
            .death
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            if self.alive.load(Ordering::Acquire) {
                let binder = self
                    .binder
                    .get_mut()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let _ = binder.unlink_to_death(&mut death);
            }
        }
    }
}

#[derive(Clone)]
struct ExternalHandleKey {
    authority: String,
    user_id: i32,
    generation: u64,
    owner: CapturedContentCallingIdentity,
}

struct ServerExternalEntry {
    binder: binder::WpIBinder,
    token: Arc<BinderExternalProviderToken>,
    handles: Vec<ExternalHandleKey>,
    last_generation: u64,
}

struct ServerExternalRegistryInner {
    authority: Weak<dyn ContentProviderLifecycleAuthority>,
    identity: BinderContentCallingIdentitySource,
    imports: Mutex<()>,
    entries: Mutex<BTreeMap<u64, ServerExternalEntry>>,
}

#[derive(Clone)]
struct ServerExternalRegistry {
    inner: Arc<ServerExternalRegistryInner>,
}

struct ExternalHandleInstallError {
    error: ContentError,
    rollback_new_handle: bool,
}

impl ServerExternalRegistry {
    fn new(
        authority: &Arc<dyn ContentProviderLifecycleAuthority>,
        identity: BinderContentCallingIdentitySource,
    ) -> Self {
        Self {
            inner: Arc::new(ServerExternalRegistryInner {
                authority: Arc::downgrade(authority),
                identity,
                imports: Mutex::new(()),
                entries: Mutex::new(BTreeMap::new()),
            }),
        }
    }

    fn import(
        &self,
        proxy: &Strong<dyn INativeExternalProviderToken>,
    ) -> Result<Arc<dyn ExternalProviderToken>, ContentError> {
        // Serialize check/link/publication for one caller Binder. The death callback never takes
        // this lock, so a synchronous DEAD_OBJECT callback can still remove the provisional entry.
        let _import = lock_unpoisoned(&self.inner.imports);
        let mut target = proxy.as_binder();
        {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            let existing = entries.iter().find_map(|(id, entry)| {
                entry
                    .binder
                    .promote()
                    .map_or(false, |binder| binder == target)
                    .then(|| (*id, entry.token.clone()))
            });
            if let Some((id, token)) = existing {
                if token.is_alive() {
                    return Ok(token);
                }
                entries.remove(&id);
                return Err(ContentError::ProviderDead);
            }
        }
        if !target.is_remote() {
            // A local token is valid in an in-process test/system composition, but linkToDeath is
            // intentionally unavailable. Its lifetime is still guarded by isBinderAlive.
            let token = Arc::new(BinderExternalProviderToken {
                id: next_adapter_id("external token")?,
                binder: Mutex::new(target.clone()),
                alive: AtomicBool::new(true),
                death: Mutex::new(None),
            });
            let mut weak_binder = target;
            lock_unpoisoned(&self.inner.entries).insert(
                token.id,
                ServerExternalEntry {
                    binder: weak_binder.downgrade(),
                    token: token.clone(),
                    handles: Vec::new(),
                    last_generation: 0,
                },
            );
            return Ok(token);
        }
        let token = Arc::new(BinderExternalProviderToken {
            id: next_adapter_id("external token")?,
            binder: Mutex::new(target.clone()),
            alive: AtomicBool::new(true),
            death: Mutex::new(None),
        });
        let mut weak_binder = target.clone();
        lock_unpoisoned(&self.inner.entries).insert(
            token.id,
            ServerExternalEntry {
                binder: weak_binder.downgrade(),
                token: token.clone(),
                handles: Vec::new(),
                last_generation: 0,
            },
        );
        let weak = Arc::downgrade(&self.inner);
        let id = token.id;
        let token_for_death = Arc::downgrade(&token);
        let mut recipient = DeathRecipient::new(move || {
            if let Some(token) = token_for_death.upgrade() {
                token.alive.store(false, Ordering::Release);
            }
            if let Some(inner) = weak.upgrade() {
                external_token_died(&inner, id);
            }
        });
        if let Err(status) = target.link_to_death(&mut recipient) {
            lock_unpoisoned(&self.inner.entries).remove(&token.id);
            return Err(if status == StatusCode::DEAD_OBJECT {
                ContentError::ProviderDead
            } else {
                ContentError::Operation(format!(
                    "linking external provider token death failed: {status:?}"
                ))
            });
        }
        *lock_unpoisoned(&token.death) = Some(recipient);
        if !token.is_alive() {
            external_token_died(&self.inner, token.id);
            return Err(ContentError::ProviderDead);
        }
        Ok(token)
    }

    fn add_handle(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
        owner: CapturedContentCallingIdentity,
    ) -> Result<(), ExternalHandleInstallError> {
        let mut entries = lock_unpoisoned(&self.inner.entries);
        let entry = entries.get_mut(&token.binder_identity()).ok_or_else(|| {
            ExternalHandleInstallError {
                error: ContentError::Operation(
                    "external token disappeared during acquire".to_owned(),
                ),
                rollback_new_handle: true,
            }
        })?;
        if !entry.token.is_alive() {
            return Err(ExternalHandleInstallError {
                error: ContentError::ProviderDead,
                rollback_new_handle: true,
            });
        }
        if generation == 0 || generation <= entry.last_generation {
            return Err(ExternalHandleInstallError {
                error: ContentError::Operation(
                    "external provider generation is zero, repeated, or stale".to_owned(),
                ),
                // The authority reused an already-issued generation. Removing by that generation
                // could delete the older valid acquisition, so fail without ambiguous rollback.
                rollback_new_handle: false,
            });
        }
        entry.last_generation = generation;
        entry.handles.push(ExternalHandleKey {
            authority: authority.to_owned(),
            user_id,
            generation,
            owner,
        });
        Ok(())
    }

    fn resolve(
        &self,
        proxy: &Strong<dyn INativeExternalProviderToken>,
    ) -> Result<Arc<dyn ExternalProviderToken>, ContentError> {
        let target = proxy.as_binder();
        lock_unpoisoned(&self.inner.entries)
            .values()
            .find(|entry| {
                entry
                    .binder
                    .promote()
                    .map_or(false, |binder| binder == target)
            })
            .map(|entry| entry.token.clone() as Arc<dyn ExternalProviderToken>)
            .ok_or_else(|| {
                ContentError::PermissionDenied(
                    "external token was not registered by this AMS Stub".to_owned(),
                )
            })
    }

    fn remove_handle(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
    ) {
        let mut entries = lock_unpoisoned(&self.inner.entries);
        if let Some(entry) = entries.get_mut(&token.binder_identity()) {
            entry.handles.retain(|handle| {
                handle.authority != authority
                    || handle.user_id != user_id
                    || handle.generation != generation
            });
        }
    }

    fn discard_if_empty(&self, token: &Arc<dyn ExternalProviderToken>) {
        let mut entries = lock_unpoisoned(&self.inner.entries);
        if entries
            .get(&token.binder_identity())
            .map_or(false, |entry| {
                entry.handles.is_empty() && entry.last_generation == 0
            })
        {
            entries.remove(&token.binder_identity());
        }
    }
}

fn external_token_died(inner: &Arc<ServerExternalRegistryInner>, id: u64) {
    let entry = lock_unpoisoned(&inner.entries).remove(&id);
    let Some(entry) = entry else {
        return;
    };
    let Some(authority) = inner.authority.upgrade() else {
        return;
    };
    let token: Arc<dyn ExternalProviderToken> = entry.token;
    for handle in entry.handles {
        let _caller = inner.identity.enter_captured(handle.owner);
        let _identity = BinderCallingIdentity::clear();
        if let Err(error) =
            authority.remove_external(&token, &handle.authority, handle.user_id, handle.generation)
        {
            log::error!("external provider caller-death cleanup failed: {error}");
        }
    }
}

fn reference_from_wire(reference: i32) -> Result<ProviderReference, ContentError> {
    match reference {
        REFERENCE_STABLE => Ok(ProviderReference::Stable),
        REFERENCE_UNSTABLE => Ok(ProviderReference::Unstable),
        _ => Err(ContentError::Operation(format!(
            "unknown provider reference kind {reference}"
        ))),
    }
}

fn reference_to_wire(reference: ProviderReference) -> i32 {
    match reference {
        ProviderReference::Stable => REFERENCE_STABLE,
        ProviderReference::Unstable => REFERENCE_UNSTABLE,
    }
}

fn remote_reference_from_wire(
    connections: &ClientConnectionRegistry,
    reference: WireProviderReference,
    requested_reference: ProviderReference,
    pending_holder: bool,
) -> Result<
    (
        Option<Arc<dyn ContentProviderConnection>>,
        Option<ProviderReference>,
        Option<u64>,
        bool,
    ),
    ContentError,
> {
    match reference {
        WireProviderReference::Counted(counted) => {
            let returned_reference = reference_from_wire(counted.r#referenceKind)?;
            if returned_reference != requested_reference {
                return Err(ContentError::Operation(
                    "AMS returned a different stable/unstable provider reference".to_owned(),
                ));
            }
            let generation = nonnegative_generation(counted.r#generation, "provider connection")?;
            if generation == 0 {
                return Err(ContentError::Operation(
                    "remote provider connection generation is zero".to_owned(),
                ));
            }
            let connection = counted.r#connection.ok_or_else(|| {
                ContentError::Operation(
                    "counted remote provider has a null AMS connection".to_owned(),
                )
            })?;
            Ok((
                Some(connections.import(connection, pending_holder)?),
                Some(returned_reference),
                Some(generation),
                false,
            ))
        }
        WireProviderReference::NoRelease(_) => Ok((None, None, None, true)),
    }
}

/// Client-side ContentProvider transactions carried by one owner Binder.
///
/// The standalone D05 lifecycle Binder and the embedded `activity` Binder both implement this
/// exact wire seam. Conversion, connection capabilities, external-token lifetime and provider
/// Binder import remain in [`ContentProviderLifecycleBinderClient`]; implementors only invoke the
/// already-declared owner transaction with the supplied generated carrier.
pub trait ContentProviderLifecycleClientTransactions: Send + Sync + 'static {
    #[cfg(target_os = "android")]
    fn get_mime_type_filter(&self, _uri: &Arc<crate::native_uri::Uri>,
        _user_id: i32, _callback: &SpIBinder) -> binder::Result<()> {
        Err(binder::StatusCode::UNKNOWN_TRANSACTION.into())
    }

    fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<NativeContentProviderAcquireResultWire>;

    fn adjust_provider_refs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool>;

    fn remove_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()>;

    fn unstable_provider_died(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()>;

    fn acquire_external_provider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<NativeAcquiredExternalProviderWire>>;

    fn remove_external_provider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool>;

    fn app_not_responding_via_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()>;
}

struct StandaloneContentProviderLifecycleTransactions {
    proxy: Strong<dyn INativeContentProviderLifecycle>,
}

impl ContentProviderLifecycleClientTransactions for StandaloneContentProviderLifecycleTransactions {
    fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<NativeContentProviderAcquireResultWire> {
        self.proxy.r#acquireProvider(
            calling_package,
            authority,
            user_id,
            reference_kind,
            ready_timeout_millis,
        )
    }

    fn adjust_provider_refs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        self.proxy
            .r#adjustProviderRefs(connection, stable_delta, unstable_delta)
    }

    fn remove_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        self.proxy.r#removeProvider(connection, stable)
    }

    fn unstable_provider_died(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.proxy.r#unstableProviderDied(connection)
    }

    fn acquire_external_provider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        self.proxy.r#acquireExternalProvider(
            authority,
            user_id,
            calling_tag,
            token,
            ready_timeout_millis,
        )
    }

    fn remove_external_provider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        self.proxy
            .r#removeExternalProvider(token, authority, user_id, generation)
    }

    fn app_not_responding_via_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.proxy.r#appNotRespondingViaProvider(connection)
    }
}

pub struct ContentProviderLifecycleBinderClient {
    transactions: Arc<dyn ContentProviderLifecycleClientTransactions>,
    providers: ContentProviderBinderAdapter,
    connections: ClientConnectionRegistry,
    external: ClientExternalRegistry,
}

impl ContentProviderLifecycleBinderClient {
    /// Typed ActivityThread-facing acquisition. Local is never coerced to a remote endpoint.
    pub fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
        ready_timeout_millis: u64,
    ) -> Result<ContentProviderAcquireResult, ContentError> {
        let timeout = i64::try_from(ready_timeout_millis).map_err(|_| {
            ContentError::Operation("provider ready timeout does not fit AIDL long".to_owned())
        })?;
        let result = self
            .transactions
            .acquire_provider(
                calling_package,
                authority,
                user_id,
                reference_to_wire(reference),
                timeout,
            )
            .map_err(|status| {
                if native_binder_death::is_remote_aidl_exception_status(&status) {
                    ContentError::Original(native_binder_death::failure::status_to_callback_failure(
                        native_binder_death::remote_exception::rethrow_from_system_server(status)))
                } else { content_error(status, Some((authority, user_id))) }
            })?;
        match result {
            WireAcquireResult::NotFound(_) => Ok(ContentProviderAcquireResult::NotFound),
            WireAcquireResult::Local(local) => {
                local_acquire_from_wire(local, authority).map(ContentProviderAcquireResult::Local)
            }
            WireAcquireResult::Remote(remote) => self.remote_acquire_from_wire(remote, reference),
        }
    }

    fn remote_acquire_from_wire(
        &self,
        remote: WireAcquiredProvider,
        requested_reference: ProviderReference,
    ) -> Result<ContentProviderAcquireResult, ContentError> {
        let rollback = match &remote.r#reference {
            WireProviderReference::Counted(counted) => counted.r#connection.clone(),
            WireProviderReference::NoRelease(_) => None,
        };
        let conversion = (|| {
            // Keep the original ready-holder endpoint import before a counted connection.
            // Pending holders have no endpoint and retain only their initial Binder lease.
            let endpoint = remote.r#provider
                .map(|provider| self.providers.import_provider(provider)).transpose()?;
            let (connection, reference, connection_generation, no_release_needed) =
                remote_reference_from_wire(
                    &self.connections,
                    remote.r#reference,
                    requested_reference,
                    endpoint.is_none(),
                )?;
            let Some(endpoint) = endpoint else {
                return Ok(ContentProviderAcquireResult::Pending(
                    PendingContentProviderAcquireResult {
                        authorities: remote.r#authorities, connection, no_release_needed,
                        reference, connection_generation,
                    }));
            };
            Ok(ContentProviderAcquireResult::Remote(
                RemoteContentProviderAcquireResult {
                    acquired: AcquiredProvider {
                        endpoint,
                        authorities: remote.r#authorities,
                        connection,
                        no_release_needed,
                    },
                    reference,
                    connection_generation,
                },
            ))
        })();
        if conversion.is_err() {
            if let Some(connection) = rollback {
                let _ = self.transactions.remove_provider(
                    &connection,
                    requested_reference == ProviderReference::Stable,
                );
            }
        }
        conversion
    }

    /// Converts the holder received by the original ApplicationThread callback. That callback
    /// carries a connection, not a new stable/unstable request; use the waiting request's kind.
    pub fn published_holder(&self, mut holder: WireAcquiredProvider,
        requested_reference: ProviderReference) -> Result<ContentProviderAcquireResult, ContentError> {
        if let WireProviderReference::Counted(counted) = &mut holder.r#reference {
            counted.r#referenceKind = reference_to_wire(requested_reference);
        }
        self.remote_acquire_from_wire(holder, requested_reference)
    }
}

impl ContentProviderLifecycleAuthority for ContentProviderLifecycleBinderClient {
    #[cfg(target_os = "android")]
    fn get_mime_type_filter(&self, uri: &Arc<crate::native_uri::Uri>, user_id: i32,
        timeout: std::time::Duration) -> Result<Option<Vec<u16>>, CallbackFailure> {
        struct ResultListener(std::sync::mpsc::SyncSender<Result<Option<Vec<u16>>, CallbackFailure>>);
        impl crate::native_remote_callback_client::OnResultListener for ResultListener {
            fn on_result(&self, result: Option<crate::native_bundle_object_client::Bundle>)
                -> Result<(), CallbackFailure> {
                let result = result.map_or(Ok(None), |bundle| bundle.get_string(Some("result")));
                // A result racing the deadline must not block the callback Binder thread.
                let _ = self.0.try_send(result);
                Ok(())
            }
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let callback = crate::native_remote_callback::new_original(Arc::new(ResultListener(sender)))
            .map_err(|status| native_binder_death::failure::status_to_callback_failure(status.into()))?;
        self.transactions.get_mime_type_filter(uri, user_id, &callback.as_binder())
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        receiver.recv_timeout(timeout).unwrap_or(Ok(None))
    }

    fn acquire(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredProvider>, ContentError> {
        match self.acquire_provider(
            calling_package,
            authority,
            user_id,
            reference,
            ready_timeout_millis,
        )? {
            ContentProviderAcquireResult::NotFound => Ok(None),
            ContentProviderAcquireResult::Remote(remote) => Ok(Some(remote.acquired)),
            ContentProviderAcquireResult::Pending(_) => Err(ContentError::Operation(
                "pending provider holder requires the original ActivityThread wait".to_owned())),
            ContentProviderAcquireResult::Local(_) => Err(ContentError::Operation(
                "local provider acquisition must be consumed by ActivityThread".to_owned(),
            )),
        }
    }

    fn adjust_refs(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> Result<bool, ContentError> {
        self.transactions
            .adjust_provider_refs(
                &self.connections.binder(connection)?,
                stable_delta,
                unstable_delta,
            )
            .map_err(|status| content_error(status, None))
    }

    fn remove(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable: bool,
    ) -> Result<(), ContentError> {
        let binder = self.connections.binder(connection)?;
        let result = self
            .transactions
            .remove_provider(&binder, stable)
            .map_err(|status| content_error(status, None));
        // D05 invokes removeProvider only for the final retained connection. Release the local
        // capability even when the remote process dies; there is no valid retry after its lease.
        self.connections.remove(connection);
        result
    }

    fn unstable_provider_died(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        let binder = self.connections.binder(connection)?;
        let result = self
            .transactions
            .unstable_provider_died(&binder)
            .map_err(|status| content_error(status, None));
        self.connections.remove(connection);
        result
    }

    fn acquire_external(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Arc<dyn ExternalProviderToken>,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredExternalProvider>, ContentError> {
        let timeout = i64::try_from(ready_timeout_millis).map_err(|_| {
            ContentError::Operation("external provider timeout does not fit AIDL long".to_owned())
        })?;
        let token_binder = self.external.binder(token, true)?;
        let acquired = match self.transactions.acquire_external_provider(
            authority,
            user_id,
            calling_tag,
            &token_binder,
            timeout,
        ) {
            Ok(Some(acquired)) => acquired,
            Ok(None) => {
                self.external.discard_if_unused(token);
                return Ok(None);
            }
            Err(status) => {
                self.external.discard_if_unused(token);
                return Err(content_error(status, Some((authority, user_id))));
            }
        };
        let generation = nonnegative_generation(acquired.r#generation, "external provider");
        let conversion = (|| {
            let returned_token = acquired.r#token.as_ref().ok_or_else(|| {
                ContentError::Operation("external provider result has a null token".to_owned())
            })?;
            if returned_token.as_binder() != token_binder.as_binder() {
                return Err(ContentError::Operation(
                    "AMS returned a different external provider token".to_owned(),
                ));
            }
            let provider = acquired.r#provider.as_ref().ok_or_else(|| {
                ContentError::Operation("external provider result has a null endpoint".to_owned())
            })?;
            Ok(AcquiredExternalProvider {
                endpoint: self.providers.import_provider(provider.clone())?,
                authorities: acquired.r#authorities.clone(),
                token: Arc::clone(token),
                requested_authority: acquired.r#requestedAuthority.clone(),
                user_id: acquired.r#userId,
                calling_tag: acquired.r#callingTag.clone(),
                owner_pid: acquired.r#ownerPid,
                owner_uid: u32::try_from(acquired.r#ownerUid).map_err(|_| {
                    ContentError::Operation("external provider owner UID is negative".to_owned())
                })?,
                generation: generation.clone()?,
            })
        })();
        let result = match conversion {
            Ok(result) => result,
            Err(error) => {
                if let Ok(generation) = generation {
                    let _ = self.transactions.remove_external_provider(
                        &token_binder,
                        &acquired.r#requestedAuthority,
                        acquired.r#userId,
                        wire_generation(generation, "external provider")?,
                    );
                }
                self.external.discard_if_unused(token);
                return Err(error);
            }
        };
        if let Err(error) = self.external.retain_handle(token) {
            let _ = self.transactions.remove_external_provider(
                &token_binder,
                &result.requested_authority,
                result.user_id,
                wire_generation(result.generation, "external provider")?,
            );
            self.external.discard_if_unused(token);
            return Err(error);
        }
        Ok(Some(result))
    }

    fn remove_external(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
    ) -> Result<bool, ContentError> {
        let token_binder = self.external.binder(token, false)?;
        let generation = wire_generation(generation, "external provider")?;
        let result = self
            .transactions
            .remove_external_provider(&token_binder, authority, user_id, generation)
            .map_err(|status| content_error(status, Some((authority, user_id))));
        self.external.release_handle(token);
        result
    }

    fn app_not_responding_via_provider(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        self.transactions
            .app_not_responding_via_provider(&self.connections.binder(connection)?)
            .map_err(|status| content_error(status, None))
    }
}

pub fn connect_content_provider_lifecycle(
    proxy: Strong<dyn INativeContentProviderLifecycle>,
    providers: ContentProviderBinderAdapter,
) -> Arc<dyn ContentProviderLifecycleAuthority> {
    connect_content_provider_lifecycle_client(proxy, providers)
}

pub fn connect_content_provider_lifecycle_client(
    proxy: Strong<dyn INativeContentProviderLifecycle>,
    providers: ContentProviderBinderAdapter,
) -> Arc<ContentProviderLifecycleBinderClient> {
    connect_content_provider_lifecycle_transactions(
        Arc::new(StandaloneContentProviderLifecycleTransactions { proxy }),
        providers,
    )
}

/// Connects the shared client conversion/lifetime runtime to transactions embedded in an owner
/// Binder, such as the already-attached `activity` extension.
pub fn connect_content_provider_lifecycle_transactions(
    transactions: Arc<dyn ContentProviderLifecycleClientTransactions>,
    providers: ContentProviderBinderAdapter,
) -> Arc<ContentProviderLifecycleBinderClient> {
    Arc::new(ContentProviderLifecycleBinderClient {
        transactions,
        providers,
        connections: ClientConnectionRegistry::default(),
        external: ClientExternalRegistry::default(),
    })
}

struct NativeContentProviderLifecycleBinder {
    authority: Arc<dyn ContentProviderLifecycleAuthority>,
    acquire_authority: Arc<dyn ContentProviderAcquireAuthority>,
    providers: ContentProviderBinderAdapter,
    identity: BinderContentCallingIdentitySource,
    connections: ContentProviderConnectionBinderAdapter,
    external: ServerExternalRegistry,
}

impl NativeContentProviderLifecycleBinder {
    fn transaction<R>(
        &self,
        operation: impl FnOnce() -> Result<R, ContentError>,
    ) -> binder::Result<R> {
        let transaction = BinderTransactionContext::capture();
        let _transaction = self.identity.bind_transaction(transaction);
        operation().map_err(content_status)
    }
}

impl ContentProviderConnectionBinderAdapter {
    fn export(&self, connection: Arc<dyn ContentProviderConnection>)
        -> Strong<dyn INativeContentProviderConnection> { self.registry.export(connection) }

    fn resolve(&self, connection: &Strong<dyn INativeContentProviderConnection>)
        -> Result<Arc<dyn ContentProviderConnection>, ContentError> { self.registry.resolve(connection) }

    fn remove(&self, connection: &Strong<dyn INativeContentProviderConnection>) {
        self.registry.remove(connection);
    }

    pub fn remote_acquired_to_wire(
        &self,
        providers: &ContentProviderBinderAdapter,
        remote: RemoteContentProviderAcquireResult,
        requested_reference: ProviderReference,
    ) -> Result<WireAcquiredProvider, ContentError> {
        let acquired = remote.acquired;
        let provider = providers.original_provider(&acquired.endpoint)?;
        let mut holder = self.pending_to_wire(PendingContentProviderAcquireResult {
            authorities: acquired.authorities, connection: acquired.connection,
            no_release_needed: acquired.no_release_needed, reference: remote.reference,
            connection_generation: remote.connection_generation,
        }, requested_reference)?;
        holder.r#provider = Some(provider);
        Ok(holder)
    }

    fn pending_to_wire(&self, pending: PendingContentProviderAcquireResult,
        requested_reference: ProviderReference) -> Result<WireAcquiredProvider, ContentError> {
        let reference = if pending.no_release_needed {
            if pending.connection.is_some()
                || pending.reference.is_some()
                || pending.connection_generation.is_some()
            {
                return Err(ContentError::Operation(
                    "no-release remote provider carries counted reference state".to_owned(),
                ));
            }
            WireProviderReference::NoRelease(WireNoReleaseReference::default())
        } else {
            let connection = pending.connection.ok_or_else(|| {
                ContentError::Operation(
                    "reference-counted provider has a null AMS connection".to_owned(),
                )
            })?;
            let reference = pending.reference.ok_or_else(|| {
                ContentError::Operation(
                    "reference-counted provider has no stable/unstable kind".to_owned(),
                )
            })?;
            if reference != requested_reference {
                return Err(ContentError::Operation(
                    "AMS returned a different stable/unstable provider reference".to_owned(),
                ));
            }
            let generation = pending.connection_generation.ok_or_else(|| {
                ContentError::Operation(
                    "reference-counted provider has no connection generation".to_owned(),
                )
            })?;
            if generation == 0 || generation != connection.binder_identity() {
                return Err(ContentError::Operation(
                    "provider connection generation does not match AMS connection identity"
                        .to_owned(),
                ));
            }
            WireProviderReference::Counted(WireCountedReference {
                r#connection: Some(self.export(connection)),
                r#generation: wire_generation(generation, "provider connection")?,
                r#referenceKind: reference_to_wire(reference),
            })
        };
        Ok(WireAcquiredProvider {
            r#provider: None,
            r#authorities: pending.authorities,
            r#reference,
        })
    }

    /// A failed publish is the original newHolder(null, false), with the same no-release fact
    /// but no connection or provider. It must never acquire a replacement counted reference.
    pub fn unpublished_holder(authorities: Vec<String>, no_release_needed: bool)
        -> WireAcquiredProvider {
        WireAcquiredProvider { r#provider: None, r#authorities,
            r#reference: if no_release_needed {
                WireProviderReference::NoRelease(WireNoReleaseReference::default())
            } else {
                WireProviderReference::Counted(WireCountedReference {
                    r#connection: None, r#generation: 0, r#referenceKind: REFERENCE_STABLE,
                })
            } }
    }
}

impl NativeContentProviderLifecycleBinder {
    fn external_to_wire(
        &self,
        acquired: AcquiredExternalProvider,
        token: &Strong<dyn INativeExternalProviderToken>,
        caller: CapturedContentCallingIdentity,
    ) -> Result<WireAcquiredExternalProvider, ContentError> {
        if acquired.owner_pid != caller.pid || acquired.owner_uid != caller.uid {
            return Err(ContentError::Operation(
                "AMS external provider owner does not match captured Binder caller".to_owned(),
            ));
        }
        let provider = self.providers.original_provider(&acquired.endpoint)?;
        let owner_uid = i32::try_from(acquired.owner_uid).map_err(|_| {
            ContentError::Operation("external provider owner UID does not fit int".to_owned())
        })?;
        Ok(WireAcquiredExternalProvider {
            r#provider: Some(provider),
            r#token: Some(token.clone()),
            r#authorities: acquired.authorities,
            r#requestedAuthority: acquired.requested_authority,
            r#userId: acquired.user_id,
            r#callingTag: acquired.calling_tag,
            r#ownerPid: acquired.owner_pid,
            r#ownerUid: owner_uid,
            r#generation: wire_generation(acquired.generation, "external provider")?,
        })
    }
}

impl Interface for NativeContentProviderLifecycleBinder {}

impl NativeContentProviderLifecycleBinder {
    fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<WireAcquireResult> {
        let reference = reference_from_wire(reference_kind).map_err(content_status)?;
        let timeout = nonnegative_generation(ready_timeout_millis, "provider timeout")
            .map_err(content_status)?;
        let transaction = BinderTransactionContext::capture();
        let transaction = self.identity.bind_transaction(transaction);
        let calling_uid = transaction.caller.uid;
        let acquired = self
            .acquire_authority
            .acquire_provider(calling_package, authority, user_id, reference, timeout)
            .map_err(content_status)?;
        match acquired {
            ContentProviderAcquireResult::NotFound => {
                Ok(WireAcquireResult::NotFound(WireProviderNotFound::default()))
            }
            ContentProviderAcquireResult::Local(local) => {
                if local.info.uid != calling_uid {
                    return Err(content_status(ContentError::Operation(
                        "AMS local provider UID does not match captured Binder caller".to_owned(),
                    )));
                }
                local_acquire_to_wire(local)
                    .map(WireAcquireResult::Local)
                    .map_err(content_status)
            }
            ContentProviderAcquireResult::Remote(remote) => {
                let rollback = remote.acquired.connection.clone();
                match self.connections.remote_acquired_to_wire(&self.providers, remote, reference) {
                    Ok(wire) => Ok(WireAcquireResult::Remote(wire)),
                    Err(error) => {
                        if let Some(connection) = rollback {
                            let _ = self
                                .authority
                                .remove(&connection, reference == ProviderReference::Stable);
                        }
                        Err(content_status(error))
                    }
                }
            }
            ContentProviderAcquireResult::Pending(pending) => {
                let rollback = pending.connection.clone();
                match self.connections.pending_to_wire(pending, reference) {
                    Ok(wire) => Ok(WireAcquireResult::Remote(wire)),
                    Err(error) => {
                        if let Some(connection) = rollback {
                            let _ = self.authority.remove(&connection,
                                reference == ProviderReference::Stable);
                        }
                        Err(content_status(error))
                    }
                }
            }
        }
    }

    fn adjust_provider_refs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        let connection = self
            .connections
            .resolve(connection)
            .map_err(content_status)?;
        self.transaction(|| {
            self.authority
                .adjust_refs(&connection, stable_delta, unstable_delta)
        })
    }

    fn remove_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        let resolved = self
            .connections
            .resolve(connection)
            .map_err(content_status)?;
        let result = self.transaction(|| self.authority.remove(&resolved, stable));
        self.connections.remove(connection);
        result
    }

    fn unstable_provider_died(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        let resolved = self
            .connections
            .resolve(connection)
            .map_err(content_status)?;
        let result = self.transaction(|| self.authority.unstable_provider_died(&resolved));
        self.connections.remove(connection);
        result
    }

    fn acquire_external_provider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<WireAcquiredExternalProvider>> {
        let timeout = nonnegative_generation(ready_timeout_millis, "external provider timeout")
            .map_err(content_status)?;
        let transaction = BinderTransactionContext::capture();
        let caller = CapturedContentCallingIdentity {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
        };
        let external = self.external.import(token).map_err(content_status)?;
        let _transaction = self.identity.bind_transaction(transaction);
        let acquired = match self.authority.acquire_external(
            authority,
            user_id,
            calling_tag,
            &external,
            timeout,
        ) {
            Ok(acquired) => acquired,
            Err(error) => {
                self.external.discard_if_empty(&external);
                return Err(content_status(error));
            }
        };
        let Some(acquired) = acquired else {
            self.external.discard_if_empty(&external);
            return Ok(None);
        };
        let handle = ExternalHandleKey {
            authority: acquired.requested_authority.clone(),
            user_id: acquired.user_id,
            generation: acquired.generation,
            owner: caller,
        };
        let returned_authorities_are_valid = !acquired.authorities.is_empty()
            && acquired
                .authorities
                .iter()
                .all(|candidate| !candidate.is_empty())
            && acquired
                .authorities
                .iter()
                .enumerate()
                .all(|(index, candidate)| !acquired.authorities[index + 1..].contains(candidate))
            && acquired
                .authorities
                .iter()
                .any(|candidate| candidate == authority);
        if !arc_data_ptr_eq(&acquired.token, &external)
            || acquired.requested_authority != authority
            || acquired.user_id != user_id
            || acquired.calling_tag != calling_tag
            || acquired.generation == 0
            || !returned_authorities_are_valid
        {
            let _ = self.authority.remove_external(
                &external,
                &handle.authority,
                handle.user_id,
                handle.generation,
            );
            self.external.discard_if_empty(&external);
            return Err(content_status(ContentError::Operation(
                "AMS returned an inconsistent external provider handle".to_owned(),
            )));
        }
        if !external.is_alive() {
            let _ = self.authority.remove_external(
                &external,
                &handle.authority,
                handle.user_id,
                handle.generation,
            );
            self.external.discard_if_empty(&external);
            return Err(content_status(ContentError::ProviderDead));
        }
        let wire = match self.external_to_wire(acquired, token, caller) {
            Ok(wire) => wire,
            Err(error) => {
                let _ = self.authority.remove_external(
                    &external,
                    &handle.authority,
                    handle.user_id,
                    handle.generation,
                );
                self.external.discard_if_empty(&external);
                return Err(content_status(error));
            }
        };
        if let Err(install) = self.external.add_handle(
            &external,
            &handle.authority,
            handle.user_id,
            handle.generation,
            handle.owner,
        ) {
            if install.rollback_new_handle {
                let _ = self.authority.remove_external(
                    &external,
                    &handle.authority,
                    handle.user_id,
                    handle.generation,
                );
            }
            self.external.discard_if_empty(&external);
            return Err(content_status(install.error));
        }
        Ok(Some(wire))
    }

    fn remove_external_provider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        let generation =
            nonnegative_generation(generation, "external provider").map_err(content_status)?;
        let external = self.external.resolve(token).map_err(content_status)?;
        let result = self.transaction(|| {
            self.authority
                .remove_external(&external, authority, user_id, generation)
        });
        if result.is_ok() {
            self.external
                .remove_handle(&external, authority, user_id, generation);
        }
        result
    }

    fn app_not_responding_via_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        let connection = self
            .connections
            .resolve(connection)
            .map_err(content_status)?;
        self.transaction(|| self.authority.app_not_responding_via_provider(&connection))
    }
}

impl INativeContentProviderLifecycle for NativeContentProviderLifecycleBinder {
    fn r#acquireProvider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<WireAcquireResult> {
        self.acquire_provider(
            calling_package,
            authority,
            user_id,
            reference_kind,
            ready_timeout_millis,
        )
    }

    fn r#adjustProviderRefs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        self.adjust_provider_refs(connection, stable_delta, unstable_delta)
    }

    fn r#removeProvider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        self.remove_provider(connection, stable)
    }

    fn r#unstableProviderDied(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.unstable_provider_died(connection)
    }

    fn r#acquireExternalProvider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<WireAcquiredExternalProvider>> {
        self.acquire_external_provider(authority, user_id, calling_tag, token, ready_timeout_millis)
    }

    fn r#removeExternalProvider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        self.remove_external_provider(token, authority, user_id, generation)
    }

    fn r#appNotRespondingViaProvider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.app_not_responding_via_provider(connection)
    }
}

pub fn export_content_provider_lifecycle(
    authority: Arc<dyn ContentProviderLifecycleAuthority>,
    acquire_authority: Arc<dyn ContentProviderAcquireAuthority>,
    providers: ContentProviderBinderAdapter,
    connections: ContentProviderConnectionBinderAdapter,
    identity: BinderContentCallingIdentitySource,
) -> Strong<dyn INativeContentProviderLifecycle> {
    BnNativeContentProviderLifecycle::new_binder(
        new_content_provider_lifecycle_dispatch(authority, acquire_authority, providers,
            connections, identity),
        BinderFeatures::default(),
    )
}

fn new_content_provider_lifecycle_dispatch(
    authority: Arc<dyn ContentProviderLifecycleAuthority>,
    acquire_authority: Arc<dyn ContentProviderAcquireAuthority>,
    providers: ContentProviderBinderAdapter,
    connections: ContentProviderConnectionBinderAdapter,
    identity: BinderContentCallingIdentitySource,
) -> NativeContentProviderLifecycleBinder {
    let external = ServerExternalRegistry::new(&authority, identity.clone());
    NativeContentProviderLifecycleBinder {
        authority,
        acquire_authority,
        providers,
        identity,
        connections,
        external,
    }
}

/// Client-side ordered publication transaction carried by one owner Binder.
pub trait ContentProviderPublicationClientTransactions: Send + Sync + 'static {
    fn publish_content_providers(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<NativePublishedContentProviderWire>]>,
    ) -> binder::Result<()>;
}

struct StandaloneContentProviderPublicationTransactions {
    proxy: Strong<dyn INativeContentProviderPublication>,
}

impl ContentProviderPublicationClientTransactions
    for StandaloneContentProviderPublicationTransactions
{
    fn publish_content_providers(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<NativePublishedContentProviderWire>]>,
    ) -> binder::Result<()> {
        self.proxy.r#publishContentProviders(
            caller,
            process_generation,
            package_generation,
            providers,
        )
    }
}

pub struct ContentProviderPublicationBinderClient {
    transactions: Arc<dyn ContentProviderPublicationClientTransactions>,
}

impl ContentProviderPublicationBinderClient {
    /// Publishes one ordered ActivityThread install batch. Every entry carries the exact provider
    /// Binder installed in the app process; conversion completes before the Binder transaction.
    pub fn publish_content_providers(
        &self,
        caller: &SpIBinder,
        process_generation: u64,
        package_generation: u64,
        providers: &[PublishedContentProviderBinder],
    ) -> Result<(), ContentError> {
        if process_generation == 0 && (package_generation == 0
            || providers
                .iter()
                .any(|provider| provider.info.package_generation != package_generation))
        {
            return Err(ContentError::Operation(
                "publication batch has a zero or inconsistent Package snapshot generation"
                    .to_owned(),
            ));
        }
        let mut wire = Vec::with_capacity(providers.len());
        for provider in providers {
            wire.push(Some(WirePublishedProvider {
                r#info: Some(publication_info_to_wire(&provider.info)?),
                r#provider: Some(provider.provider.clone()),
            }));
        }
        #[cfg(target_os = "android")]
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publication.client.wire_ready process_gen={} package_gen={} count={}",
                    process_generation, package_generation, wire.len()));
        }
        let result = self.transactions
            .publish_content_providers(
                caller,
                wire_generation(process_generation, "provider process")?,
                wire_generation(package_generation, "provider package")?,
                Some(wire.as_slice()),
            )
            .map_err(|status| content_error(status, None));
        #[cfg(target_os = "android")]
        if result.is_err() || crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publication.client.return process_gen={} package_gen={} ok={}",
                    process_generation, package_generation, result.is_ok()));
        }
        result
    }
}

pub fn connect_content_provider_publication(
    proxy: Strong<dyn INativeContentProviderPublication>,
) -> ContentProviderPublicationBinderClient {
    connect_content_provider_publication_transactions(Arc::new(
        StandaloneContentProviderPublicationTransactions { proxy },
    ))
}

/// Connects ordered publication conversion to the same embedded owner Binder used for lifecycle
/// calls. This function creates no Binder object or registry.
pub fn connect_content_provider_publication_transactions(
    transactions: Arc<dyn ContentProviderPublicationClientTransactions>,
) -> ContentProviderPublicationBinderClient {
    ContentProviderPublicationBinderClient { transactions }
}

struct PublicationProcessEntry {
    registration_id: u64,
    binder: binder::WpIBinder,
    token: Weak<dyn ContentProviderProcessToken>,
    process_generation: u64,
    pid: i32,
    uid: u32,
}

#[derive(Default)]
struct PublicationProcessRegistryInner {
    entries: Mutex<BTreeMap<u64, PublicationProcessEntry>>,
}

#[derive(Clone, Default)]
pub struct ContentProviderPublicationProcessRegistry {
    inner: Arc<PublicationProcessRegistryInner>,
}

pub struct ContentProviderPublicationProcessRegistration {
    inner: Weak<PublicationProcessRegistryInner>,
    registration_id: u64,
    binder: SpIBinder,
    recipient: Option<DeathRecipient>,
    dead: Arc<AtomicBool>,
}

impl Drop for ContentProviderPublicationProcessRegistration {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            lock_unpoisoned(&inner.entries)
                .retain(|_, entry| entry.registration_id != self.registration_id);
        }
        if self.dead.load(Ordering::Acquire) {
            self.recipient.take();
        } else if let Some(mut recipient) = self.recipient.take() {
            let _ = self.binder.unlink_to_death(&mut recipient);
        }
    }
}

impl ContentProviderPublicationProcessRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers AMS's existing ProcessRecord/ApplicationThread association. The returned guard is
    /// owned by that ProcessRecord generation; dropping it or app-thread Binder death invalidates
    /// publication without changing AMS process state.
    pub fn register(
        &self,
        application_thread: &SpIBinder,
        token: Arc<dyn ContentProviderProcessToken>,
        process_generation: u64,
        pid: i32,
        uid: u32,
    ) -> Result<ContentProviderPublicationProcessRegistration, ContentError> {
        if token.binder_identity() == 0 || pid <= 0 {
            return Err(ContentError::Operation(
                "invalid content provider publication process registration".to_owned(),
            ));
        }
        let registration_id = next_adapter_id("provider publication process")?;
        let mut binder = application_thread.clone();
        if !binder.is_binder_alive() {
            return Err(ContentError::ProviderDead);
        }
        {
            let mut entries = lock_unpoisoned(&self.inner.entries);
            entries.retain(|_, entry| {
                entry.token.strong_count() != 0
                    && entry
                        .binder
                        .promote()
                        .map_or(false, |binder| binder.is_binder_alive())
            });
            if entries.values().any(|entry| {
                entry
                    .binder
                    .promote()
                    .map_or(false, |existing| existing == binder)
            }) {
                return Err(ContentError::Operation(
                    "application thread already has a publication generation".to_owned(),
                ));
            }
            entries.insert(
                registration_id,
                PublicationProcessEntry {
                    registration_id,
                    binder: binder.downgrade(),
                    token: Arc::downgrade(&token),
                    process_generation,
                    pid,
                    uid,
                },
            );
        }

        let dead = Arc::new(AtomicBool::new(false));
        let recipient = if binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let dead_for_callback = Arc::clone(&dead);
            let mut recipient = DeathRecipient::new(move || {
                dead_for_callback.store(true, Ordering::Release);
                if let Some(inner) = weak.upgrade() {
                    lock_unpoisoned(&inner.entries)
                        .retain(|_, entry| entry.registration_id != registration_id);
                }
            });
            if let Err(status) = binder.link_to_death(&mut recipient) {
                lock_unpoisoned(&self.inner.entries)
                    .retain(|_, entry| entry.registration_id != registration_id);
                return Err(if status == StatusCode::DEAD_OBJECT {
                    ContentError::ProviderDead
                } else {
                    ContentError::Operation(format!(
                        "linking application-thread publication death failed: {status:?}"
                    ))
                });
            }
            if dead.load(Ordering::Acquire) || !binder.is_binder_alive() {
                let _ = binder.unlink_to_death(&mut recipient);
                lock_unpoisoned(&self.inner.entries)
                    .retain(|_, entry| entry.registration_id != registration_id);
                return Err(ContentError::ProviderDead);
            }
            Some(recipient)
        } else {
            None
        };
        Ok(ContentProviderPublicationProcessRegistration {
            inner: Arc::downgrade(&self.inner),
            registration_id,
            binder,
            recipient,
            dead,
        })
    }

    fn resolve(
        &self,
        application_thread: &SpIBinder,
        process_generation: u64,
        caller: CapturedContentCallingIdentity,
    ) -> Result<Arc<dyn ContentProviderProcessToken>, ContentError> {
        let target = application_thread;
        let entries = lock_unpoisoned(&self.inner.entries);
        let entry = entries
            .values()
            .find(|entry| {
                entry
                    .binder
                    .promote()
                    .map_or(false, |existing| &existing == target)
            })
            .ok_or_else(|| {
                ContentError::PermissionDenied(
                    "unknown application-thread publication token".to_owned(),
                )
            })?;
        if entry.process_generation != process_generation
            || entry.pid != caller.pid
            || entry.uid != caller.uid
        {
            return Err(ContentError::PermissionDenied(
                "publication process generation or Binder caller does not match".to_owned(),
            ));
        }
        if !target.is_binder_alive() {
            return Err(ContentError::ProviderDead);
        }
        entry.token.upgrade().ok_or(ContentError::ProviderDead)
    }
}

struct NativeContentProviderPublicationBinder {
    authority: Arc<dyn ContentProviderPublicationAuthority>,
    facts: Arc<dyn ContentProviderPublicationFactsAuthority>,
    providers: ContentProviderBinderAdapter,
    processes: ContentProviderPublicationProcessRegistry,
    identity: BinderContentCallingIdentitySource,
}

impl Interface for NativeContentProviderPublicationBinder {}

impl NativeContentProviderPublicationBinder {
    fn publish_content_providers(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<WirePublishedProvider>]>,
    ) -> binder::Result<()> {
        // API-34 ContentProviderHelper returns before caller validation for a null list.
        let Some(providers) = providers else {
            return Ok(());
        };
        let process_generation = nonnegative_generation(process_generation, "provider process")
            .map_err(content_status)?;
        let package_generation = nonnegative_generation(package_generation, "provider package")
            .map_err(content_status)?;
        let transaction = BinderTransactionContext::capture();
        let captured = CapturedContentCallingIdentity {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
        };
        #[cfg(target_os = "android")]
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publication.server.enter caller_pid={} caller_uid={} process_gen={} package_gen={} count={}",
                    captured.pid, captured.uid, process_generation, package_generation, providers.len()));
        }
        let process = self
            .processes
            .resolve(caller, process_generation, captured)
            .map_err(content_status)?;
        let _transaction = self.identity.bind_transaction(transaction);
        let mut seen = BTreeSet::new();
        let mut infos = Vec::with_capacity(providers.len());
        let mut provider_binders = Vec::with_capacity(providers.len());
        for provider in providers {
            // API-34 skips null holders, null ProviderInfo and null provider Binders while
            // preserving the order of all remaining entries.
            let Some(provider) = provider.as_ref() else {
                continue;
            };
            let (Some(info), Some(provider_binder)) =
                (provider.r#info.as_ref(), provider.r#provider.as_ref())
            else {
                continue;
            };
            let info = publication_info_from_wire(info).map_err(content_status)?;
            // startSeq zero is the existing installed system-process protocol.
            // Ordinary publishContentProviders uses src.info.name, not its UID,
            // to select the caller's already-installed ProviderRecord.
            if process_generation == 0 && info.uid != captured.uid {
                return Err(content_status(ContentError::PermissionDenied(
                    "published ProviderInfo UID does not match Binder caller".to_owned(),
                )));
            }
            let component = (
                info.package_name.clone(),
                info.class_name.clone(),
                info.user_id,
            );
            if process_generation == 0 && !seen.insert(component) {
                return Err(content_status(ContentError::Operation(
                    "duplicate provider in one publication batch".to_owned(),
                )));
            }
            infos.push(info);
            provider_binders.push(provider_binder.clone());
        }
        if process_generation == 0 {
            validate_publication_batch_package_generation(package_generation, &infos)
                .map_err(content_status)?;
        }
        #[cfg(target_os = "android")]
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publication.server.facts_enter caller_pid={} caller_uid={} process_gen={} package_gen={} count={}",
                    captured.pid, captured.uid, process_generation, package_generation, infos.len()));
        }
        self.facts
            .validate_batch_for_publication(
                &process,
                process_generation,
                package_generation,
                &infos,
            )
            .map_err(content_status)?;
        #[cfg(target_os = "android")]
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publication.server.facts_return caller_pid={} caller_uid={} process_gen={} package_gen={} count={}",
                    captured.pid, captured.uid, process_generation, package_generation, infos.len()));
        }
        let mut converted = Vec::with_capacity(infos.len());
        for (info, provider_binder) in infos.into_iter().zip(provider_binders) {
            let endpoint = self
                .providers
                .import_provider(provider_binder)
                .map_err(content_status)?;
            if process_generation == 0 && !endpoint.is_alive() {
                return Err(content_status(ContentError::ProviderDead));
            }
            converted.push(PublishedContentProvider {
                spec: info.launch_spec(),
                endpoint,
                source_usage_package: info.package_name,
                source_usage_authority: info.declared_raw_authority,
            });
        }
        self.authority
            .publish_from_process(&process, converted)
            .map_err(content_status)
    }
}

impl INativeContentProviderPublication for NativeContentProviderPublicationBinder {
    fn r#publishContentProviders(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<WirePublishedProvider>]>,
    ) -> binder::Result<()> {
        self.publish_content_providers(caller, process_generation, package_generation, providers)
    }
}

pub fn export_content_provider_publication(
    authority: Arc<dyn ContentProviderPublicationAuthority>,
    facts: Arc<dyn ContentProviderPublicationFactsAuthority>,
    providers: ContentProviderBinderAdapter,
    processes: ContentProviderPublicationProcessRegistry,
    identity: BinderContentCallingIdentitySource,
) -> Strong<dyn INativeContentProviderPublication> {
    BnNativeContentProviderPublication::new_binder(
        new_content_provider_publication_dispatch(authority, facts, providers, processes, identity),
        BinderFeatures::default(),
    )
}

fn new_content_provider_publication_dispatch(
    authority: Arc<dyn ContentProviderPublicationAuthority>,
    facts: Arc<dyn ContentProviderPublicationFactsAuthority>,
    providers: ContentProviderBinderAdapter,
    processes: ContentProviderPublicationProcessRegistry,
    identity: BinderContentCallingIdentitySource,
) -> NativeContentProviderPublicationBinder {
    NativeContentProviderPublicationBinder {
        authority,
        facts,
        providers,
        processes,
        identity,
    }
}

/// Direct ContentProvider transaction dispatch for the existing ActivityManager Binder Stub.
///
/// This is the non-Binder-object form of the standalone lifecycle/publication Stubs above. Every
/// method must be invoked directly from its `INativeActivityManager` transaction implementation:
/// it captures the live libbinder caller itself, installs the same transaction-scoped D05 caller
/// capability, then clears/restores Binder identity in the same order as the standalone Stub.
/// The facade accepts no PID/UID and cannot be split into independently copied registries.
pub struct EmbeddedContentProviderDispatch {
    lifecycle: NativeContentProviderLifecycleBinder,
    publication: NativeContentProviderPublicationBinder,
}

impl EmbeddedContentProviderDispatch {
    // Keep the original authority, Binder identity and shared registry inputs explicit.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        lifecycle_authority: Arc<dyn ContentProviderLifecycleAuthority>,
        acquire_authority: Arc<dyn ContentProviderAcquireAuthority>,
        publication_authority: Arc<dyn ContentProviderPublicationAuthority>,
        publication_facts: Arc<dyn ContentProviderPublicationFactsAuthority>,
        providers: ContentProviderBinderAdapter,
        connections: ContentProviderConnectionBinderAdapter,
        publication_processes: ContentProviderPublicationProcessRegistry,
        identity: BinderContentCallingIdentitySource,
    ) -> Self {
        // ContentProviderBinderAdapter::clone only clones its Arc handle. Lifecycle acquisition
        // and publication therefore resolve against one Provider Binder identity registry.
        let lifecycle = new_content_provider_lifecycle_dispatch(
            lifecycle_authority,
            acquire_authority,
            providers.clone(),
            connections,
            identity.clone(),
        );
        let publication = new_content_provider_publication_dispatch(
            publication_authority,
            publication_facts,
            providers,
            publication_processes,
            identity,
        );
        Self {
            lifecycle,
            publication,
        }
    }

    pub fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<NativeContentProviderAcquireResultWire> {
        self.lifecycle.acquire_provider(
            calling_package,
            authority,
            user_id,
            reference_kind,
            ready_timeout_millis,
        )
    }

    pub fn adjust_provider_refs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        self.lifecycle
            .adjust_provider_refs(connection, stable_delta, unstable_delta)
    }

    pub fn remove_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        self.lifecycle.remove_provider(connection, stable)
    }

    pub fn unstable_provider_died(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.lifecycle.unstable_provider_died(connection)
    }

    pub fn acquire_external_provider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        self.lifecycle.acquire_external_provider(
            authority,
            user_id,
            calling_tag,
            token,
            ready_timeout_millis,
        )
    }

    pub fn remove_external_provider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        self.lifecycle
            .remove_external_provider(token, authority, user_id, generation)
    }

    pub fn app_not_responding_via_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.lifecycle.app_not_responding_via_provider(connection)
    }

    pub fn publish_content_providers(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<NativePublishedContentProviderWire>]>,
    ) -> binder::Result<()> {
        self.publication.publish_content_providers(
            caller,
            process_generation,
            package_generation,
            providers,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestPublicationProcessToken(u64);

    impl ContentProviderProcessToken for TestPublicationProcessToken {
        fn binder_identity(&self) -> u64 {
            self.0
        }
    }

    fn publication_info() -> ContentProviderPublicationInfo {
        ContentProviderPublicationInfo {
            package_generation: 7,
            application_info: ContentProviderApplicationInfo {
                native_libraries: crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo{library_search_paths:vec!["/system/lib64".into()],data_dir:"/data/user/10/com.example".into(),target_sdk:34,..Default::default()},
                shared_uid: false,
                base_code_path: "/data/app/com.example/base.apk".to_owned(),
                split_code_paths: BTreeMap::from([("provider_split".to_owned(), "/data/app/com.example/split_provider.apk".to_owned())]),
                data_dir: "/data/user/10/com.example".to_owned(),
                credential_protected_data_dir: Some("/data/user/10/com.example".to_owned()),
                device_protected_data_dir: Some("/data/user_de/10/com.example".to_owned()),
                default_to_device_protected_storage: false,
            },
            package_name: "com.example".to_owned(),
            class_name: "com.example.Provider".to_owned(),
            process_name: "com.example:provider".to_owned(),
            split_name: Some("provider_split".to_owned()),
            attribution_tags: vec![
                String::new(),
                "provider".to_owned(),
                String::new(),
                "provider".to_owned(),
            ],
            declared_raw_authority: ";example.one;;example.one;example.two;".to_owned(),
            declared_authority_segments: vec![
                String::new(),
                "example.one".to_owned(),
                String::new(),
                "example.one".to_owned(),
                "example.two".to_owned(),
            ],
            registered_authority: Some(";example.one;example.two".to_owned()),
            registered_authority_segments: vec![
                String::new(),
                "example.one".to_owned(),
                "example.two".to_owned(),
            ],
            user_id: 10,
            uid: 1_012_345,
            installed: true,
            hidden: false,
            stopped: false,
            instant_app: false,
            suspended: false,
            virtual_preload: false,
            component_manifest_enabled: false,
            component_effective_enabled: true,
            application_manifest_enabled: false,
            application_effective_enabled: true,
            exported: true,
            direct_boot_aware: true,
            visible_to_instant_apps: true,
            read_permission: Some(String::new()),
            write_permission: Some("example.WRITE".to_owned()),
            grant_uri_permissions: true,
            force_uri_permissions: false,
            uri_permission_patterns: vec![ContentProviderPermissionPattern {
                pattern: "/public".to_owned(),
                kind: PATTERN_PREFIX,
            }],
            path_permissions: vec![ContentProviderPublicationPathPermission {
                pattern: "/private".to_owned(),
                kind: PATTERN_LITERAL,
                read_permission: Some(String::new()),
                write_permission: Some(String::new()),
            }],
            multiprocess: false,
            init_order: 100,
            provider_flags: 0x10,
            single_user: false,
            syncable: true,
            system_app: false,
            updated_system_app: false,
            safe_mode_eligible: false,
            target_sdk_version: 34,
            application_flags: 0,
            application_private_flags: 0x8000_0000,
            provider_meta_data: BTreeMap::from([
                (
                    "bool".to_owned(),
                    ContentProviderMetaDataValue::Boolean(false),
                ),
                (
                    "empty".to_owned(),
                    ContentProviderMetaDataValue::String(String::new()),
                ),
                (
                    "float".to_owned(),
                    ContentProviderMetaDataValue::FloatBits(f32::NAN.to_bits()),
                ),
                (
                    "integer".to_owned(),
                    ContentProviderMetaDataValue::Integer(-7),
                ),
                (
                    "resource".to_owned(),
                    ContentProviderMetaDataValue::Resource(0x7f01_0001),
                ),
            ]),
            application_meta_data: BTreeMap::from([(
                "application".to_owned(),
                ContentProviderMetaDataValue::String("value".to_owned()),
            )]),
            loaded_package: None,
            process: ContentProviderPublicationProcessSeed {
                package_name: "com.example".to_owned(),
                process_name: "com.example:provider".to_owned(),
                uid: 1_012_345,
                user_id: 10,
                runtime_path: "/system/bin/native-app/com.example".to_owned(),
                target_sdk_version: 34,
                persistent: false,
                debuggable: true,
                profileable_from_shell: true,
                system_app: false,
                gwp_asan_mode: -1,
                memtag_mode: -1,
                native_heap_zero_initialized: -1,
                denied_permissions: vec!["android.permission.INTERNET".to_owned()],
                se_info: "default:targetSdkVersion=34:complete".to_owned(),
            },
        }
    }

    #[test]
    fn content_value_rejects_ambiguous_union_payloads() {
        let mut wire = WireValue {
            r#kind: VALUE_STRING,
            r#stringValue: Some("value".to_owned()),
            r#integerValue: 1,
            r#doubleValue: 0.0,
            r#booleanValue: false,
            r#blobValue: None,
            r#stringArrayValue: None,
        };
        assert!(value_from_wire(&wire).is_err());

        wire.r#integerValue = 0;
        assert_eq!(
            value_from_wire(&wire).unwrap(),
            ContentValue::String("value".to_owned())
        );
        for values in [Vec::new(), vec![None, Some(Vec::new()), Some(vec![0, 0xd800, 0xdc00, 0xdfff])]] {
            let value = ContentValue::StringArray(values);
            let mut wire = value_to_wire(&value).unwrap();
            assert_eq!(value_from_wire(&wire).unwrap(), value);
            wire.r#kind = VALUE_NULL;
            assert!(value_from_wire(&wire).is_err());
        }
    }

    #[test]
    fn query_result_checks_dimensions_and_owner_generation() {
        let mut wire = WireQueryResult {
            r#columns: vec!["name".to_owned(), "value".to_owned()],
            r#cells: vec![value_to_wire(&ContentValue::String("name".to_owned())).unwrap()],
            r#rowCount: 1,
            r#generation: 9,
        };
        assert!(query_result_from_wire(&wire).is_err());

        wire.r#cells.push(value_to_wire(&ContentValue::Null).unwrap());
        assert_eq!(query_result_from_wire(&wire).unwrap().generation, 9);
        wire.r#generation = -1;
        assert!(query_result_from_wire(&wire).is_err());
    }

    #[test]
    fn duplicate_named_values_are_rejected() {
        let first = WireNamedValue {
            r#name: "same".to_owned(),
            r#value: value_to_wire(&ContentValue::Integer(1)).unwrap(),
        };
        let second = WireNamedValue {
            r#name: "same".to_owned(),
            r#value: value_to_wire(&ContentValue::Integer(2)).unwrap(),
        };
        assert!(named_values_from_wire(&[first, second]).is_err());
    }

    #[test]
    fn call_result_preserves_null_empty_and_rejects_inconsistent_presence() {
        let mut present_values = BTreeMap::new();
        present_values.insert("present".to_owned(), ContentValue::Null);
        let present = call_result_to_wire(&ContentCallResult {
            values: Some(ContentArguments(present_values.clone())),
            generation: 1,
        })
        .unwrap();
        assert!(present.r#hasValues);
        assert_eq!(present.r#values.len(), 1);
        assert_eq!(
            call_result_from_wire(&present).unwrap().values,
            Some(ContentArguments(present_values))
        );

        let empty = call_result_to_wire(&ContentCallResult {
            values: Some(ContentArguments::default()),
            generation: 1,
        })
        .unwrap();
        assert!(empty.r#hasValues);
        assert!(empty.r#values.is_empty());
        assert_eq!(
            call_result_from_wire(&empty).unwrap().values,
            Some(ContentArguments::default())
        );

        let null = call_result_to_wire(&ContentCallResult {
            values: None,
            generation: 1,
        })
        .unwrap();
        assert!(!null.r#hasValues);
        assert!(null.r#values.is_empty());
        assert_eq!(call_result_from_wire(&null).unwrap().values, None);

        let mut inconsistent = null;
        let value = WireNamedValue {
            r#name: "present".to_owned(),
            r#value: value_to_wire(&ContentValue::Null).unwrap(),
        };
        inconsistent.r#values.push(value);
        assert!(call_result_from_wire(&inconsistent).is_err());
    }

    #[test]
    fn provider_publication_info_roundtrips_complete_projection() {
        let mut info = publication_info();
        info.multiprocess = true;
        info.loaded_package = Some(ContentProviderLoadedPackageInfo {
            selected_isa: "x86_64".to_owned(),
            native_image_path: "/system/lib64/com.example.so".to_owned(),
            native_image_id: [0x5a; 32],
            base_resource_path: "/data/app/com.example/base.apk".to_owned(),
            split_resource_paths: vec!["/data/app/com.example/split_provider.apk".to_owned()],
            shared_library_resource_paths: Vec::new(), overlay_paths: Vec::new(),
            base_configuration_split_indices: None,
            storage_generation: 11,
            base_code_path: "/data/app/com.example/base.apk".to_owned(),
            split_code_paths: BTreeMap::from([(
                "provider_split".to_owned(),
                "/data/app/com.example/split_provider.apk".to_owned(),
            )]),
            shared_uid: true,
            data_dir: "/data/user/10/com.example".to_owned(),
            credential_protected_data_dir: "/data/user/10/com.example".to_owned(),
            device_protected_data_dir: "/data/user_de/10/com.example".to_owned(),
            default_to_device_protected_storage: false,
            app_data_allowed: true,
            app_data_paths_verified: true,
            credential_encrypted_storage_unlocked: true,
            credential_protected_data_prepared: true,
            device_protected_data_prepared: true,
        });
        let wire = publication_info_to_wire(&info).unwrap();
        assert_eq!(publication_info_from_wire(&wire).unwrap(), info);
        // ApplicationInfo describes directories even when no installd preparation has run.
        // User direct-boot eligibility is an AMS/Package decision, not a transport check.
        let loaded = info.loaded_package.as_mut().unwrap();
        loaded.credential_encrypted_storage_unlocked = false;
        loaded.credential_protected_data_prepared = false;
        loaded.device_protected_data_prepared = false;
        let wire = publication_info_to_wire(&info).unwrap();
        assert_eq!(publication_info_from_wire(&wire).unwrap(), info);
    }

    #[test]
    fn activity_thread_provider_info_codec_reuses_complete_d05_conversion() {
        assert_eq!(std::mem::size_of::<NativeContentProviderInfoWireCodec>(), 0);
        let codec = NativeContentProviderInfoWireCodec::new();
        let info = publication_info();
        let wire = ContentProviderInfoWireCodec::encode_provider_info(&codec, &info).unwrap();
        assert_eq!(wire.r#declaredRawAuthority, info.declared_raw_authority);
        assert_eq!(
            wire.r#declaredAuthoritySegments,
            info.declared_authority_segments
        );
        assert_eq!(wire.r#providerMetaData.len(), info.provider_meta_data.len());
        assert_eq!(wire.r#packageGeneration, info.package_generation as i64);
        assert_eq!(
            ContentProviderInfoWireCodec::decode_provider_info(&codec, &wire).unwrap(),
            info
        );
    }

    #[test]
    fn activity_thread_provider_info_codec_preserves_d05_error_detail() {
        let codec = NativeContentProviderInfoWireCodec::new();
        let mut info = publication_info();
        info.package_generation = 0;
        let expected = codec.encode(&info).unwrap_err().to_string();
        let actual = ContentProviderInfoWireCodec::encode_provider_info(&codec, &info).unwrap_err();
        assert_eq!(actual, expected);
    }

    #[test]
    fn local_acquire_roundtrips_one_process_and_package_generation() {
        let local = LocalContentProviderAcquireResult {
            process_generation: 41,
            package_generation: 7,
            info: publication_info(),
        };
        let wire = local_acquire_to_wire(local.clone()).unwrap();
        assert!(wire.r#local);
        assert_eq!(local_acquire_from_wire(wire, "example.one").unwrap(), local);
    }

    #[test]
    fn local_acquire_rejects_false_discriminator_and_stale_generations() {
        let local = LocalContentProviderAcquireResult {
            process_generation: 41,
            package_generation: 7,
            info: publication_info(),
        };
        let mut wire = local_acquire_to_wire(local).unwrap();
        wire.r#local = false;
        assert!(local_acquire_from_wire(wire, "example.one").is_err());

        let mut wire = local_acquire_to_wire(LocalContentProviderAcquireResult {
            process_generation: 41,
            package_generation: 7,
            info: publication_info(),
        })
        .unwrap();
        wire.r#packageGeneration = 8;
        assert!(local_acquire_from_wire(wire, "example.one").is_err());

        let mut wire = local_acquire_to_wire(LocalContentProviderAcquireResult {
            process_generation: 41,
            package_generation: 7,
            info: publication_info(),
        })
        .unwrap();
        wire.r#processGeneration = 0;
        assert!(local_acquire_from_wire(wire, "example.one").is_err());
    }

    #[test]
    fn acquire_wire_uses_closed_local_remote_not_found_variants() {
        assert!(matches!(
            WireAcquireResult::NotFound(WireProviderNotFound::default()),
            WireAcquireResult::NotFound(_)
        ));
        let local = local_acquire_to_wire(LocalContentProviderAcquireResult {
            process_generation: 41,
            package_generation: 7,
            info: publication_info(),
        })
        .unwrap();
        assert!(matches!(
            WireAcquireResult::Local(local),
            WireAcquireResult::Local(_)
        ));
        assert!(matches!(
            WireProviderReference::NoRelease(WireNoReleaseReference::default()),
            WireProviderReference::NoRelease(_)
        ));
    }

    #[test]
    fn counted_remote_reference_rejects_wrong_kind_zero_generation_and_null_connection() {
        let connections = ClientConnectionRegistry::default();
        let counted = WireCountedReference {
            r#connection: None,
            r#generation: 1,
            r#referenceKind: REFERENCE_UNSTABLE,
        };
        assert!(remote_reference_from_wire(
            &connections,
            WireProviderReference::Counted(counted),
            ProviderReference::Stable,
            false,
        )
        .is_err());

        let counted = WireCountedReference {
            r#connection: None,
            r#generation: 0,
            r#referenceKind: REFERENCE_STABLE,
        };
        assert!(remote_reference_from_wire(
            &connections,
            WireProviderReference::Counted(counted),
            ProviderReference::Stable,
            false,
        )
        .is_err());

        let counted = WireCountedReference {
            r#connection: None,
            r#generation: 1,
            r#referenceKind: REFERENCE_STABLE,
        };
        assert!(remote_reference_from_wire(
            &connections,
            WireProviderReference::Counted(counted),
            ProviderReference::Stable,
            false,
        )
        .is_err());
    }

    #[test]
    fn provider_publication_preserves_authority_shape_and_rejects_inconsistent_split() {
        let info = publication_info();
        let roundtrip =
            publication_info_from_wire(&publication_info_to_wire(&info).unwrap()).unwrap();
        assert_eq!(roundtrip.declared_authority_segments[2], "");
        assert_eq!(roundtrip.declared_authority_segments[1], "example.one");
        assert_eq!(roundtrip.declared_authority_segments[3], "example.one");
        assert_eq!(roundtrip.attribution_tags[0], "");
        assert_eq!(roundtrip.attribution_tags[1], roundtrip.attribution_tags[3]);

        let mut info = publication_info();
        info.declared_authority_segments.pop();
        assert!(publication_info_to_wire(&info).is_err());

        let mut info = publication_info();
        info.registered_authority = Some(";".to_owned());
        info.registered_authority_segments.clear();
        assert!(publication_info_to_wire(&info).is_ok());

        let mut info = publication_info();
        info.uri_permission_patterns[0].kind = 99;
        assert!(publication_info_to_wire(&info).is_err());
    }

    #[test]
    fn provider_publication_matches_java_authority_split_and_one_snapshot() {
        assert_eq!(java_provider_authority_split(""), vec![""]);
        assert!(java_provider_authority_split(";").is_empty());
        assert_eq!(
            java_provider_authority_split(";a;;a;b;"),
            vec!["", "a", "", "a", "b"]
        );

        let first = publication_info();
        let mut second = publication_info();
        validate_publication_batch_package_generation(7, &[first.clone(), second.clone()]).unwrap();
        assert!(validate_publication_batch_package_generation(0, &[]).is_err());
        second.package_generation = 8;
        assert!(validate_publication_batch_package_generation(7, &[first, second]).is_err());
    }

    #[test]
    fn manifest_meta_data_rejects_ambiguous_discriminator_payload() {
        let value = WireMetaDataValue {
            r#kind: META_DATA_BOOLEAN,
            r#stringValue: Some(String::new()),
            r#booleanValue: false,
            r#integerValue: 0,
            r#floatBits: 0,
            r#resourceId: 0,
        };
        assert!(meta_data_value_from_wire(&value).is_err());

        let value = WireMetaDataValue {
            r#kind: META_DATA_RESOURCE,
            r#stringValue: None,
            r#booleanValue: false,
            r#integerValue: 0,
            r#floatBits: 0,
            r#resourceId: 0,
        };
        assert!(meta_data_value_from_wire(&value).is_err());
    }

    #[test]
    fn publication_process_registration_rejects_duplicate_and_stale_generation() {
        let application_thread = BnNativeExternalProviderToken::new_binder(
            ClientExternalTokenBinder,
            BinderFeatures::default(),
        );
        let application_thread = application_thread.as_binder();
        let process: Arc<dyn ContentProviderProcessToken> =
            Arc::new(TestPublicationProcessToken(17));
        let registry = ContentProviderPublicationProcessRegistry::new();
        let caller = CapturedContentCallingIdentity {
            pid: 1234,
            uid: 10_001,
        };
        let first = registry
            .register(
                &application_thread,
                Arc::clone(&process),
                41,
                caller.pid,
                caller.uid,
            )
            .unwrap();
        assert!(arc_data_ptr_eq(
            &registry.resolve(&application_thread, 41, caller).unwrap(),
            &process
        ));
        assert!(registry
            .register(
                &application_thread,
                Arc::clone(&process),
                42,
                caller.pid,
                caller.uid,
            )
            .is_err());
        assert!(registry.resolve(&application_thread, 42, caller).is_err());

        drop(first);
        let second = registry
            .register(
                &application_thread,
                Arc::clone(&process),
                42,
                caller.pid,
                caller.uid,
            )
            .unwrap();
        assert!(registry.resolve(&application_thread, 41, caller).is_err());
        assert!(arc_data_ptr_eq(
            &registry.resolve(&application_thread, 42, caller).unwrap(),
            &process
        ));
        drop(second);
    }

    #[test]
    fn embedded_dispatch_transaction_capability_is_scoped_to_live_call() {
        let identity = BinderContentCallingIdentitySource::new();
        assert!(identity.calling_identity().is_err());
        let transaction = BinderTransactionContext::capture();
        let expected = CapturedContentCallingIdentity {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
        };
        {
            let capability = identity.bind_transaction(transaction);
            assert_eq!(capability.caller, expected);
            assert_eq!(identity.calling_identity().unwrap(), expected);
        }
        assert!(identity.calling_identity().is_err());
    }
}
