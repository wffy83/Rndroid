// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder's resident construction/attachment carrier. NDK Binder retains the one object;
//! immutable class metadata is process-lifetime, as for generated NDK classes. APP callbacks
//! are never stored in that class and no service state is cached here.
use binder::{SpIBinder, binder_impl::BorrowedParcel};
use binder::unstable_api::{AIBinder, AParcel};
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes, Declaration, Implementation, Method, Result as ConstructorResult};
use crate::native_framework_binder_dispatch_owner as dispatch;
use native_handler_runtime::CallbackFailure;
use std::{ffi::{c_char, c_void, CString}, sync::{Arc, Mutex}};

// Original libbinder_ndk entry points. Its private bindgen crate stays private; use
// Binder's existing exported opaque object types and never dereference the class.
// Signatures follow binder_ibinder.h and binder_ibinder_platform.h exactly.
extern "C" {
    fn AIBinder_Class_define(descriptor: *const c_char,
        create: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
        destroy: Option<unsafe extern "C" fn(*mut c_void)>,
        transact: Option<unsafe extern "C" fn(*mut AIBinder, u32, *const AParcel, *mut AParcel) -> i32>)
        -> *mut c_void;
    fn AIBinder_new(class: *const c_void, context: *mut c_void) -> *mut AIBinder;
    fn AIBinder_getUserData(binder: *mut AIBinder) -> *mut c_void;
    fn AIBinder_setRequestingSid(binder: *mut AIBinder, requesting_sid: bool);
    fn AIBinder_incStrong(binder: *mut AIBinder);
    // ABI-INTEROP: AIBinder_toPlatformBinder
    fn native_framework_binder_peer_weak_new(binder:*mut AIBinder)->*mut c_void;
    // ABI-INTEROP: AIBinder_fromPlatformBinder
    fn native_framework_binder_peer_weak_promote(weak:*const c_void)->*mut AIBinder;
    // ABI-INTEROP: Binder_destroy
    fn native_framework_binder_peer_weak_delete(weak:*mut c_void);
}

// original IBinder / weak / JavaBBinderHolder cache / replacement or holder
// destruction. The language capsule replaces AIBinder_Weak's allocation; it
// holds no NDK wrapper and no strong peer/source/LogicalBinder backreference.
// All capsule access is under the logical holder's existing cache mutex.
struct NativePeerWeak(std::ptr::NonNull<c_void>);
// Mature libbinder weak refs are thread-safe; the private owning capsule moves
// only as part of that mutex-protected holder. No Rust service state moves here.
unsafe impl Send for NativePeerWeak {}
impl NativePeerWeak {
    fn new(peer:&SpIBinder)->Option<Self>{
        std::ptr::NonNull::new(unsafe{native_framework_binder_peer_weak_new(peer.as_raw())}).map(Self)
    }
    fn promote(&self)->Option<SpIBinder>{
        unsafe{binder::unstable_api::new_spibinder(native_framework_binder_peer_weak_promote(self.0.as_ptr()))}
    }
}
impl Drop for NativePeerWeak{
    fn drop(&mut self){unsafe{native_framework_binder_peer_weak_delete(self.0.as_ptr());}}
}

/// Weak reference to the platform IBinder behind an NDK view, matching the Java Binder object
/// a WeakHashMap key refers to. An NDK view can be destroyed while its platform Binder lives
/// on (for example while another process holds it), so a view weak reference is not a key.
pub struct PlatformBinderWeak(NativePeerWeak);
impl PlatformBinderWeak {
    /// Weak reference to `binder`'s platform object; None if no platform peer exists.
    pub fn new(binder: &SpIBinder) -> Option<Self> { NativePeerWeak::new(binder).map(Self) }
    /// A view of the same platform Binder while it is alive.
    pub fn promote(&self) -> Option<SpIBinder> { self.0.promote() }
}

#[derive(Clone, Eq, PartialEq)]
struct MethodMetadata { code: u32, name: Vec<u8>, trace: Vec<u8> }
struct Class {
    pointer: usize,
    descriptor: Vec<u8>,
    binder_class: Vec<u8>,
    methods: Vec<MethodMetadata>,
}
static CLASSES: Mutex<Vec<Arc<Class>>> = Mutex::new(Vec::new());

struct AttachedBinder {
    // Declared first: foreign destruction finishes before the independent root.
    logical: Arc<LogicalBinder>,
    class: Arc<Class>,
    // Actual enclosing-owner root: the Frame-issued Application for APP callbacks,
    // or the same SS service for a resident Stub. Never a base Context or fake code lease.
    // The independent outer root survives the foreign destructor's complete return.
    source: Option<Reference>,
}

struct Attachment {
    implementation: Implementation,
    descriptor: Vec<u8>,
    binder_class: Vec<u8>,
    methods: Vec<MethodMetadata>,
    requesting_sid: bool,
}
// Generated Framework Stub metadata, with permanently resident operations and
// a weak enclosing capture. Every published peer still acquires its true owner.
// This is not the APP Declaration C contract or a code-less APP permission.
struct ResidentDeclaration {
    object: Reference,
    source_root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
}
/// Binder's original logical holder. No native peer exists until a real native
/// Binder/Parcel boundary asks for it. Its cache is weak, as in JavaBBinderHolder.
/// The declaration may strongly retain callback metadata, never its enclosing
/// Android object: that object's strong source belongs to each published peer.
pub(crate) struct LogicalBinder {
    attachment: Option<Attachment>,
    declaration: Option<Declaration>,
    resident: Option<ResidentDeclaration>,
    source: Option<Reference>,
    // Cache the real platform peer, not its shorter-lived NDK view. Parcel and
    // other original Binder roots must keep this same native peer promotable.
    native: Mutex<Option<NativePeerWeak>>,
}
// The constructor owns one originally thread-safe implementation. All metadata
// is immutable; the native peer is accessed only under its original holder lock.
unsafe impl Send for LogicalBinder {}
unsafe impl Sync for LogicalBinder {}
impl Drop for LogicalBinder {
    fn drop(&mut self) {
        if let Some(attachment) = &self.attachment {
            unsafe { (attachment.implementation.release)(attachment.implementation.context); }
        }
        // declaration and independent code remain live throughout foreign release.
    }
}
impl LogicalBinder {
    pub(crate) fn plain(declaration: Option<Declaration>) -> Arc<Self> {
        Arc::new(Self { attachment: None, source: None,
            declaration, resident: None, native: Mutex::new(None) })
    }
    pub(crate) fn declaration(&self) -> Option<Declaration> { self.declaration.clone() }
    pub(crate) fn has_interface_descriptor(&self, descriptor: &[u8]) -> bool {
        self.attachment.as_ref().is_some_and(|attachment| attachment.descriptor == descriptor)
    }
    pub(crate) fn is_plain(&self) -> bool { self.attachment.is_none() && self.declaration.is_none() }
    fn root(&self) -> Result<Option<Reference>, CallbackFailure> {
        if let Some(resident) = &self.resident {
            let mut output = std::mem::MaybeUninit::uninit();
            let failure = unsafe { (resident.source_root)(resident.object.as_ptr(), output.as_mut_ptr()) };
            if !failure.is_null() {
                return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
            }
            return Ok(Some(unsafe { output.assume_init() }));
        }
        if let Some(declaration) = &self.declaration {
            if let Some(root) = declaration.source_root {
                let mut output = std::mem::MaybeUninit::uninit();
                let failure = unsafe { root(declaration.object.as_ptr(), output.as_mut_ptr()) };
                if !failure.is_null() {
                    return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
                }
                return Ok(Some(unsafe { output.assume_init() }));
            }
        }
        Ok(self.source.clone())
    }
    pub(super) fn materialize(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        // No owner callback or source acquisition is performed under the holder lock.
        let root = self.root()?;
        let class = if let Some(attachment) = &self.attachment {
            Some(unsafe { class_for(attachment.descriptor.clone(), attachment.binder_class.clone(),
                attachment.methods.clone()) }?)
        } else { None };
        let mut cache = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer) = cache.as_ref().and_then(NativePeerWeak::promote) {
            drop(cache);
            drop(root);
            return Ok(peer);
        }
        let result = if let Some(class) = class {
            let source = root.clone();
            let object = Box::into_raw(Box::new(AttachedBinder {
                logical: self.clone(), class: class.clone(), source }));
            let raw = unsafe { AIBinder_new(class.pointer as *const c_void, object.cast()) };
            if raw.is_null() {
                // Rejected userdata must retire only after the cache guard is gone.
                drop(cache);
                let object = unsafe { Box::from_raw(object) };
                let failure = native_throwable_sdk::out_of_memory_failure();
                drop(object);
                return Err(failure);
            }
            unsafe { AIBinder_setRequestingSid(raw,
                self.attachment.as_ref().unwrap().requesting_sid); }
            Ok(unsafe { binder::unstable_api::new_spibinder(raw) }.unwrap())
        } else {
            super::materialize_plain_logical(self.clone(), root.clone())
        };
        match result {
            Ok(peer) => {
                // Store the same local declaration for same-process Binder casts.
                // Attached userdata already retains the same holder and full root.
                if self.attachment.is_some() {
                    unsafe { super::store_logical_peer(&peer, self.clone(), root.clone()); }
                }
                let Some(weak) = NativePeerWeak::new(&peer) else {
                    // Retire the published peer/record/source outside the
                    // holder data loan, including on capsule allocation failure.
                    drop(cache);
                    drop(peer);
                    drop(root);
                    return Err(native_throwable_sdk::out_of_memory_failure());
                };
                let retired = cache.replace(weak);
                drop(cache);
                drop(retired);
                drop(root);
                Ok(peer)
            },
            Err(failure) => {
                drop(cache);
                Err(failure)
            },
        }
    }
}

pub(crate) fn logical_reference(value: Arc<LogicalBinder>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain_logical, release_logical, native_application_abi::ReferenceClass::LOGICAL_BINDER) }
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_logical(data:*const c_void) {
    Arc::<LogicalBinder>::increment_strong_count(data.cast());
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_logical(data:*const c_void) {
    drop(Arc::<LogicalBinder>::from_raw(data.cast()));
}
/// Same original holder; legal only for a constructor-issued logical reference.
pub fn binder_from_logical(value:&Reference) -> Result<SpIBinder,CallbackFailure> {
    if !value.has_class(native_application_abi::ReferenceClass::LOGICAL_BINDER) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "Binder logical-holder issuer mismatch")));
    }
    let holder = unsafe { Arc::from_raw({ retain_logical(value.as_ptr()); value.as_ptr().cast::<LogicalBinder>() }) };
    holder.materialize()
}

/// Original same-platform Binder superclass plus attachInterface metadata.
/// Only immutable metadata and the original implementation enter this logical
/// object. Native publication remains in binder_from_logical.
/// # Safety
/// implementation owns one Send+Sync callback; declaration contains an inward
/// enclosing edge and a correctly paired complete outward-root callback.
pub unsafe fn new_attached_logical(implementation:Implementation,source:Option<&Reference>,
    descriptor:&[u8],binder_class:&[u8],methods:&[Method],requesting_sid:bool,
    declaration:Option<&Declaration>)->Reference {
    logical_reference(Arc::new(LogicalBinder {
        attachment:Some(Attachment{implementation,descriptor:descriptor.to_vec(),
            binder_class:binder_class.to_vec(),methods:methods.iter().map(|method|MethodMetadata{
                code:method.code,name:bytes(method.name),trace:bytes(method.trace)}).collect(),
            requesting_sid}),declaration:declaration.cloned(),resident:None,source:source.cloned(),
        native:Mutex::new(None),
    }))
}

/// Same generated Framework Stub holder with process-resident platform
/// operations. The published peer retains its actual enclosing owner, not
/// a Context/object/no-op used as an artificial image-code lease.
/// # Safety
/// Implementation, object retain/release and root operations are permanently
/// resident Framework/system-server code, never unloadable APP callbacks.
/// Object is the real immutable generated metadata with an inward/weak enclosing
/// capture. source_root initializes one owned SAME owner's full outward root on
/// success, or returns an owned CF without initializing output. No callback unwinds.
pub unsafe fn new_attached_logical_resident(implementation:Implementation,object:&Reference,
    source_root:unsafe extern "C" fn(*const c_void,*mut Reference)->*mut c_void,
    descriptor:&[u8],binder_class:&[u8],methods:&[Method],requesting_sid:bool)->Reference {
    logical_reference(Arc::new(LogicalBinder {
        attachment:Some(Attachment{implementation,descriptor:descriptor.to_vec(),
            binder_class:binder_class.to_vec(),methods:methods.iter().map(|method|MethodMetadata{
                code:method.code,name:bytes(method.name),trace:bytes(method.trace)}).collect(),
            requesting_sid}),declaration:None,
        resident:Some(ResidentDeclaration{object:object.clone(),source_root}),source:None,
        native:Mutex::new(None),
    }))
}

unsafe fn bytes(value: Bytes) -> Vec<u8> {
    if value.length == 0 { Vec::new() }
    else { std::slice::from_raw_parts(value.data, value.length).to_vec() }
}
// ABI-EXISTING: AIBinder_Class_onCreate
unsafe extern "C" fn create(context: *mut c_void) -> *mut c_void { context }
// ABI-EXISTING: AIBinder_Class_onDestroy
unsafe extern "C" fn destroy(context: *mut c_void) { drop(Box::from_raw(context.cast::<AttachedBinder>())); }

extern "C" {
    fn native_framework_binder_dispatch_install_header_hooks(class: *const c_void,
        before: extern "C" fn(u32, *const c_void, *mut c_void, u32, *mut c_void) -> *mut c_void,
        context_kind: u8);
}
// The resident C++ pre-header ingress replaces JavaBBinder's call into the same
// Binder execution scope before original interface-token validation.
// ABI-INTEROP: JavaBBinder
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, context: *mut c_void) -> *mut c_void {
    let class = CLASSES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter().find(|class| class.pointer == context as usize).cloned();
    let Some(class) = class else { return std::ptr::null_mut(); };
    let Some(method) = class.methods.iter().find(|method| method.code == code) else {
        return std::ptr::null_mut();
    };
    unsafe { dispatch::native_framework_binder_dispatch_owner_preopen(
        method.trace.as_ptr(), method.trace.len(), class.binder_class.as_ptr(),
        class.binder_class.len(), method.name.as_ptr(), method.name.len(), code as i32, flags) }
}
// ABI-EXISTING: AIBinder_Class_onTransact
unsafe extern "C" fn transact(binder: *mut AIBinder, code: u32,
    data: *const AParcel, reply: *mut AParcel) -> i32 {
    let object = &*AIBinder_getUserData(binder).cast::<AttachedBinder>();
    // This independent outer lease also covers every foreign callback and its escaping failure.
    // NDK owns the object throughout the call; neither service→Binder strong cycles nor local
    // Rust casts to an APP Bn wrapper are needed.
    let source = object.source.clone();
    let Some(method) = object.class.methods.iter().find(|method| method.code == code) else {
        return binder::StatusCode::UNKNOWN_TRANSACTION as i32;
    };
    let class = &object.class;
    let session = dispatch::native_framework_binder_dispatch_owner_begin(
        method.trace.as_ptr(), method.trace.len(), class.binder_class.as_ptr(),
        class.binder_class.len(), method.name.as_ptr(), method.name.len(), code as i32);
    if dispatch::native_framework_binder_dispatch_owner_mode(session) == 3 {
        // The original observer failed before the APP's onTransact. The existing NDK
        // completion retains the same Session/payload and restores identity before report.
        dispatch::native_framework_binder_dispatch_owner_end(session);
        return binder::StatusCode::UNKNOWN_TRANSACTION as i32;
    }
    let mut status = 0;
    let mut completed = true;
    let implementation = &object.logical.attachment.as_ref().unwrap().implementation;
    let failure = (implementation.on_transact)(implementation.context, code,
        data.cast(), reply.cast(), &mut status);
    if !failure.is_null() {
        completed = false;
        let original = CallbackFailure::from_owned_handle(failure);
        let mut reply = BorrowedParcel::from_raw(reply);
        match dispatch::recover_attached_failure(session, original, reply.as_mut()) {
            Ok(dispatch::OriginalSyncReply::Written) => completed = true,
            Ok(dispatch::OriginalSyncReply::Escaped(error)) => status = error as i32,
            Err(original) => {
                // The selected NDK header ingress owns the failure through the outer report.
                match dispatch::escape_original_sync_failure(session, original) {
                    Ok(dispatch::OriginalSyncReply::Escaped(error)) => status = error as i32,
                    Ok(dispatch::OriginalSyncReply::Written) => { status = 0; completed = true; },
                    Err(original) => {
                        crate::native_log_output::error(crate::native_log_output::MAIN, "Binder",
                            &format!("Native Binder ingress contract lost: {original}"));
                        std::process::abort();
                    },
                }
            }
        }
    }
    if completed {
        let request = BorrowedParcel::from_raw(data.cast_mut()).expect("NDK ingress request");
        let response = BorrowedParcel::from_raw(reply).expect("NDK ingress reply");
        dispatch::native_framework_binder_dispatch_owner_finish(
            session, data.cast(), request.get_data_size(), response.get_data_size());
    }
    // An uncaught Error/unknown or unencodable synchronous failure must leave this live
    // pre-header scope to the real NDK completion hook. end marks fatal_after_finally;
    // completion then uses the original Parcels and reports after restoring identity.
    // The retained original carries its independent source lease through that whole return.
    dispatch::native_framework_binder_dispatch_owner_end(session);
    drop(source);
    status
}

unsafe fn class_for(descriptor: Vec<u8>, binder_class: Vec<u8>, methods: Vec<MethodMetadata>)
    -> std::result::Result<Arc<Class>, CallbackFailure> {
    let mut classes = CLASSES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(class) = classes.iter().find(|class| class.descriptor == descriptor
        && class.binder_class == binder_class && class.methods == methods) {
        return Ok(class.clone());
    }
    // Only the generated immutable descriptor is projected here. It is not an arbitrary
    // public String validation rule or an invented Java exception for a malformed receipt.
    let descriptor_c = CString::new(descriptor.clone()).map_err(CallbackFailure::new)?;
    let pointer = AIBinder_Class_define(descriptor_c.as_ptr(), Some(create), Some(destroy),
        Some(transact));
    if pointer.is_null() { return Err(native_throwable_sdk::out_of_memory_failure()); }
    native_framework_binder_dispatch_install_header_hooks(pointer.cast(), before_header, 1);
    let class = Arc::new(Class { pointer: pointer as usize, descriptor, binder_class, methods });
    classes.push(class.clone());
    Ok(class)
}

/// Constructs the same Binder superclass/attached IInterface carrier. Transfers implementation
/// on success AND failure; source and all metadata are borrowed synchronously.
/// # Safety
/// source is a live Frame-issued Application reference whose resident release operations keep
/// the supplying code loaded through final callback/destruction return. Implementation owns one
/// thread-safe callback object; spans and methods are readable immutable generated metadata.
// API: C:android.os.Binder#<init>(), M:android.os.Binder#attachInterface(android.os.IInterface,String)
#[no_mangle]
pub unsafe extern "C" fn native_binder_sdk_new_attached_rooted(implementation: Implementation,
    source: *const Reference, descriptor: Bytes, binder_class: Bytes,
    methods: *const Method, method_count: usize, requesting_sid: bool,
    declaration: *const Declaration, logical_out: *mut Reference) -> ConstructorResult {
    let source = source.as_ref();
    let reference = new_attached_logical(implementation,source,&bytes(descriptor),
        &bytes(binder_class),std::slice::from_raw_parts(methods,method_count),requesting_sid,
        declaration.as_ref());
    if !logical_out.is_null() {
        logical_out.write(reference);
        return ConstructorResult { binder: std::ptr::null_mut(), failure: std::ptr::null_mut() };
    }
    native_peer_result(&reference)
}

/// Export the original IInterface Binder through its logical holder.
///
/// # Safety
/// The pointer may be null or a live constructor-issued Reference for this call.
// API: M:android.os.IInterface#asBinder()
#[no_mangle]
pub unsafe extern "C" fn native_binder_sdk_as_binder(logical: *const Reference) -> ConstructorResult {
    match logical.as_ref() {
        Some(reference) => native_peer_result(reference),
        None => ConstructorResult {
            binder: std::ptr::null_mut(),
            failure: native_throwable_sdk::null_pointer_failure().into_owned_handle(),
        },
    }
}

fn native_peer_result(reference: &Reference) -> ConstructorResult {
    match binder_from_logical(reference) {
        Ok(binder) => {
            let raw = unsafe {
                let raw = binder.as_raw();
                AIBinder_incStrong(raw);
                raw
            };
            ConstructorResult { binder: raw.cast(), failure: std::ptr::null_mut() }
        },
        Err(failure) => ConstructorResult { binder: std::ptr::null_mut(),
            failure: failure.into_owned_handle() },
    }
}

