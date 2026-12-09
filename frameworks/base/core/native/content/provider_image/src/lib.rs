// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The existing ContentProvider application-image protocol. This leaf carries borrowed
//! Android API arguments and original owner-issued references, not Provider/Cursor state.
use std::ffi::c_void;
pub use native_database_cursor_abi::{Failure, Text, TextReceiver};
pub use native_content_resolver_abi::{Attribution, Bytes, CursorQuery, Delete, UriReceiver};
pub use native_uri_abi::UriReference;

/// Original image dispatch payload; all input storage is borrowed for this synchronous call.
#[repr(C)]
pub struct DomainRequest {
    /// Complete original V1 carrier size.
    pub struct_size: u32,
    /// Original image operation, not a new Binder transaction.
    pub operation: u32,
    /// Borrowed input bytes.
    pub payload: *const u8,
    /// Byte count.
    pub payload_size: u64,
    /// Borrowed file descriptors.
    pub handles: *const i32,
    /// Descriptor count.
    pub handle_count: u32,
    /// Original zero-reserved field.
    pub reserved: u32,
    /// Existing reverse-call Context.
    pub host_context: *mut c_void,
    /// Existing reverse dispatcher.
    pub host_dispatch: Option<DomainDispatch>,
}
/// Original caller-owned output buffers and counters.
#[repr(C)]
pub struct DomainResponse {
    /// Complete original V1 carrier size.
    pub struct_size: u32,
    /// Original zero-reserved field.
    pub reserved: u32,
    /// Caller-owned output bytes.
    pub payload: *mut u8,
    /// Caller-owned output capacity.
    pub payload_capacity: u64,
    /// Written output count.
    pub payload_size: u64,
    /// Caller-owned descriptor output.
    pub handles: *mut i32,
    /// Descriptor capacity.
    pub handle_capacity: u32,
    /// Written descriptor count.
    pub handle_count: u32,
    /// Existing diagnostic output.
    pub error_buffer: *mut u8,
    /// Diagnostic capacity.
    pub error_capacity: u32,
    /// Written diagnostic count.
    pub error_size: u32,
}
/// Original V1 domain dispatch, whose status remains separate from an original failure.
pub type DomainDispatch = unsafe extern "C" fn(*mut c_void, *const DomainRequest,
    *mut DomainResponse) -> i32;
/// Existing Provider typed-failure domain dispatch.
pub type ProviderDispatch = unsafe extern "C" fn(*mut c_void, *const DomainRequest,
    *mut DomainResponse, *mut i32) -> *mut c_void;

/// Existing instantiateProvider request, with a same-cohort original constructor
/// failure slot. Views and the writable slot are borrowed only through the call.
#[repr(C)]
pub struct FactoryRequest {
    /// Complete producer/reader size, including the original failure slot.
    pub struct_size: u32,
    /// Original zero-reserved value.
    pub reserved: u32,
    /// Exact requested class (existing String8 field).
    pub class_name: Bytes,
    /// Original nullable/base split, represented by the existing empty view.
    pub split_name: Bytes,
    /// Caller-owned null-initialized slot receives one owned CF only on constructor failure.
    pub original_failure: *mut *mut c_void,
}

/// Original V1/V2 Provider table, retained for already-paired legacy providers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OperationsV1 {
    /// Whole original table size.
    pub struct_size: u32,
    /// Original zero-reserved field.
    pub reserved: u32,
    /// Existing Provider image domain.
    pub domain: u64,
    /// Existing lifecycle/legacy dispatch.
    pub dispatch: Option<ProviderDispatch>,
}
/// Same Provider.attachInfo Context and its actual LoadedApk code-lifetime source. The original
/// immutable ProviderInfo facts use the existing attachment encoding; no resource/path
/// synthesis or an additional Application allocation is admitted by this receipt.
#[repr(C)]
pub struct Attachment {
    /// Complete same-cohort receipt size; checked before any view is borrowed.
    pub struct_size: u32,
    /// Original internal receipt's zero-reserved value.
    pub reserved: u32,
    /// Same actual provider package Context, synchronously borrowed.
    pub context: *const native_application_abi::Context,
    /// Same loaded package's code root, synchronously borrowed. This capability is
    /// lifetime-only, not an Application object; getApplicationContext remains independent.
    pub code_source: *const native_application_abi::Reference,
    /// Existing complete attachment snapshot.
    pub info: *const u8,
    /// Number of encoded attachment bytes.
    pub info_length: usize,
    /// Original ProviderInfo.authority passed to this public override, not a new selection.
    pub authority: Bytes,
    /// Original ProviderInfo flags consumed after super by FileProvider.attachInfo.
    pub exported: bool,
    /// Original ProviderInfo.grantUriPermissions.
    pub grant_uri_permissions: bool,
    /// Borrowed resident public attachInfo invocation, valid only until attach returns.
    pub superclass_context: *const c_void,
    /// Runs super.attachInfo on the supplied constructor-issued SAME Framework superclass.
    /// The returned Boolean selects only the superclass's once-only onCreate block; it must
    /// not suppress an overriding class's code following its super call. simple_name is the
    /// concrete class's original getSimpleName fact, not reflection or a '$' spelling guess.
    // API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
    pub attach_superclass: unsafe extern "C" fn(*const c_void,
        native_content_provider_abi::Reference, Text, *mut bool) -> Failure,
    /// Inward issuer for the SAME loaded code source. Attach borrows
    /// this holder; escaping work acquires its strong same-generation root
    /// BEFORE acceptance and keeps it through callback/foreign release return.
    pub source_binding: *const native_application_abi::SourceBinding,
}
impl Attachment {
    /// Reject an unpaired receipt before interpreting pointers or tail metadata.
    pub fn validate(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.struct_size != std::mem::size_of::<Self>() as u32 || self.reserved != 0 {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "NativeBoundary: unpaired Provider attachment layout")));
        }
        Ok(())
    }
    /// Clone only the resident weak holder, not an accepted-work code root.
    /// # Safety
    /// This live paired ActivityThread receipt borrows its same loaded code
    /// issuer until attach returns.
    pub unsafe fn source_binding(&self)
        -> Result<native_application_abi::SourceBinding, native_handler_runtime::CallbackFailure> {
        self.validate()?;
        self.source_binding.as_ref().filter(|binding| !binding.reference().as_ptr().is_null())
            .cloned().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "NativeBoundary: Provider lost its original loaded code issuer")))
    }
}
/// Executes the actual super call at the override's original position.
/// # Safety
/// This attachment and original constructor-issued superclass remain borrowed through attach.
/// It is forbidden to retain this invocation or call it after the public attachInfo returns.
pub unsafe fn attach_superclass(attachment: &Attachment,
    superclass: native_content_provider_abi::Reference, simple_name: &[u16])
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    attachment.validate()?;
    let mut on_create = false;
    let failure = (attachment.attach_superclass)(attachment.superclass_context, superclass,
        Text { data: simple_name.as_ptr(), length: simple_name.len() }, &mut on_create);
    if failure.original.is_null() { Ok(on_create) }
    else { Err(native_handler_runtime::CallbackFailure::from_owned_handle(failure.original)) }
}
/// A null reference is an actual null Cursor. Non-null references are borrowed only
/// during this callback; the receiving Framework retains the same issuer-owned Cursor.
/// The optional generation pointer is the original owner-typed wire snapshot only;
/// a public Cursor-only producer supplies null, never a fabricated generation.
pub type CursorReceiver = unsafe extern "C" fn(*mut c_void,
    *const native_database_cursor_abi::CursorReference, *const u64);

/// V3 extends the same original Provider component with live Cursor/public-value API
/// results. It does not replace legacy rows callers or invent a second Provider Binder.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OperationsV3 {
    /// Same header/lifecycle carrier, with struct_size equal to the whole V3 table.
    pub legacy: OperationsV1,
    /// Executes the public virtual attachInfo, including the actual super call at
    /// its original position and onCreate only inside that superclass's once-only block.
    pub attach: unsafe extern "C" fn(*mut c_void, *const Attachment) -> Failure,
    /// Real allocation's class name for ContentProviderNative's bulk debug name.
    pub provider_name: unsafe extern "C" fn(*mut c_void, *mut c_void, TextReceiver) -> Failure,
    /// Original five-argument query, with cancellationSignal=null. No row DTO is returned.
    pub query: unsafe extern "C" fn(*mut c_void, *const Attribution, *const CursorQuery,
        *mut c_void, CursorReceiver) -> Failure,
    /// Original MIME result, preserving null and exact UTF-16 units.
    pub get_type: unsafe extern "C" fn(*mut c_void, *const Attribution, *const UriReference,
        *mut c_void, TextReceiver) -> Failure,
    /// Same nullable ContentValues object is borrowed on a local call; only Binder copies it.
    pub insert: unsafe extern "C" fn(*mut c_void, *const Attribution, *const UriReference,
        *const native_content_values_abi::Reference, *mut c_void, UriReceiver) -> Failure,
    /// Original nullable selection and nullable selectionArgs, including null elements.
    pub delete: unsafe extern "C" fn(*mut c_void, *const Attribution, *const Delete,
        *mut i32) -> Failure,
    /// Borrowed original superclass issued by ContentProvider() in this concrete constructor.
    /// Framework retains it before reading any superclass state; no APP layout is read.
    pub superclass: unsafe extern "C" fn(*mut c_void) -> native_content_provider_abi::Reference,
    /// Original call(authority,method,arg,extras). The Bundle is the existing owner-typed
    /// value projection; MemoryIntArray remains an issuer-owned reference, never bytes.
    pub call: unsafe extern "C" fn(*mut c_void, *const Attribution, *const Call,
        *mut c_void, CallReceiver) -> Failure,
    /// Actual allocation's original getSimpleName fact used only by attachInfo logging.
    /// Transport.provider_name remains the distinct full getName value.
    pub provider_simple_name: unsafe extern "C" fn(*mut c_void, *mut c_void,
        TextReceiver) -> Failure,
}
/// Existing Provider image domain.
pub const DOMAIN: u64 = 0x5052_4f56_4944_4552;
/// The selected live-Cursor/Context receipt version of that same component.
pub const VERSION: u32 = 3;
/// The same OperationsV3 receipt with the original SearchIndexablesProvider
/// attachInfo prefix. This changes neither the table layout nor its superclass lease.
pub const SEARCH_INDEXABLES_VERSION: u32 = 4;

/// The public call uses the already registered owner-typed Bundle carrier, including
/// same MemoryIntArray handles and exact nullable String[] units.
pub use native_content_resolver_abi::{Call, CallResult, NamedValue, Value};
/// Null result pointer is the original null Bundle. Non-null values are borrowed
/// only until the synchronous receiver retains their original shared references.
pub type CallReceiver = unsafe extern "C" fn(*mut c_void, *const CallResult);
/// Temporary stateless views over the existing caller-owned Bundle representation.
pub struct BundleView<'a> {
    entries: Vec<NamedValue>,
    arrays: Vec<Vec<native_content_resolver_abi::Utf16String>>,
    value: Option<&'a native_content_types::ContentArguments>,
}
impl<'a> BundleView<'a> {
    /// Borrows existing values; no Provider/Bundle/MemoryIntArray owner is allocated.
    pub fn new(value: Option<&'a native_content_types::ContentArguments>) -> Self {
        use native_content_types::ContentValue;
        let mut output = Self { entries: Vec::new(), arrays: Vec::new(), value };
        for (key, value) in value.into_iter().flat_map(|value| value.0.iter()) {
            let mut entry = NamedValue { name: bytes(key.as_bytes()), value: Value {
                kind: 0, bytes: bytes(&[]), integer: 0, float: 0.0, boolean: false,
                strings: std::ptr::null(), strings_len: 0, memory_int_array: std::ptr::null_mut(),
                parcelable_list: std::ptr::null(), remote_callback: std::ptr::null_mut(), binder: std::ptr::null_mut(), binder_logical: std::ptr::null(), binder_declaration: std::ptr::null(), integers: std::ptr::null(), integers_len: 0,
                parcelable: std::ptr::null(),
            }};
            match value {
                ContentValue::Null => {},
                ContentValue::String(value) => { entry.value.kind = 1; entry.value.bytes = bytes(value.as_bytes()); },
                ContentValue::Integer(value) => { entry.value.kind = 2; entry.value.integer = *value; },
                ContentValue::Float(value) => { entry.value.kind = 3; entry.value.float = *value; },
                ContentValue::Boolean(value) => { entry.value.kind = 4; entry.value.boolean = *value; },
                ContentValue::Blob(value) => { entry.value.kind = 5; entry.value.bytes = bytes(value); },
                ContentValue::IntArray(values) => { entry.value.kind = 11; entry.value.integers = values.as_ptr(); entry.value.integers_len = values.len(); },
                ContentValue::StringArray(value) => {
                    entry.value.kind = 6;
                    output.arrays.push(value.iter().map(|text| native_content_resolver_abi::Utf16String {
                        data: text.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
                        len: text.as_ref().map_or(0, Vec::len), is_null: text.is_none(),
                    }).collect());
                    let array = output.arrays.last().expect("same borrowed String[]");
                    entry.value.strings = array.as_ptr(); entry.value.strings_len = array.len();
                },
                ContentValue::MemoryIntArray(value) => {
                    entry.value.kind = 7; entry.value.memory_int_array = value.borrowed_handle().as_ptr();
                },
                ContentValue::ParcelableList(value) => {
                    entry.value.kind = 8; entry.value.parcelable_list = value.as_raw();
                },
                ContentValue::Parcelable(value) => {
                    entry.value.kind = 12;
                    entry.value.parcelable = value.as_reference();
                },
                #[cfg(target_os = "android")]
                ContentValue::RemoteCallback(value) => {
                    entry.value.kind = 9;
                    entry.value.remote_callback = binder::unstable_api::AsNative::as_native_mut(&mut value.clone()).cast();
                },
                #[cfg(target_os = "android")]
                ContentValue::Binder(value)=>{
                    entry.value.kind=10;entry.value.binder=value.native_binder().map_or(std::ptr::null_mut(),|v|unsafe{v.as_raw().cast()});
                    entry.value.binder_logical=value.logical_reference().map_or(std::ptr::null(),|v|v);
                    entry.value.binder_declaration=value.local_declaration().map_or(std::ptr::null(),|value|value);
                },
            }
            output.entries.push(entry);
        }
        output
    }
    /// Existing nullable Bundle's borrowed entry array.
    pub fn entries(&self) -> (*const NamedValue, usize, bool) {
        (self.entries.as_ptr(), self.entries.len(), self.value.is_some())
    }
}
/// A synchronous borrowed existing String8/byte view; it never maps null to empty.
pub fn bytes(value: &[u8]) -> Bytes { Bytes { data: value.as_ptr(), len: value.len() } }
unsafe fn slice<'a, T>(data: *const T, length: usize) -> Result<&'a [T], &'static str> {
    if length == 0 { Ok(&[]) } else if data.is_null() { Err("null nonempty Provider API view") }
    else { Ok(std::slice::from_raw_parts(data, length)) }
}
/// Decodes only the current owner-typed UTF-8 surface, without a lossy conversion.
/// # Safety
/// A nonempty view borrows its readable bytes through this synchronous call.
pub unsafe fn string(value: Bytes) -> Result<String, &'static str> {
    std::str::from_utf8(slice(value.data, value.len)?).map(str::to_owned)
        .map_err(|_| "invalid UTF-8 owner-typed Provider String")
}
/// Retains a SAME MemoryIntArray while the public result is synchronously borrowed.
/// Its later remote write/read still uses the original descriptor/read-only mapping.
/// # Safety
/// Present entries and their nonempty views are readable through this call; each
/// MemoryIntArray handle is a live reference borrowed from its original shared issuer.
pub unsafe fn arguments(entries: *const NamedValue, count: usize, present: bool)
    -> Result<Option<native_content_types::ContentArguments>, &'static str> {
    use native_content_types::{ContentArguments, ContentValue};
    if !present { return Ok(None); }
    let mut output = ContentArguments::default();
    for entry in slice(entries, count)? {
        let value = &entry.value;
        let value = match value.kind {
            0 => ContentValue::Null,
            1 => ContentValue::String(string(value.bytes)?),
            2 => ContentValue::Integer(value.integer),
            3 => ContentValue::Float(value.float),
            4 => ContentValue::Boolean(value.boolean),
            5 => ContentValue::Blob(slice(value.bytes.data, value.bytes.len)?.to_vec()),
            11 => ContentValue::IntArray(slice(value.integers, value.integers_len)?.to_vec()),
            6 => ContentValue::StringArray(slice(value.strings, value.strings_len)?.iter()
                .map(|text| if text.is_null { Ok(None) }
                    else { slice(text.data, text.len).map(|text| Some(text.to_vec())) })
                .collect::<Result<_, _>>()?),
            7 => ContentValue::MemoryIntArray(native_memory_int_array_client::MemoryIntArray::from_borrowed_handle(
                std::ptr::NonNull::new(value.memory_int_array).ok_or("null MemoryIntArray reference")?)),
            8 if !value.parcelable_list.is_null() => ContentValue::ParcelableList(
                native_bundle_object_client::ParcelableList::from_borrowed(value.parcelable_list)),
            12 => {
                let reference = value.parcelable.as_ref().filter(|reference|
                    !reference.object.is_null() && !reference.operations.is_null())
                    .ok_or("missing original Parcelable owner capability")?;
                ContentValue::Parcelable(native_bundle_object_client::Parcelable::retain(reference))
            },
            #[cfg(target_os = "android")]
            9 if !value.remote_callback.is_null() => {
                extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
                let raw = value.remote_callback.cast();
                AIBinder_incStrong(raw);
                ContentValue::RemoteCallback(binder::unstable_api::new_spibinder(raw)
                    .expect("original RemoteCallback Binder retained before returning"))
            },

            #[cfg(target_os = "android")]
            10 if !value.binder_logical.is_null()=>ContentValue::Binder(
                native_content_types::BinderObject::from_logical_parts(
                    (*value.binder_logical).clone(),value.binder_declaration.as_ref().cloned())),
            #[cfg(target_os = "android")]
            10 if !value.binder.is_null()=>{
                extern "C"{fn AIBinder_incStrong(binder:*mut binder::unstable_api::AIBinder);}
                let raw=value.binder.cast();AIBinder_incStrong(raw);
                let binder=binder::unstable_api::new_spibinder(raw).expect("same original Bundle IBinder");
                ContentValue::Binder(native_content_types::BinderObject::from_owned_parts(binder,value.binder_declaration.as_ref().cloned()))
            },
            _ => return Err("unknown owner-typed Bundle value"),
        };
        output.0.insert(string(entry.name)?, value);
    }
    Ok(Some(output))
}
