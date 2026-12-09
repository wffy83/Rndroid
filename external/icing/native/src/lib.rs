// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IcingSearchEngineImpl pointer/closed fields and language boundary.
//! The original AppSearchImpl read/write lock surrounds every engine call.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_icing_proto::{document, initialize, optimize, persist, reset, schema, search, storage};
use protobuf::Message;
use std::{ffi::c_void, ptr::NonNull};

type Result<T> = std::result::Result<T, CallbackFailure>;
#[repr(C)]
struct Bytes {
    data: *mut u8,
    length: usize,
    out_of_memory: bool,
}
impl Drop for Bytes {
    fn drop(&mut self) {
        unsafe {
            native_icing_result_release(self.data);
        }
    }
}
extern "C" {
    // Original JNI: IcingSearchEngineImpl#nativeCreate and its same engine fields.
    fn native_icing_engine_create(data: *const u8, length: usize) -> *mut c_void;
    fn native_icing_engine_destroy(engine: *mut c_void);
    fn native_icing_result_release(data: *mut u8);
    fn native_icing_initialize(engine: *mut c_void) -> Bytes;
    fn native_icing_get_schema(engine: *mut c_void) -> Bytes;
    fn native_icing_get_all_namespaces(engine: *mut c_void) -> Bytes;
    fn native_icing_get_storage_info(engine: *mut c_void) -> Bytes;
    fn native_icing_set_schema(
        engine: *mut c_void,
        data: *const u8,
        length: usize,
        force: bool,
    ) -> Bytes;
    fn native_icing_put(engine: *mut c_void, data: *const u8, length: usize) -> Bytes;
    fn native_icing_persist(engine: *mut c_void, persist_type: i32) -> Bytes;
    fn native_icing_reset(engine: *mut c_void) -> Bytes;
    fn native_icing_get_optimize_info(engine: *mut c_void) -> Bytes;
    fn native_icing_optimize(engine: *mut c_void) -> Bytes;
    fn native_icing_get(
        engine: *mut c_void,
        ns: *const u8,
        ns_length: usize,
        id: *const u8,
        id_length: usize,
        data: *const u8,
        length: usize,
    ) -> Bytes;
    fn native_icing_delete_by_query(engine: *mut c_void, data: *const u8,
        length: usize, return_deleted_document_info: bool) -> Bytes;
    fn native_icing_delete(
        engine: *mut c_void,
        ns: *const u8,
        ns_length: usize,
        id: *const u8,
        id_length: usize,
    ) -> Bytes;
}
fn log(message: &str) {
    native_log_output::error_record(0, "IcingSearchEngineImpl", message);
}
fn encode<T: Message>(value: &T) -> Result<Vec<u8>> {
    value.write_to_bytes().map_err(|error| {
        CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("NativeBoundary: original generated Icing proto encoding: {error}"),
        ))
    })
}

/// Same pointer and closed fields, not a second index or state store. This
/// owner is Send through AppSearchImpl's existing lock, never independently Sync.
pub struct IcingSearchEngine {
    pointer: Option<NonNull<c_void>>,
    closed: bool,
}
unsafe impl Send for IcingSearchEngine {}
impl IcingSearchEngine {
    /// Original options.toByteArray followed by nativeCreate and its null check.
    pub fn new(options: &initialize::IcingSearchEngineOptions) -> Result<Self> {
        let options = encode(options)?;
        let pointer =
            NonNull::new(unsafe { native_icing_engine_create(options.as_ptr(), options.len()) });
        if pointer.is_none() {
            log("Failed to create IcingSearchEngineImpl.");
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Failed to create IcingSearchEngineImpl."
                    .to_utf16_vec(),
            )));
        }
        Ok(Self {
            pointer,
            closed: false,
        })
    }
    fn pointer(&self) -> Result<*mut c_void> {
        if self.closed {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Trying to use a closed IcingSearchEngineImpl instance."
                    .to_utf16_vec(),
            )));
        }
        Ok(self
            .pointer
            .expect("original nonclosed nativePointer")
            .as_ptr())
    }
    /// Original idempotent close: nativeDestroy, pointer zero, then closed=true.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        if let Some(pointer) = self.pointer {
            unsafe {
                native_icing_engine_destroy(pointer.as_ptr());
            }
        }
        self.pointer = None;
        self.closed = true;
    }
    /// Original InitializeResult from the one native engine.
    pub fn initialize(&self) -> Result<initialize::InitializeResultProto> {
        decode(
            unsafe { native_icing_initialize(self.pointer()?) },
            "InitializeResult",
            "InitializeResultProto",
        )
    }
    /// Original schema recovery read before cache publication.
    pub fn get_schema(&self) -> Result<schema::GetSchemaResultProto> {
        decode(
            unsafe { native_icing_get_schema(self.pointer()?) },
            "GetSchemaResultProto",
            "GetSchemaResultProto",
        )
    }
    /// Original namespace recovery read, not an inferred empty namespace list.
    pub fn get_all_namespaces(&self) -> Result<document::GetAllNamespacesResultProto> {
        decode(
            unsafe { native_icing_get_all_namespaces(self.pointer()?) },
            "GetAllNamespacesResultProto",
            "GetAllNamespacesResultProto",
        )
    }
    /// Original storage counts/files used for stats and quota state.
    pub fn get_storage_info(&self) -> Result<storage::StorageInfoResultProto> {
        decode(
            unsafe { native_icing_get_storage_info(self.pointer()?) },
            "StorageInfoResultProto",
            "StorageInfoResultProto",
        )
    }
    /// Same schema and forceOverride passed into the original CPP SetSchema.
    pub fn set_schema(
        &self,
        schema: &schema::SchemaProto,
        force: bool,
    ) -> Result<schema::SetSchemaResultProto> {
        let pointer = self.pointer()?;
        let bytes = encode(schema)?;
        decode(
            unsafe { native_icing_set_schema(pointer, bytes.as_ptr(), bytes.len(), force) },
            "SetSchemaResultProto",
            "SetSchemaResultProto",
        )
    }
    /// Same converted document, written by the original CPP store/index.
    pub fn put(&self, document: &document::DocumentProto) -> Result<document::PutResultProto> {
        let pointer = self.pointer()?;
        let bytes = encode(document)?;
        decode(
            unsafe { native_icing_put(pointer, bytes.as_ptr(), bytes.len()) },
            "PutResultProto",
            "PutResultProto",
        )
    }
    /// Original persist type (LITE/FULL), no Rust persistence replacement.
    pub fn persist(&self, persist_type: i32) -> Result<persist::PersistToDiskResultProto> {
        decode(
            unsafe { native_icing_persist(self.pointer()?, persist_type) },
            "PersistToDiskResultProto",
            "PersistToDiskResultProto",
        )
    }
    /// Original reset on actual initialization failure; caller retains original
    /// reset/log/catch ordering and publishes caches only after this result.
    pub fn reset(&self) -> Result<reset::ResetResultProto> {
        decode(
            unsafe { native_icing_reset(self.pointer()?) },
            "ResetResultProto",
            "ResetResultProto",
        )
    }
    /// Original optimizer conditional input, not assumed no-op.
    pub fn get_optimize_info(&self) -> Result<optimize::GetOptimizeInfoResultProto> {
        decode(
            unsafe { native_icing_get_optimize_info(self.pointer()?) },
            "GetOptimizeInfoResultProto",
            "GetOptimizeInfoResultProto",
        )
    }
    /// Original optimize when the caller's strategy requests it.
    pub fn optimize(&self) -> Result<optimize::OptimizeResultProto> {
        decode(
            unsafe { native_icing_optimize(self.pointer()?) },
            "OptimizeResultProto",
            "OptimizeResultProto",
        )
    }
    /// Original visibility/Contacts document lookup; names are actual converted
    /// names converted at the same original JNI String boundary. Android 14
    /// encodes valid surrogate pairs as four-byte UTF-8 and NUL as C0 80.
    pub fn get(
        &self,
        namespace: &str,
        id: &str,
        spec: &search::GetResultSpecProto,
    ) -> Result<document::GetResultProto> {
        let pointer = self.pointer()?;
        let bytes = encode(spec)?;
        let namespace = jni_text(namespace);
        let id = jni_text(id);
        decode(
            unsafe {
                native_icing_get(
                    pointer,
                    namespace.as_ptr(),
                    namespace.len(),
                    id.as_ptr(),
                    id.len(),
                    bytes.as_ptr(),
                    bytes.len(),
                )
            },
            "GetResultProto",
            "GetResultProto",
        )
    }
    /// Original explicit deletion selected by Contacts delta synchronization.
    pub fn delete(&self, namespace: &str, id: &str) -> Result<document::DeleteResultProto> {
        let pointer = self.pointer()?;
        let namespace = jni_text(namespace);
        let id = jni_text(id);
        decode(
            unsafe {
                native_icing_delete(
                    pointer,
                    namespace.as_ptr(),
                    namespace.len(),
                    id.as_ptr(),
                    id.len(),
                )
            },
            "DeleteResultProto",
            "DeleteResultProto",
        )
    }
    /// Original nativeDeleteByQuery: the same engine performs query deletion;
    /// its result buffer remains owned until proto decoding/error reporting returns.
    pub fn delete_by_query(&self, spec: &search::SearchSpecProto,
        return_deleted_document_info: bool) -> Result<document::DeleteByQueryResultProto> {
        let pointer = self.pointer()?;
        let bytes = encode(spec)?;
        decode(unsafe { native_icing_delete_by_query(pointer, bytes.as_ptr(), bytes.len(),
            return_deleted_document_info) }, "DeleteResultProto", "DeleteResultProto")
    }
    /// Same original get language boundary when the Java caller retains String
    /// code units. A14's actual four-byte pairs, non-short NUL and bad surrogates
    /// are preserved rather than lost through a Rust String conversion.
    pub fn get_utf16(
        &self,
        namespace: &[u16],
        id: &[u16],
        spec: &search::GetResultSpecProto,
    ) -> Result<document::GetResultProto> {
        let pointer = self.pointer()?;
        let bytes = encode(spec)?;
        let namespace = jni_text_utf16(namespace)?;
        let id = jni_text_utf16(id)?;
        decode(
            unsafe {
                native_icing_get(
                    pointer,
                    namespace.as_ptr(),
                    namespace.len(),
                    id.as_ptr(),
                    id.len(),
                    bytes.as_ptr(),
                    bytes.len(),
                )
            },
            "GetResultProto",
            "GetResultProto",
        )
    }
    /// Same original delete language boundary without normalizing id code units.
    pub fn delete_utf16(
        &self,
        namespace: &[u16],
        id: &[u16],
    ) -> Result<document::DeleteResultProto> {
        let pointer = self.pointer()?;
        let namespace = jni_text_utf16(namespace)?;
        let id = jni_text_utf16(id)?;
        decode(
            unsafe {
                native_icing_delete(
                    pointer,
                    namespace.as_ptr(),
                    namespace.len(),
                    id.as_ptr(),
                    id.len(),
                )
            },
            "DeleteResultProto",
            "DeleteResultProto",
        )
    }
}
impl Drop for IcingSearchEngine {
    fn drop(&mut self) {
        self.close();
    }
}

trait ResultProto: Message {
    fn internal() -> Self;
}
macro_rules! result_proto {
    ($($kind:path),+ $(,)?) => { $(impl ResultProto for $kind {
        fn internal() -> Self {
            let mut result = Self::new();
            result.mut_status().set_code(native_icing_proto::status::StatusProto_Code::INTERNAL);
            result
        }
    })+ };
}
result_proto!(
    initialize::InitializeResultProto,
    schema::GetSchemaResultProto,
    document::GetAllNamespacesResultProto,
    storage::StorageInfoResultProto,
    schema::SetSchemaResultProto,
    document::PutResultProto,
    persist::PersistToDiskResultProto,
    reset::ResetResultProto,
    optimize::GetOptimizeInfoResultProto,
    optimize::OptimizeResultProto,
    document::GetResultProto,
    search::SearchResultProto,
    document::DeleteResultProto,
    document::DeleteByQueryResultProto
);
fn jni_text(value: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(value.len());
    for byte in value.bytes() {
        if byte == 0 {
            bytes.extend_from_slice(&[0xc0, 0x80]);
        } else {
            bytes.push(byte);
        }
    }
    bytes
}
fn jni_code(value: &[u16], index: &mut usize) -> u32 {
    let first = u32::from(value[*index]);
    *index += 1;
    if (0xd800..=0xdbff).contains(&first)
        && *index < value.len()
        && (0xdc00..=0xdfff).contains(&u32::from(value[*index]))
    {
        let low = u32::from(value[*index]);
        *index += 1;
        0x10000 + ((first - 0xd800) << 10) + (low - 0xdc00)
    } else {
        first
    }
}
fn jni_text_utf16(value: &[u16]) -> Result<Vec<u8>> {
    // GetStringUTFChars allocates the actual encoded byte count plus its final
    // NUL, not a worst-case UTF-16 capacity which can fail unnecessarily.
    let mut index = 0;
    let mut count = 0usize;
    while index < value.len() {
        let width = match jni_code(value, &mut index) {
            1..=0x7f => 1,
            0..=0x7ff => 2,
            0x800..=0xffff => 3,
            _ => 4,
        };
        count = count
            .checked_add(width)
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    }
    let capacity = count
        .checked_add(1)
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut index = 0;
    while index < value.len() {
        let code = jni_code(value, &mut index);
        match code {
            1..=0x7f => bytes.push(code as u8),
            0..=0x7ff => {
                bytes.extend_from_slice(&[(0xc0 | (code >> 6)) as u8, (0x80 | (code & 0x3f)) as u8])
            }
            0x800..=0xffff => bytes.extend_from_slice(&[
                (0xe0 | (code >> 12)) as u8,
                (0x80 | ((code >> 6) & 0x3f)) as u8,
                (0x80 | (code & 0x3f)) as u8,
            ]),
            _ => bytes.extend_from_slice(&[
                (0xf0 | (code >> 18)) as u8,
                (0x80 | ((code >> 12) & 0x3f)) as u8,
                (0x80 | ((code >> 6) & 0x3f)) as u8,
                (0x80 | (code & 0x3f)) as u8,
            ]),
        }
    }
    bytes.push(0);
    // The existing C++ language boundary takes an explicit length. Preserve
    // the resident terminal zero but exclude it from that String's contents.
    bytes.truncate(count);
    Ok(bytes)
}
fn decode<T: ResultProto>(bytes: Bytes, null_name: &str, proto_name: &str) -> Result<T> {
    if bytes.out_of_memory {
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    if bytes.data.is_null() {
        // Original IcingSearchEngineUtils maps native parse-null to INTERNAL;
        // allocation failure instead retains the actual OOM Throwable.
        native_log_output::error_record(
            0,
            "IcingSearchEngineUtils",
            &format!("Received null {null_name} from native."),
        );
        return Ok(T::internal());
    }
    let data = unsafe { std::slice::from_raw_parts(bytes.data, bytes.length) };
    match T::parse_from_bytes(data) {
        Ok(result) => Ok(result),
        Err(error) => {
            let error = native_protobuf_lite_error::invalid_protocol_buffer(&error)?;
            unsafe {
                native_log_output::write_exception_utf16(
                    0,
                    6,
                    &"IcingSearchEngineUtils".to_utf16_vec(),
                    &format!("Error parsing {proto_name}.")
                        .to_utf16_vec(),
                    error.readout(),
                )?;
            }
            Ok(T::internal())
        }
    }
}
