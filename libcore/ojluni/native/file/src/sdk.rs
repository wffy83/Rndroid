// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure java.io.File API transport. The original File/UnixFileSystem owns paths and operations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_throwable_print_abi::BorrowedException;
use native_throwable_text_abi::Description;
use native_throwable_reference_sdk as throwable;
use std::ffi::c_void;

/// Original owned File operation failure, described and released by its actual producer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FailureReference {
    /// Opaque producer-owned error graph, not a Rust enum.
    pub data: *mut c_void,
    /// Final producer release, present only for a live failure.
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
    /// Copies only the original description, retaining its producer allocation release.
    pub description: unsafe extern "C" fn(*const c_void) -> Description,
    /// Actual borrowed Throwable metadata, or explicitly unavailable.
    pub readout: BorrowedException,
    /// Original category: zero success, two policy, three allocation, four I/O, five null, six initialization.
    pub status: i32,
    /// Original RuntimeException membership, not inferred from text.
    pub runtime_exception: u8,
    /// Original errno for the Rust I/O adapter, zero when unavailable.
    pub errno: i32,
}
/// Keeps a complete original File/stream failure alive in this consumer.
pub struct Failure(FailureReference, bool);
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}
impl Failure {
    /// Adopts one producer error without reading its private payload.
    /// # Safety
    /// Reference transfers a single live producer-owned failure and resident callbacks.
    pub unsafe fn from_owned(reference: FailureReference) -> Self { Self(reference, false) }
    /// Borrows the producer view; its payload and readout remain protected by this lease.
    pub fn as_reference(&self) -> &FailureReference { &self.0 }
    /// Transfers this complete failure to a synchronous File API completion.
    pub fn into_owned_reference(self) -> FailureReference {
        let reference = self.0;
        std::mem::forget(self);
        reference
    }
    /// Constructs the original OutOfMemoryError only at an actual allocation failure point.
    /// A failed constructor keeps its own completion, rather than becoming an OOME success.
    pub fn out_of_memory() -> Self { Self::constructed(throwable::out_of_memory(), 3) }
    /// Constructs the original NullPointerException at the caller's actual dereference point.
    /// This does not invoke File(null) or create any pathname/filesystem side effects.
    pub fn null_pointer() -> Self { Self::constructed(throwable::null_pointer(), 5) }
    fn constructed(result: Result<throwable::Throwable, throwable::Failure>, status: i32) -> Self {
        let (original, status) = match result {
            Ok(value) => (ConstructorError::Throwable(value), status),
            Err(error) => (ConstructorError::Completion(error), 1),
        };
        let readout = original.readout();
        Self(FailureReference { data: Box::into_raw(Box::new(original)).cast(),
            release: Some(release_constructor_error), description: constructor_error_description,
            readout, status, runtime_exception: u8::from(!readout.context.is_null()
                && readout.operations.runtime_exception), errno: 0 }, true)
    }
    /// Original category at the producer's actual failure branch.
    pub fn status(&self) -> i32 { self.0.status }
    /// Original RuntimeException membership.
    pub fn is_runtime_exception(&self) -> bool { self.0.runtime_exception != 0 }
    /// Borrows the same Throwable while this complete producer error stays alive.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        (!self.0.readout.context.is_null()).then_some(self.0.readout)
    }
    /// Gets the original exact UTF-16 message; release remains with its allocation producer.
    pub fn description(&self) -> Description { unsafe { (self.0.description)(self.0.data) } }
    /// Original IOException membership.
    pub fn is_io(&self) -> bool { self.0.status == 4 }
    /// Original OutOfMemoryError membership.
    pub fn is_oom(&self) -> bool { self.0.status == 3 }
    /// Original Native array-length adapter failure; this is not a VM allocation dependency.
    pub fn array_length() -> Self {
        Self(FailureReference { data: std::ptr::null_mut(), release: None,
            description: array_length_description, readout: BorrowedException::UNAVAILABLE,
            status: 3, runtime_exception: 0, errno: 0 }, false)
    }
    /// Original FileDescriptor.sync false outcome: the shared SyncFailedException,
    /// or its original failed constructor completion, without an errno/cause.
    pub fn sync_failed() -> Self {
        const MESSAGE: &[u16] = &[115, 121, 110, 99, 32, 102, 97, 105, 108, 101, 100];
        Self::constructed(throwable::sync_failed_message(Some(MESSAGE)), 4)
    }
    /// Original I/O error carrier, retaining the whole producer error as its source.
    pub fn into_io(self) -> std::io::Error {
        let kind = if self.0.errno == 0 { std::io::ErrorKind::Other } else {
            std::io::Error::from_raw_os_error(self.0.errno).kind()
        };
        std::io::Error::new(kind, self)
    }
    /// Original policy/Throwable ownership at a typed uncaught boundary.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        let Some(readout) = self.exception_readout() else { return Err(self); };
        let error = self.0;
        std::mem::forget(self);
        Ok(native_thread_abi::UncaughtFailure { error: native_thread_abi::Failure {
            payload: error.data, destroy: error.release, describe: None },
            thread_death: readout.operations.thread_death, print_stack: None, readout })
    }
}
impl Drop for Failure { fn drop(&mut self) { if let Some(release) = self.0.release { unsafe { release(self.0.data) }; } } }
impl std::fmt::Display for Failure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.1 {
            return unsafe { (*self.0.data.cast::<ConstructorError>()).fmt(output) };
        }
        let description = self.description();
        if let Some(class) = description.class_name() {
            output.write_str(class)?;
            if let Some(message) = description.message() { write!(output, ": {}", String::from_utf16_lossy(message))?; }
            Ok(())
        } else { write!(output, "Native File operation failure (status {})", self.0.status) }
    }
}
impl std::fmt::Debug for Failure { fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, output) } }
impl std::error::Error for Failure {}
/// Error completion from an original input or output stream operation.
#[repr(C)]
pub struct StreamFailureReference {
    /// Owns the original producer failure.
    pub failure: FailureReference,
    /// Transfers the failure payload into its original uncaught transport, when available.
    pub into_uncaught: Option<unsafe extern "C" fn(*mut c_void) -> native_thread_abi::UncaughtFailure>,
}

/// Original stream failure retained with its actual diagnostics and Throwable lease.
pub struct StreamFailure {
    original: Failure,
    into_uncaught: Option<unsafe extern "C" fn(*mut c_void) -> native_thread_abi::UncaughtFailure>,
    stream_class: &'static str,
}
impl StreamFailure {
    /// Adopts the single completion and its associated transfer operation.
    /// # Safety
    /// The original stream owner transferred this live failure and its resident operations.
    pub unsafe fn from_owned(reference: StreamFailureReference, stream_class: &'static str) -> Self {
        Self {
            original: unsafe { Failure::from_owned(reference.failure) },
            into_uncaught: reference.into_uncaught,
            stream_class,
        }
    }

    /// The stream's Native array size gate, before it enters the owner.
    pub fn array_length(stream_class: &'static str) -> Self {
        Self { original: Failure::array_length(), into_uncaught: None, stream_class }
    }

    /// Preserves the original File SDK error at a caller already using that API.
    pub fn into_failure(self) -> Failure { self.original }

    /// Original IOException catch membership at the stream failure point.
    pub fn is_io(&self) -> bool { self.original.is_io() }

    /// Borrow the original Throwable metadata while the stream failure remains owned.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        self.into_uncaught.map(|_| self.original.as_reference().readout)
    }

    /// Transfers the exact original owned failure, including its printing operation.
    pub fn into_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        let Some(transfer) = self.into_uncaught else { return Err(self); };
        let reference = self.original.into_owned_reference();
        Ok(unsafe { transfer(reference.data) })
    }

    /// Adapts the original stream failure to Rust I/O without changing its Android category.
    pub fn into_io(self) -> std::io::Error { std::io::Error::new(std::io::ErrorKind::Other, self) }
}
impl std::fmt::Display for StreamFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use std::fmt::Write;
        let text = self.original.description().text();
        if text.code != 0 {
            return write!(out, "{} diagnostic unavailable ({})", self.stream_class, text.code);
        }
        let units = if text.length == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(text.units, text.length) }
        };
        let result = char::decode_utf16(units.iter().copied()).try_for_each(|unit| match unit {
            Ok(character) => out.write_char(character),
            Err(error) => write!(out, "\\u{:04x}", error.unpaired_surrogate()),
        });
        unsafe { native_throwable_text_abi::native_throwable_text_release(text); }
        result
    }
}
impl std::fmt::Debug for StreamFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, out) }
}
impl std::error::Error for StreamFailure {}

// A constructor completion owns the original CoreOj reference, including any failure capsule.
// Neither the borrowed readout nor its payload is independently destroyed by this adapter.
enum ConstructorError { Throwable(throwable::Throwable), Completion(throwable::Failure) }
impl ConstructorError {
    fn readout(&self) -> BorrowedException {
        match self { Self::Throwable(value) => value.readout(), Self::Completion(error) => error.readout() }
    }
}
impl std::fmt::Display for ConstructorError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Throwable(value) => value.fmt(output), Self::Completion(error) => error.fmt(output) }
    }
}
// API: C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), C:java.io.SyncFailedException#<init>(String)
unsafe extern "C" fn release_constructor_error(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<ConstructorError>()));
}
// API: C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), C:java.io.SyncFailedException#<init>(String)
unsafe extern "C" fn constructor_error_description(data: *const c_void) -> Description {
    (*data.cast::<ConstructorError>()).readout().root()
        .map_or_else(|| Description::failed(1), |root| (*root.description).duplicate())
}
// API: M:java.io.InputStream#read(byte[])
unsafe extern "C" fn array_length_description(_: *const c_void) -> Description {
    Description::owned_utf16("java.lang.OutOfMemoryError", None)
}
/// Original pathname-construction failure, retaining the same producer graph.
#[derive(Debug)]
pub enum PathError {
    /// Original File constructor null argument.
    Null(Failure),
    /// Original pathname allocation failure.
    Allocation(Failure),
    /// Original shared user.dir/configuration failure.
    Initialization(Failure),
}
impl std::fmt::Display for PathError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Null(error) | Self::Allocation(error) | Self::Initialization(error) => error.fmt(output) }
    }
}
impl std::error::Error for PathError {}
/// Original File query failure, distinct from unavailable-directory/null list.
#[derive(Debug)]
pub enum QueryError {
    /// Original filesystem/policy/I/O outcome.
    FileSystem(Failure),
    /// Original result-array allocation outcome.
    Allocation(Failure),
}
impl QueryError {
    /// Borrows the actual policy producer; no replacement Throwable is created.
    pub fn policy_readout(&self) -> Option<BorrowedException> {
        match self { Self::FileSystem(error) if error.status() == 2 => error.exception_readout(), _ => None }
    }
    /// Transfers only an original policy failure at the caller's original boundary.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        match self { Self::FileSystem(error) if error.status() == 2 =>
            error.into_policy_uncaught().map_err(Self::FileSystem), _ => Err(self) }
    }
}
impl std::fmt::Display for QueryError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::FileSystem(error) | Self::Allocation(error) => error.fmt(output) }
    }
}
impl std::error::Error for QueryError {}
/// Original File operation failure.
#[derive(Debug)]
pub enum OperationError {
    /// Original path creation/resolution failure.
    Path(PathError),
    /// Original filesystem operation failure.
    FileSystem(QueryError),
}
impl From<PathError> for OperationError { fn from(error: PathError) -> Self { Self::Path(error) } }
impl From<QueryError> for OperationError { fn from(error: QueryError) -> Self { Self::FileSystem(error) } }
impl OperationError {
    /// Borrows the original Throwable of any retained File failure, without choosing a catch.
    /// Unknown producers remain unavailable; pathname failures are not policy or I/O errors.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self {
            Self::Path(PathError::Null(error) | PathError::Allocation(error)
                | PathError::Initialization(error))
            | Self::FileSystem(QueryError::FileSystem(error) | QueryError::Allocation(error)) =>
                error.exception_readout(),
        }
    }
    /// Transfers that same original Throwable at the caller's uncaught boundary.
    /// This preserves the original error variant if no producer readout is available.
    pub fn into_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        match self {
            Self::Path(PathError::Null(error)) => error.into_policy_uncaught()
                .map_err(|error| Self::Path(PathError::Null(error))),
            Self::Path(PathError::Allocation(error)) => error.into_policy_uncaught()
                .map_err(|error| Self::Path(PathError::Allocation(error))),
            Self::Path(PathError::Initialization(error)) => error.into_policy_uncaught()
                .map_err(|error| Self::Path(PathError::Initialization(error))),
            Self::FileSystem(QueryError::FileSystem(error)) => error.into_policy_uncaught()
                .map_err(|error| Self::FileSystem(QueryError::FileSystem(error))),
            Self::FileSystem(QueryError::Allocation(error)) => error.into_policy_uncaught()
                .map_err(|error| Self::FileSystem(QueryError::Allocation(error))),
        }
    }
    /// Borrows only an actual policy failure.
    pub fn policy_readout(&self) -> Option<BorrowedException> {
        match self { Self::FileSystem(error) => error.policy_readout(), _ => None }
    }
    /// Transfers the existing policy lease, not an inferred exception.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        match self { Self::FileSystem(error) => error.into_policy_uncaught().map_err(Self::FileSystem), _ => Err(self) }
    }
    /// Original RuntimeException catch membership.
    pub fn is_runtime_exception(&self) -> bool {
        match self { Self::Path(PathError::Null(error) | PathError::Allocation(error) | PathError::Initialization(error))
            | Self::FileSystem(QueryError::FileSystem(error) | QueryError::Allocation(error)) => error.is_runtime_exception() }
    }
    /// Original IOException membership.
    pub fn is_io(&self) -> bool {
        matches!(self, Self::FileSystem(QueryError::FileSystem(error)) if error.is_io())
    }
    /// Retains the original producer failure in the Rust I/O trait carrier.
    pub fn into_io(self) -> std::io::Error { std::io::Error::new(std::io::ErrorKind::Other, self) }
}
impl std::fmt::Display for OperationError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Path(error) => error.fmt(output), Self::FileSystem(error) => error.fmt(output) }
    }
}
impl std::error::Error for OperationError {}
impl From<PathError> for std::io::Error { fn from(error: PathError) -> Self { OperationError::from(error).into_io() } }
impl From<QueryError> for std::io::Error { fn from(error: QueryError) -> Self { OperationError::from(error).into_io() } }

/// Immutable UTF-16 borrow protected by its original object reference.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Producer-owned units, null only for a null String.
    pub units: *const u16,
    /// Exact original code-unit length.
    pub length: usize,
}
/// Original File object reference with producer-owned operations.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FileReference {
    /// Opaque original File instance.
    pub data: *const c_void,
    /// Retains the original instance.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one original reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Canonical File API table; no business layout is exposed.
    pub operations: *const FileOperations,
}
/// One File-producing API result.
#[repr(C)]
pub struct FileResult {
    /// Owned original File reference on success; null means the API's original null result.
    pub file: FileReference,
    /// Owned original failure or zero status for success.
    pub error: FailureReference,
}
/// Immutable directory-name array API result, released by the original producer.
#[repr(C)]
pub struct NamesReference {
    /// Opaque original File.list result.
    pub data: *mut c_void,
    /// Releases the original immutable result.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Borrows the requested original UTF-16 name.
    pub name: unsafe extern "C" fn(*const c_void, usize) -> Text,
    /// Original result size.
    pub count: usize,
}
/// Nullable File.list completion.
#[repr(C)]
pub struct NamesResult {
    /// Original array on success, or null data for the original null list.
    pub names: NamesReference,
    /// Original owned query failure.
    pub error: FailureReference,
}
/// Original fully materialized File.listFiles array, retaining every child in its producer.
#[repr(C)]
pub struct FilesReference {
    /// Opaque original array lease; null denotes the API's null result, not an empty array.
    pub data: *mut c_void,
    /// Releases the array's references in the same producer.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Transfers a retained reference to the same already-constructed child at this index.
    pub file: unsafe extern "C" fn(*const c_void, usize) -> FileReference,
    /// Exact original ordered array length.
    pub count: usize,
}
/// Nullable File.listFiles completion, never a substitute File.list/name query.
#[repr(C)]
pub struct FilesResult {
    /// Entire original array on success, or null data for the original null result.
    pub files: FilesReference,
    /// Original owned query or construction failure.
    pub error: FailureReference,
}
/// Actual File methods on the producer instance. Each table entry is tied to a real File API.
#[repr(C)]
pub struct FileOperations {
    /// File.getPath.
    pub path: unsafe extern "C" fn(*const c_void) -> Text,
    /// File.getName.
    pub name: unsafe extern "C" fn(*const c_void) -> Text,
    /// File.exists.
    pub exists: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.canRead.
    pub can_read: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.length.
    pub length: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.getUsableSpace.
    pub usable_space: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.getTotalSpace.
    pub total_space: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.mkdir.
    pub mkdir: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.createNewFile.
    pub create_new_file: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.delete.
    pub delete: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.renameTo.
    pub rename: unsafe extern "C" fn(*const c_void, *const FileReference, *mut i64) -> FailureReference,
    /// File.getCanonicalFile.
    pub canonical: unsafe extern "C" fn(*const c_void) -> FileResult,
    /// File.mkdirs.
    pub mkdirs: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.list.
    pub list: unsafe extern "C" fn(*const c_void) -> NamesResult,
    /// File.getAbsoluteFile.
    pub absolute: unsafe extern "C" fn(*const c_void) -> FileResult,
    /// File.getParentFile.
    pub parent: unsafe extern "C" fn(*const c_void) -> FileResult,
    /// File.isFile.
    pub is_file: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.isDirectory.
    pub is_directory: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.lastModified.
    pub last_modified: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference,
    /// File.listFiles, materialized completely before any child is exposed to the caller.
    pub list_files: unsafe extern "C" fn(*const c_void) -> FilesResult,
}
extern "C" {
    fn native_file_sdk_new(path: *const u16, length: usize) -> FileResult;
    fn native_file_sdk_new_child(parent: *const FileReference, child: *const u16, length: usize) -> FileResult;
}
/// An original immutable File, not a copied UnixFileSystem client.
pub struct FilePath(FileReference);
unsafe impl Send for FilePath {}
unsafe impl Sync for FilePath {}
impl FilePath {
    /// Original File(String), preserving null and exact UTF-16.
    pub fn new(path: Option<&[u16]>) -> Result<Self, PathError> {
        Self::created(unsafe { native_file_sdk_new(path.map_or(std::ptr::null(), <[u16]>::as_ptr),
            path.map_or(0, <[u16]>::len)) })
    }
    fn created(result: FileResult) -> Result<Self, PathError> {
        if result.error.status == 0 { Ok(Self(result.file)) } else {
            let error = unsafe { Failure::from_owned(result.error) };
            Err(match error.status() { 3 => PathError::Allocation(error), 5 => PathError::Null(error),
                _ => PathError::Initialization(error) })
        }
    }
    /// Borrows this retained original object's API descriptor.
    pub fn as_reference(&self) -> &FileReference { &self.0 }
    /// Retains an already constructed original File, without normalizing or
    /// constructing a second pathname object at a Context result boundary.
    ///
    /// # Safety
    /// The non-null producer-issued reference and its canonical operations must
    /// remain live until retain returns; this view releases that retained lease.
    pub unsafe fn from_borrowed_reference(reference: &FileReference) -> Self {
        (reference.retain)(reference.data);
        Self(*reference)
    }
    /// Original File(File,String), resolved only by the producer.
    pub fn child(&self, name: Option<&[u16]>) -> Result<Self, PathError> {
        Self::created(unsafe { native_file_sdk_new_child(&self.0, name.map_or(std::ptr::null(), <[u16]>::as_ptr),
            name.map_or(0, <[u16]>::len)) })
    }
    fn table(&self) -> &FileOperations { unsafe { &*self.0.operations } }
    fn text(&self, call: unsafe extern "C" fn(*const c_void) -> Text) -> &[u16] {
        let text = unsafe { call(self.0.data) };
        if text.length == 0 { &[] } else { unsafe { std::slice::from_raw_parts(text.units, text.length) } }
    }
    /// Exact original File.getPath, protected by this reference.
    pub fn as_utf16(&self) -> &[u16] { self.text(self.table().path) }
    /// Exact original File.getName.
    pub fn name(&self) -> &[u16] { self.text(self.table().name) }
    fn query(&self, call: unsafe extern "C" fn(*const c_void, *mut i64) -> FailureReference) -> Result<i64, QueryError> {
        let mut value = 0;
        let error = unsafe { call(self.0.data, &mut value) };
        if error.status == 0 { Ok(value) } else { Err(QueryError::FileSystem(unsafe { Failure::from_owned(error) })) }
    }
    /// Delegates the original File.exists API without moving its policy/invalid-path gates.
    pub fn exists(&self) -> Result<bool, QueryError> {
        self.query(self.table().exists).map(|value| value != 0)
    }
    /// Delegates the original File.can_read API without moving its policy/invalid-path gates.
    pub fn can_read(&self) -> Result<bool, QueryError> {
        self.query(self.table().can_read).map(|value| value != 0)
    }
    /// Delegates the original File.length API without moving its policy/invalid-path gates.
    pub fn length(&self) -> Result<i64, QueryError> {
        self.query(self.table().length)
    }
    /// Delegates the original File.usable_space API without moving its policy/invalid-path gates.
    pub fn usable_space(&self) -> Result<i64, QueryError> {
        self.query(self.table().usable_space)
    }
    /// Delegates the original File.total_space API without moving its policy/invalid-path gates.
    pub fn total_space(&self) -> Result<i64, QueryError> {
        self.query(self.table().total_space)
    }
    /// Delegates the original File.mkdir API without moving its policy/invalid-path gates.
    pub fn mkdir(&self) -> Result<bool, QueryError> {
        self.query(self.table().mkdir).map(|value| value != 0)
    }
    /// Delegates the original File.create_new_file API without moving its policy/invalid-path gates.
    pub fn create_new_file(&self) -> Result<bool, QueryError> {
        self.query(self.table().create_new_file).map(|value| value != 0)
    }
    /// Delegates the original File.delete API without moving its policy/invalid-path gates.
    pub fn delete(&self) -> Result<bool, QueryError> {
        self.query(self.table().delete).map(|value| value != 0)
    }
    /// Delegates the original File.is_file API without moving its policy/invalid-path gates.
    pub fn is_file(&self) -> Result<bool, QueryError> {
        self.query(self.table().is_file).map(|value| value != 0)
    }
    /// Delegates the original File.is_directory API without moving its policy/invalid-path gates.
    pub fn is_directory(&self) -> Result<bool, QueryError> {
        self.query(self.table().is_directory).map(|value| value != 0)
    }
    /// Delegates the original File.last_modified API without moving its policy/invalid-path gates.
    pub fn last_modified(&self) -> Result<i64, QueryError> {
        self.query(self.table().last_modified)
    }
    /// Original File.renameTo with the retained target instance.
    pub fn rename_to(&self, target: &Self) -> Result<bool, QueryError> {
        let mut value = 0;
        let error = unsafe { (self.table().rename)(self.0.data, &target.0, &mut value) };
        if error.status == 0 { Ok(value != 0) } else { Err(QueryError::FileSystem(unsafe { Failure::from_owned(error) })) }
    }
    /// Original File.mkdirs, retaining each original operation/partial effect.
    pub fn mkdirs(&self) -> Result<bool, OperationError> {
        let mut value = 0;
        let error = unsafe { (self.table().mkdirs)(self.0.data, &mut value) };
        if error.status == 0 { Ok(value != 0) } else {
            Err(OperationError::FileSystem(QueryError::FileSystem(unsafe { Failure::from_owned(error) })))
        }
    }
    /// Original File.getAbsoluteFile, without consumer-side property lookup/normalization.
    pub fn absolute_file(&self) -> Result<Self, PathError> { Self::created(unsafe { (self.table().absolute)(self.0.data) }) }
    /// Original File.getCanonicalFile, preserving its IOException and path-resolution branches.
    pub fn canonical_file(&self) -> Result<Self, OperationError> {
        let result = unsafe { (self.table().canonical)(self.0.data) };
        if result.error.status == 0 { Ok(Self(result.file)) } else {
            Err(OperationError::FileSystem(QueryError::FileSystem(unsafe { Failure::from_owned(result.error) })))
        }
    }
    /// Original File.getParentFile, including its null result.
    pub fn parent_file(&self) -> Result<Option<Self>, PathError> {
        let result = unsafe { (self.table().parent)(self.0.data) };
        if result.error.status != 0 { return Self::created(result).map(Some); }
        Ok((!result.file.data.is_null()).then(|| Self(result.file)))
    }
    /// Original File.list, preserving null/empty distinction, order and producer errors.
    pub fn list(&self) -> Result<Option<Query>, QueryError> {
        let result = unsafe { (self.table().list)(self.0.data) };
        if result.error.status != 0 { return Err(QueryError::FileSystem(unsafe { Failure::from_owned(result.error) })); }
        Ok((!result.names.data.is_null()).then(|| Query(result.names)))
    }
    /// Original File.listFiles, preserving null, empty and the complete original child order.
    pub fn list_files(&self) -> Result<Option<Vec<Self>>, QueryError> {
        let result = unsafe { (self.table().list_files)(self.0.data) };
        if result.error.status != 0 {
            let error = unsafe { Failure::from_owned(result.error) };
            return Err(if error.status() == 3 { QueryError::Allocation(error) }
                else { QueryError::FileSystem(error) });
        }
        if result.files.data.is_null() { return Ok(None); }
        struct Array(FilesReference);
        impl Drop for Array {
            fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
        }
        let array = Array(result.files);
        let mut files = Vec::new();
        files.try_reserve_exact(array.0.count)
            .map_err(|_| QueryError::Allocation(Failure::out_of_memory()))?;
        for index in 0..array.0.count {
            files.push(Self(unsafe { (array.0.file)(array.0.data, index) }));
        }
        Ok(Some(files))
    }
    /// Unicode Native caller ingress, never a lossy pathname conversion.
    pub fn from_native_path(path: &std::path::Path) -> std::io::Result<Self> {
        let path = path.to_str().ok_or_else(|| std::io::Error::new(
            std::io::ErrorKind::InvalidInput, "File caller path is not a Unicode string"))?;
        Self::new(Some(&path.to_utf16_vec())).map_err(|error| OperationError::from(error).into_io())
    }
}
impl Clone for FilePath { fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) } }
impl Drop for FilePath { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; } }
impl std::fmt::Debug for FilePath {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { output.debug_tuple("FilePath").field(&self.as_utf16()).finish() }
}
/// Original File.list array lease, never an independently recreated directory query.
pub struct Query(NamesReference);
unsafe impl Send for Query {}
unsafe impl Sync for Query {}
/// Immutable list size retained with the same original result.
pub struct QueryView {
    /// Number of original directory entries.
    pub count: usize,
}
impl Query {
    /// Original immutable list metadata.
    pub fn view(&self) -> QueryView { QueryView { count: self.0.count } }
    /// Original ordered name, borrowed under this result's lease.
    pub fn name(&self, index: usize) -> Option<&[u16]> {
        let value = unsafe { (self.0.name)(self.0.data, index) };
        if value.units.is_null() { None } else if value.length == 0 { Some(&[]) }
        else { Some(unsafe { std::slice::from_raw_parts(value.units, value.length) }) }
    }
}
impl Drop for Query { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; } }
