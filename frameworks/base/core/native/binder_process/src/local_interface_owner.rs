// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Framework Binder local-interface attachment, shared across Native images.
//! Generated Stub attachments do not rename the underlying AIDL Binder. The untagged token
//! constructor also lives here; unrelated public Binder operations remain unimplemented.

#[cfg(not(native_framework_libcore))]
extern crate self as native_framework_binder;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;

mod local_interface_abi;
#[cfg(target_os = "android")]
mod constructor_owner;
mod blocking;
mod heavy_hitter;
#[cfg(native_framework_libcore)]
mod calling_identity;
#[cfg(native_framework_libcore)]
mod object_reference;
#[cfg(native_framework_libcore)]
pub use calling_identity::{
    BinderCallingIdentity, calling_uid, clear_calling_identity, restore_calling_identity,
};
#[cfg(native_framework_libcore)]
pub(crate) use object_reference::{binder_from_object_reference, object_reference};
pub use blocking::set_warn_on_blocking;
pub use heavy_hitter::disable_heavy_hitter_watcher;
#[cfg(native_framework_libcore)]
use binder::{SpIBinder, StatusCode};
use local_interface_abi::{LocalView, Release};
use std::{any::Any, ffi::c_void, sync::{Arc, Weak}};

struct Record {
    plain_binder: bool,
    #[cfg(target_os = "android")]
    logical: Option<Arc<constructor_owner::LogicalBinder>>,
    // Binder() subclass's original local object, not an IInterface attachment.
    // No Binder backreference: its own canonical Binder retains this field.
    #[cfg(target_os = "android")]
    declaration: Option<native_binder_constructor_abi::Declaration>,
    // None is the original untagged ActivityRecord.Token, never a local interface.
    descriptor: Option<Vec<u8>>,
    context: *mut c_void,
    table: *const c_void,
    release: Option<Release>,
    // This same Token member contains Weak<T>, not a Weak to an adapter object. Arc only
    // preserves the member if attachInterface replaces the immutable local-interface view.
    activity_record_weak: Option<Arc<dyn Any + Send + Sync>>,
    // Original UriPermissionOwner.ExternalToken nonstatic-inner owner member. Unlike the
    // ActivityRecord.Token member this is strong; the ExternalToken is the outward root.
    #[cfg(target_os = "android")]
    uri_permission_owner: Option<Arc<dyn UriPermissionOwnerExternalToken>>,
    // Last: even the declaration's final foreign release returns before this root.
    #[cfg(target_os = "android")]
    logical_source: Option<native_application_abi::Reference>,
}
// The attaching owner guarantees thread-safe callbacks and owns their image/context until
// release. No Rust object layout, trait object or allocator crosses this ABI.
unsafe impl Send for Record {}
unsafe impl Sync for Record {}
impl Drop for Record {
    fn drop(&mut self) {
        if let Some(release) = self.release { unsafe { release(self.context) }; }
        // Dropping the Token member releases only its original Weak, never Activity.finish.
    }
}

extern "C" {
    fn native_framework_binder_new_token_impl() -> *mut c_void;
    fn native_framework_binder_local_store(binder: *mut c_void, record: *const c_void) -> bool;
    fn native_framework_binder_local_acquire(binder: *mut c_void) -> *const c_void;
}

/// Initializes the original ActivityRecord.Token private Weak after WindowToken super.
/// No interface is attached, descriptor changed, or strong ActivityRecord root introduced.
///
/// # Safety
/// binder borrows the original live untagged Token in this process. Call once, during its
/// constructor before publication, using the same platform-resident T for init and lookup.
pub unsafe fn init_activity_record_token_weak<T: ?Sized + Send + Sync + 'static>(
    binder: *mut c_void, weak: Weak<T>,
) -> bool {
    let previous = native_framework_binder_local_acquire(binder);
    if !previous.is_null() {
        let previous = Arc::from_raw(previous.cast::<Record>());
        if !previous.plain_binder || previous.descriptor.is_some()
            || previous.activity_record_weak.is_some() { return false; }
    }
    let record = Arc::new(Record {
        plain_binder: false,
        #[cfg(target_os = "android")]
        logical: None,
        #[cfg(target_os = "android")]
        logical_source: None,
        #[cfg(target_os = "android")]
        declaration: None,
        descriptor: None, context: std::ptr::null_mut(), table: std::ptr::null(),
        release: None, activity_record_weak: Some(Arc::new(weak)),
        #[cfg(target_os = "android")]
        uri_permission_owner: None,
    });
    // The existing owner store consumes this Record on both success and rejection.
    native_framework_binder_local_store(binder, Arc::into_raw(record).cast())
}

/// Original forToken cast failure, distinct from an expired valid Token.
/// The caller owns the original Slog.w/ClassCastException report at its original boundary.
#[derive(Debug)]
pub struct ActivityRecordTokenWrongClass;

/// Upgrades that same private Weak without a descriptor query or Task-tree lookup.
/// Wrong-class is Err for the original warning; a valid Token with a dead Weak is Ok(None).
/// The independent forTokenLocked root-Task filter belongs to its original caller.
///
/// # Safety
/// binder is live for this synchronous borrow; T is the exact platform init projection.
pub unsafe fn upgrade_activity_record_token_weak<T: ?Sized + Send + Sync + 'static>(
    binder: *mut c_void,
) -> Result<Option<Arc<T>>, ActivityRecordTokenWrongClass> {
    let raw = native_framework_binder_local_acquire(binder);
    if raw.is_null() { return Err(ActivityRecordTokenWrongClass); }
    let record = Arc::from_raw(raw.cast::<Record>());
    let member = record.activity_record_weak.as_ref().ok_or(ActivityRecordTokenWrongClass)?;
    let weak = member.downcast_ref::<Weak<T>>().ok_or(ActivityRecordTokenWrongClass)?;
    Ok(weak.upgrade())
}

/// Creates the original untagged Binder token. The caller adopts its one native reference.
/// Default dump/shell transactions remain explicit unfinished operations, not BBinder fallbacks.
/// # Safety
/// A nonnull declaration borrows its same-version original object/code metadata.
/// Nonnull logical_out is writable uninitialized Reference storage; success transfers
/// one logical holder there, otherwise the result transfers its native peer or CF.
// API: C:android.os.Binder#<init>()
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_framework_binder_new_token(
    declaration:*const native_binder_constructor_abi::Declaration,
    logical_out:*mut native_application_abi::Reference,
) -> native_binder_constructor_abi::Result {
    if !logical_out.is_null() {
        let holder = constructor_owner::LogicalBinder::plain(declaration.as_ref().cloned());
        logical_out.write(constructor_owner::logical_reference(holder));
        return native_binder_constructor_abi::Result { binder: std::ptr::null_mut(), failure: std::ptr::null_mut() };
    }
    match constructor_owner::LogicalBinder::plain(declaration.as_ref().cloned()).materialize() {
        Ok(binder) => {
            extern "C" { fn AIBinder_incStrong(value:*mut binder::unstable_api::AIBinder); }
            let raw = binder.as_raw();
            AIBinder_incStrong(raw);
            native_binder_constructor_abi::Result { binder: raw.cast(), failure: std::ptr::null_mut() }
        },
        Err(failure) => native_binder_constructor_abi::Result {
            binder: std::ptr::null_mut(), failure: failure.into_owned_handle() },
    }
}

/// Original Binder() constructor with the original construction failure.
#[cfg(native_framework_libcore)]
pub fn new_plain_token() -> Result<SpIBinder, native_handler_runtime::CallbackFailure> {
    constructor_owner::LogicalBinder::plain(None).materialize()
}

/// Original platform token constructor used by status-based Rust callers.
#[cfg(native_framework_libcore)]
pub fn new_binder_token() -> Result<SpIBinder, StatusCode> {
    new_plain_token().map_err(|_| StatusCode::NO_MEMORY)
}

/// Original allowBlocking on this retained Binder.
#[cfg(native_framework_libcore)]
pub fn allow_blocking(binder: &SpIBinder) {
    unsafe { blocking::native_framework_binder_allow_blocking(binder.as_raw().cast()) };
}
// The existing host-only plain-token ABI has no Application/SDK declaration.
// API: C:android.os.Binder#<init>()
#[cfg(not(target_os="android"))]
#[no_mangle]
pub extern "C" fn native_framework_binder_new_token()->*mut c_void {
    new_plain_token_handle()
}

/// Same-platform constructor leaf for the same original Binder() token owner.
/// Transfers the one native reference; the mature C++ allocation remains unchanged.
pub fn new_plain_token_handle() -> *mut c_void {
    #[cfg(target_os = "android")]
    { new_plain_token_declared(None) }
    #[cfg(not(target_os = "android"))]
    unsafe {
        let binder = native_framework_binder_new_token_impl();
        if !binder.is_null() {
            let record = Arc::new(Record { plain_binder: true, descriptor: None,
                context: std::ptr::null_mut(), table: std::ptr::null(), release: None,
                activity_record_weak: None,
                #[cfg(target_os = "android")]
                uri_permission_owner: None });
            native_framework_binder_local_store(binder, Arc::into_raw(record).cast());
        }
        binder
    }
}

#[cfg(target_os = "android")]
fn new_plain_token_declared(declaration:Option<&native_binder_constructor_abi::Declaration>)->*mut c_void{
    unsafe{
        let binder=native_framework_binder_new_token_impl();
        if !binder.is_null(){
            let record=Arc::new(Record{plain_binder:declaration.is_none(),declaration:declaration.cloned(),
                logical:None,logical_source:None,
                descriptor:None,context:std::ptr::null_mut(),table:std::ptr::null(),release:None,
                activity_record_weak:None,uri_permission_owner:None});
            native_framework_binder_local_store(binder,Arc::into_raw(record).cast());
        }
        binder
    }
}
/// Same original native peer and its holder/source, installed before publishing
/// the peer in the holder's weak cache. No object registry or interface is added.
#[cfg(target_os = "android")]
unsafe fn store_logical_peer(peer:&binder::SpIBinder,
    logical:Arc<constructor_owner::LogicalBinder>,source:Option<native_application_abi::Reference>) {
    let declaration=logical.declaration();
    let record=Arc::new(Record { plain_binder:logical.is_plain(),logical:Some(logical),
        logical_source:source,declaration,descriptor:None,context:std::ptr::null_mut(),
        table:std::ptr::null(),release:None,activity_record_weak:None,uri_permission_owner:None });
    native_framework_binder_local_store(peer.as_raw().cast(),Arc::into_raw(record).cast());
}
#[cfg(target_os = "android")]
fn materialize_plain_logical(logical:Arc<constructor_owner::LogicalBinder>,
    source:Option<native_application_abi::Reference>) -> Result<binder::SpIBinder,native_handler_runtime::CallbackFailure> {
    unsafe {
        let raw=native_framework_binder_new_token_impl();
        let Some(peer)=binder::unstable_api::new_spibinder(raw.cast()) else {
            return Err(native_throwable_sdk::out_of_memory_failure());
        };
        store_logical_peer(&peer,logical,source);
        Ok(peer)
    }
}
/// Materializes/promotes this constructor-issued logical Binder at the real
/// native transport boundary. The cache and all lifetime state stay in Frame.
#[cfg(target_os = "android")]
pub use constructor_owner::{binder_from_logical,new_attached_logical,new_attached_logical_resident,PlatformBinderWeak};
/// Local Binder round trip to the same logical holder, never another allocation.
#[cfg(target_os = "android")]
pub fn logical_from_binder(peer:&binder::SpIBinder)->Option<native_application_abi::Reference> {
    let raw=unsafe{native_framework_binder_local_acquire(peer.as_raw().cast())};
    if raw.is_null(){return None;}
    let record=unsafe{Arc::from_raw(raw.cast::<Record>())};
    record.logical.as_ref().map(|value|constructor_owner::logical_reference(value.clone()))
}
/// Same original subclass after a local Binder reference/Parcel round trip.
/// A remote proxy or other Binder class has no local APP declaration. This
/// borrows the original Binder holder, not a process-wide object table.
#[cfg(target_os = "android")]
pub fn local_object_declaration(binder:&binder::SpIBinder)->Option<native_binder_constructor_abi::Declaration>{
    let raw=unsafe{native_framework_binder_local_acquire(binder.as_raw().cast())};
    if raw.is_null(){return None;}
    let record=unsafe{Arc::from_raw(raw.cast::<Record>())};
    record.declaration.clone()
}

/// Queries the actual attachment on a local Binder. The caller's native peer keeps the
/// original APP code alive while it checks the returned interface's concrete owner.
/// # Safety
/// The native peer and descriptor are borrowed, and output is writable on success.
// API: M:android.os.Binder#queryLocalInterface(String)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_binder_sdk_query_local_interface(peer: *mut c_void,
    descriptor: *const u8, length: usize, output: *mut native_application_abi::Reference) -> bool {
    let raw = native_framework_binder_local_acquire(peer);
    if raw.is_null() { return false; }
    let record = Arc::from_raw(raw.cast::<Record>());
    let descriptor = if length == 0 { &[] } else { std::slice::from_raw_parts(descriptor, length) };
    let Some(logical) = &record.logical else { return false; };
    if !logical.has_interface_descriptor(descriptor) { return false; }
    let Some(declaration) = &record.declaration else { return false; };
    output.write(declaration.object.clone());
    true
}

/// Constructor-issued fact on the same original Binder holder. Neither a
/// remote proxy nor a local subclass is classified from its descriptor.
#[cfg(target_os = "android")]
pub fn is_original_plain_binder(binder: &binder::SpIBinder) -> bool {
    let raw = unsafe { native_framework_binder_local_acquire(binder.as_raw().cast()) };
    if raw.is_null() { return false; }
    unsafe { Arc::from_raw(raw.cast::<Record>()).plain_binder }
}

/// The original ExternalToken's finite outer-owner projection. This is a same-platform Rust
/// interface, not Any/TypeId, a descriptor, a new C/APP protocol or a class registry. The selected
/// original LocalService receiver removes all URI filters from this same owner's permission
/// sets; non-null filter operations are not projected as a second generic dispatch interface.
#[cfg(target_os = "android")]
pub trait UriPermissionOwnerExternalToken: Send + Sync {
    /// Original removeUriPermission(null, mode, null, USER_ALL), preserving its same owner.
    fn remove_all_uri_permissions(&self, mode: u32)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

/// Allocates the original untagged UriPermissionOwner.ExternalToken and its strong outer
/// member in the existing Binder holder. No descriptor, local interface or registry is added.
/// The caller consumes the freshly constructed owner's sole outward root here; it must not
/// place the returned Binder back into that owner and introduce an Arc/Binder ownership cycle.
#[cfg(target_os = "android")]
pub fn new_uri_permission_owner_token(owner: Arc<dyn UriPermissionOwnerExternalToken>)
    -> Option<binder::SpIBinder> {
    unsafe {
        let raw = native_framework_binder_new_token_impl();
        let binder = binder::unstable_api::new_spibinder(raw.cast())?;
        let record = Arc::new(Record {
            plain_binder: false, descriptor: None, context: std::ptr::null_mut(),
            logical:None,logical_source:None,
            declaration: None,
            table: std::ptr::null(), release: None, activity_record_weak: None,
            uri_permission_owner: Some(owner),
        });
        // The mature holder consumes Record on either outcome; dropping binder on rejection
        // releases its original native reference. Successful callers receive that same Binder.
        if !native_framework_binder_local_store(raw, Arc::into_raw(record).cast()) {
            return None;
        }
        Some(binder)
    }
}

/// Original instanceof ExternalToken/getOwner, from the same resident constructor projection.
/// The synchronous owned result protects the actual outer through the receiver's return.
#[cfg(target_os = "android")]
pub fn uri_permission_owner_from_token(binder: &binder::SpIBinder)
    -> Option<Arc<dyn UriPermissionOwnerExternalToken>> {
    let raw = unsafe { native_framework_binder_local_acquire(binder.as_raw().cast()) };
    if raw.is_null() { return None; }
    let record = unsafe { Arc::from_raw(raw.cast::<Record>()) };
    record.uri_permission_owner.clone()
}

/// # Safety
/// Record is a live owned or borrowed reference created in this shared image.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_local_record_retain(record: *const c_void) {
    Arc::increment_strong_count(record.cast::<Record>());
}
/// # Safety
/// Consumes one owned record reference. Provider release must not unwind across the ABI.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_local_record_release(record: *const c_void) {
    Arc::decrement_strong_count(record.cast::<Record>());
}
/// # Safety
/// Binder and descriptor are borrowed for this call. Context/table are thread safe and remain
/// valid through release, which consumes context exactly once, including rejected attachment.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_attach_local(binder: *mut c_void,
    descriptor: *const u8, length: usize, context: *mut c_void, table: *const c_void,
    release: Release) -> bool {
    let descriptor = if length == 0 { &[] }
        else { std::slice::from_raw_parts(descriptor, length) };
    attach_local(binder, descriptor, context, table, release)
}

unsafe fn attach_local(binder: *mut c_void, descriptor: &[u8], context: *mut c_void,
    table: *const c_void, release: Release) -> bool {
    // attachInterface replaces only interface fields, not the Token's independent Weak.
    let raw = native_framework_binder_local_acquire(binder);
    let previous = if raw.is_null() { None } else { Some(Arc::from_raw(raw.cast::<Record>())) };
    let activity_record_weak = previous.as_ref().and_then(|record| record.activity_record_weak.clone());
    #[cfg(target_os = "android")]
    let declaration=previous.as_ref().and_then(|record|record.declaration.clone());
    #[cfg(target_os = "android")]
    let logical=previous.as_ref().and_then(|record|record.logical.clone());
    #[cfg(target_os = "android")]
    let logical_source=previous.as_ref().and_then(|record|record.logical_source.clone());
    #[cfg(target_os = "android")]
    let uri_permission_owner = previous.as_ref().and_then(|record| record.uri_permission_owner.clone());
    let record = Arc::new(Record { plain_binder: false, descriptor: Some(descriptor.to_vec()), context, table,
        #[cfg(target_os = "android")]
        declaration,
        #[cfg(target_os = "android")]
        logical,
        #[cfg(target_os = "android")]
        logical_source,
        release: Some(release), activity_record_weak,
        #[cfg(target_os = "android")]
        uri_permission_owner });
    native_framework_binder_local_store(binder, Arc::into_raw(record).cast())
}

/// Attaches the original generated Stub's local interface.
///
/// # Safety
/// The descriptor selects the supplied table type. Context and table must
/// support cross-thread use and stay live through release. Release consumes
/// the context once, including rejection, and must not unwind or keep a
/// strong backreference to this Binder.
#[cfg(native_framework_libcore)]
pub unsafe fn attach_interface(binder: &SpIBinder, descriptor: &str, context: *mut c_void,
    table: *const c_void, release: Release) -> bool {
    unsafe { attach_local(binder.as_raw().cast(), descriptor.as_bytes(), context, table, release) }
}

// The caller keeps the underlying Binder live through acquisition.
unsafe fn query_local(binder: *mut c_void, descriptor: &[u8]) -> Option<Arc<Record>> {
    let raw = unsafe { native_framework_binder_local_acquire(binder) };
    if raw.is_null() {
        return None;
    }
    let record = unsafe { Arc::from_raw(raw.cast::<Record>()) };
    (record.descriptor.as_deref() == Some(descriptor)).then_some(record)
}

/// Original queryLocalInterface result with its immutable attachment retained.
#[cfg(native_framework_libcore)]
pub struct LocalInterface {
    // Release the provider while its original Binder still lives.
    record: Arc<Record>,
    _binder: SpIBinder,
}

#[cfg(native_framework_libcore)]
impl LocalInterface {
    /// Finds the attached interface using the original descriptor.
    pub fn query(binder: &SpIBinder, descriptor: &str) -> Option<Self> {
        let record = unsafe { query_local(binder.as_raw().cast(), descriptor.as_bytes()) }?;
        Some(Self { record, _binder: binder.clone() })
    }

    /// The paired provider context, valid through this retained interface.
    pub fn context(&self) -> *mut c_void {
        self.record.context
    }

    /// # Safety
    /// T is the table type attached by the provider under this descriptor.
    pub unsafe fn table<T>(&self) -> &T {
        unsafe { &*self.record.table.cast::<T>() }
    }
}
/// # Safety
/// Binder and descriptor are borrowed; the returned lease must be released once. Its context
/// and table are borrowed until then. The client must also retain its original Binder reference.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_query_local(binder: *mut c_void,
    descriptor: *const u8, length: usize) -> LocalView {
    let descriptor = if length == 0 { &[] }
        else { std::slice::from_raw_parts(descriptor, length) };
    if let Some(record) = query_local(binder, descriptor) {
        let context = record.context;
        let table = record.table;
        return LocalView { lease: Arc::into_raw(record).cast(), context, table };
    }
    LocalView { lease: std::ptr::null(), context: std::ptr::null_mut(), table: std::ptr::null() }
}
