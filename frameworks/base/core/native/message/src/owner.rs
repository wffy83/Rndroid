// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Message.java
// Copyright (C) 2006 The Android Open Source Project

//! frameworks/base/core/java/android/os/Message.java.
//! One original Message owner, shared by Handler/MessageQueue/Looper and public handles.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_message;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output_java;
#[cfg(not(native_framework_libcore))]
extern crate native_time_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_window_session_client;

#[cfg(native_framework_libcore)]
use crate::native_message_abi;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{
    unstable_api::{new_spibinder, AIBinder, AsNative},
    SpIBinder,
};
pub use crate::native_bundle_object::BundleReference as Bundle;
use native_bundle_object_client::{Parcelable, ParcelableReference};
use native_handler_runtime::{CallbackFailure, Handler};
use native_message_abi::{ObjectToString, Scalars};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{
    any::Any,
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

const IN_USE: i32 = 1;
mod original_object;
mod message;
pub use message::{MessageCreator, MessageObjectCreator, MessageObjectReference, UID_NONE};
pub use original_object::capture_original_object;
const ASYNCHRONOUS: i32 = 2;
const FLAGS_TO_CLEAR_ON_COPY_FROM: i32 = IN_USE;
const MAX_POOL_SIZE: usize = 50;
#[derive(Debug)]
struct MissingRunnableClassMetadata;
impl std::fmt::Display for MissingRunnableClassMetadata {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: original Runnable class metadata for Message.toString")
    }
}
impl std::error::Error for MissingRunnableClassMetadata {}
static CHECK_RECYCLE: AtomicBool = AtomicBool::new(true);
// The original process-shared Message.sPoolSync. The callback pool keeps a
// reference to this SAME monitor; Message.obtain may recursively enter it.
static POOL_SYNC: Lazy<Arc<Monitor>> = Lazy::new(|| Arc::new(Monitor::new()));
/// Retains the original class-static lock as another reference to the same
/// process-shared monitor, not a second pool or a copied monitor identity.
pub fn pool_sync() -> Arc<Monitor> { Arc::clone(&POOL_SYNC) }

// Fixed storage represents the original bounded linked pool. Recycling an
// existing Message does not allocate a Vec or create a new failure point.
/// entries / member / cleared Message allocations only / next obtain or process teardown.
struct MessagePool { entries: [Option<Arc<Message>>; MAX_POOL_SIZE], size: usize }
static POOL: Lazy<Mutex<MessagePool>> = Lazy::new(|| Mutex::new(MessagePool {
    entries: std::array::from_fn(|_| None), size: 0,
}));

/// binding / member / same Handler identity and dispatch binding / target replacement or recycle.
/// root / outward loan / target's original queue while a public Message escapes / last outward
/// Message handle, replacement or recycle. Internal queue payloads use their existing queue root.
struct MessageTarget {
    #[cfg(target_os = "android")]
    binding: crate::native_handler_runtime_owner::MessageTargetBinding,
    #[cfg(not(target_os = "android"))]
    binding: Handler,
    // Only outward Message handles root the target's queue. The internal queued Message
    // retains the same Handler identity/dispatch binding without a queue -> target -> queue arc.
    root: Option<Handler>,
}
impl MessageTarget {
    unsafe fn from_owned(raw: *const c_void) -> Self {
        Self::new(Handler::from_owned_native_handle(raw))
    }
    fn new(root: Handler) -> Self {
        // Keep the incoming queue root until the Message's field lock decides whether this
        // is an outward reference. Do not consume the only root and subsequently promote it.
        #[cfg(target_os = "android")]
        let binding = unsafe {
            crate::native_handler_runtime_owner::MessageTargetBinding::from_public_handle(
                root.clone().into_owned_native_handle())
        };
        #[cfg(not(target_os = "android"))]
        let binding = root.clone();
        Self { binding, root: Some(root) }
    }
    fn rooted_handler(&self) -> Handler {
        if let Some(root) = &self.root { return root.clone(); }
        // An internal dispatch borrow is covered by its live queue. An outward Message
        // always has root above. Failure is an invalid lifetime, never an original null target.
        #[cfg(target_os = "android")]
        unsafe {
            Handler::from_owned_native_handle(self.binding.rooted_handle()
                .expect("Message target has an outward or active queue root"))
        }
        #[cfg(not(target_os = "android"))]
        { self.binding.clone() }
    }
    fn retain_root(&mut self) {
        if self.root.is_none() { self.root = Some(self.rooted_handler()); }
    }
}

/// data / member / same mutable Bundle / replacement, recycle or last Message release.
/// object / member / same arbitrary object and its resident code / replacement, recycle or release.
/// callback / member / same Runnable and its actual thread-bound owner / replacement or recycle.
/// target / member and outward loan / original Handler and queue / replacement or recycle.
/// reply_to / member / same Messenger IBinder / replacement, recycle or last Message release.
/// Original next is represented by the queue/pool's owned storage; it is detached at dequeue.
struct Fields {
    scalars: Scalars,
    data: Option<Bundle>,
    object: Option<Arc<MessageObject>>,
    callback: Option<Arc<dyn RustMessageCallback>>,
    target: Option<MessageTarget>,
    reply_to: Option<SpIBinder>,
    // Native ownership bookkeeping, not Message.flags or an Android-visible field. Pool and
    // queue Arc references do not increment it, and recycle must not erase existing handles.
    outward_references: usize,
}
impl Fields {
    fn retain_outward(&mut self) {
        if self.outward_references == 0 {
            if let Some(target) = &mut self.target { target.retain_root(); }
        }
        self.outward_references += 1;
    }
    fn rooted_target(&self) -> Option<Handler> {
        self.target.as_ref().map(MessageTarget::rooted_handler)
    }
}
/// Foreign.value / member / original Parcelable / last field or copied/returned object release.
/// Rust.value / member / original native object with resident code / same boundary.
enum MessageObject {
    Foreign { value: Parcelable, to_string: ObjectToString, identity: u64 },
    Rust { value: Arc<dyn RustMessageObject>, identity: u64 },
}
impl MessageObject {
    fn identity(&self) -> u64 {
        match self { Self::Foreign { identity, .. } | Self::Rust { identity, .. } => *identity }
    }
}

/// Original class-owned Message.obj, retained by this SAME Message field. Same-platform
/// class owners call directly. Handler's Android API fragment may retain an
/// original APP Object through its paired API descriptor; only that resident
/// Frame adapter implements this Rust trait, never a foreign APP Rust layout.
pub trait RustMessageObject: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn identity(&self) -> native_handler_runtime::ObjectToken;
    /// # Safety
    /// Caller obeys the actual class owner's invocation-thread/APP-source contract.
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Same class owner's Parcelable capability when it really implements
    /// Parcelable. None is a genuine non-Parcelable object; an unpaired known
    /// Parcelable must return its Native boundary failure, not pretend None.
    fn original_parcelable(&self)->Result<Option<Parcelable>,CallbackFailure>{Ok(None)}
}

/// Projects the Binder's canonical identity into a Message token. The caller retains the
/// same Binder throughout the lifetime of the token, including all queue comparisons.
pub fn binder_object_token(target: &SpIBinder) -> native_handler_runtime::ObjectToken {
    // The borrowed strong Binder retains the canonical owner during projection.
    unsafe {
        native_handler_runtime::ObjectToken::from_retained_binder_identity(
            native_binder_death::object_identity(target),
        )
    }
}

/// The existing Binder owner remains the sole identity/implementation owner.
/// This Message field keeps the SAME IBinder, never a Parcelable or APP box.
/// Binder / member / original Message.obj Binder / last field or outward object release.
struct BinderMessageObject(SpIBinder);
impl RustMessageObject for BinderMessageObject {
    fn as_any(&self) -> &dyn Any { self }
    fn identity(&self) -> native_handler_runtime::ObjectToken {
        binder_object_token(&self.0)
    }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        if let Some(value) = native_binder_death::binder_proxy_object_to_string_utf16(&self.0) {
            return Ok(Some(value));
        }
        // Query only the real local IWindow constructor/interface capability.
        // A matching descriptor alone is not a class proof or a fake proxy.
        if let Some(text) = crate::native_window_session_client::original_local_window_object_to_string(&self.0) {
            return text.map(Some);
        }
        #[cfg(target_os = "android")]
        if crate::native_framework_binder::is_original_plain_binder(&self.0) {
            return Ok(Some(native_binder_death::plain_binder_object_to_string_utf16(&self.0)));
        }
        // A descriptor does not prove a local Binder subclass or its override.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: local Binder subclass Message.obj.toString")))
    }
}

/// Original public Message.obj field, using its actual IBinder capability.
/// # Safety
/// Same live Message and nullable borrowed canonical AIBinder; not modified after send.
// API: F:android.os.Message#obj
#[no_mangle]
pub unsafe extern "C" fn native_message_sdk_set_binder_object(raw: *const c_void, binder: *mut AIBinder) {
    let value = if binder.is_null() { None } else {
        AIBinder_incStrong(binder);
        new_spibinder(binder).map(|binder| Arc::new(BinderMessageObject(binder)) as Arc<dyn RustMessageObject>)
    };
    set_rust_object(raw, value);
}
/// Original field read and same-IBinder cast for the paired OffsetHandler.
/// # Safety
/// A live Message borrows its actual nullable Object. Success transfers one Binder reference.
// API: F:android.os.Message#obj
#[no_mangle]
pub unsafe extern "C" fn native_message_sdk_binder_object(raw: *const c_void, output: *mut *mut AIBinder)
    -> *mut c_void {
    let value = message(raw).fields.lock().unwrap().object.clone();
    match value.as_deref() {
        None => { output.write(std::ptr::null_mut()); std::ptr::null_mut() },
        Some(MessageObject::Rust { value, .. }) => {
            if let Some(binder) = value.as_any().downcast_ref::<BinderMessageObject>() {
                let raw = binder.0.as_native().cast_mut(); AIBinder_incStrong(raw); output.write(raw);
                return std::ptr::null_mut();
            }
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Unpaired: Message.obj non-IBinder cast diagnostic")).into_owned_handle()
        },
        Some(MessageObject::Foreign { .. }) => CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "Unpaired: Message.obj Parcelable-to-IBinder cast diagnostic"))
            .into_owned_handle(),
    }
}

/// The actual original Runnable stored in Message.callback. Its resident
/// capability owns the original main-local object, never a copied closure.
/// The supplying code/source lives until invocation and final release return.
pub trait RustMessageCallback: Send + Sync {
    fn identity(&self) -> native_handler_runtime::CallbackToken;
    /// Original callback class metadata, used only by Message.toString. None
    /// explicitly retains an unpaired native producer, never a fake `what` branch.
    fn class_name_utf16(&self) -> Option<Vec<u16>>;
    /// # Safety
    /// Original Runnable owner and complete source, not cross-thread object access.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
}
/// Same original public Message reference, obtained from the ONE process pool.
/// Internal queue references never count as these outward API roots.
/// raw Message / outward loan / original allocation and current target / last handle release.
/// recycle clears the same allocation immediately; independent handles retain only that
/// allocation, never the old object, data or callback fields. Java GC release timing is
/// replaced by the last native owning reference, with explicit queue recycling unchanged.
pub struct ObtainedMessage(Arc<Message>);
impl ObtainedMessage {
    pub fn as_raw(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }

    /// Sends this Message through the original Handler at the supplied uptime.
    /// The sending reference is consumed, including when the queue is quitting.
    #[cfg(all(target_os = "android", native_framework_libcore))]
    pub(crate) fn send_at_time(self, handler: &crate::native_handler_runtime_owner::Handler,
        uptime: u64) -> Result<bool, CallbackFailure> {
        send_at_time(self.0.clone(), handler, uptime)
            .map_err(|error| unsafe { CallbackFailure::from_owned_handle(error.into_owned_runtime_handle()) })
    }

    /// Transfers the existing outward reference through the public Message SDK.
    pub(crate) fn into_raw(self) -> *const c_void {
        let outward = std::mem::ManuallyDrop::new(self);
        // Transfer the Arc and its registered outward root to the SDK.
        let original = unsafe { std::ptr::read(&outward.0) };
        Arc::into_raw(original).cast()
    }
}
impl Clone for ObtainedMessage {
    fn clone(&self) -> Self {
        let original = self.0.clone();
        original.fields.lock().unwrap().retain_outward();
        Self(original)
    }
}
impl Drop for ObtainedMessage {
    fn drop(&mut self) { self.0.release_outward(); }
}
/// Message.obtain followed by getPostMessage's SAME callback-field assignment.
/// Null callback remains null and dispatches the bound Handler's normal path.
pub fn obtain_with_callback(callback: Option<Arc<dyn RustMessageCallback>>) -> ObtainedMessage {
    let message = ObtainedMessage::obtain();
    message.set_callback(callback);
    message
}
/// Same callback allocation. An escaping reader owns this actual reference;
/// recycling the Message clears its field, not an independently retained result.
/// # Safety
/// Same live Message and actual Runnable capability's invocation-thread contract.
pub unsafe fn rust_callback(raw: *const c_void) -> Option<Arc<dyn RustMessageCallback>> {
    message(raw).fields.lock().unwrap().callback.clone()
}

/// # Safety
/// raw borrows a live Message. The sender obeys the original no-modification-after-send rule;
/// identity denotes the original object's allocation, not a new clone handle or wrapper.
pub unsafe fn set_rust_object(raw: *const c_void, value: Option<Arc<dyn RustMessageObject>>) {
    message(raw).replace_object(value.map(rust_message_object));
}
fn rust_message_object(value: Arc<dyn RustMessageObject>) -> Arc<MessageObject> {
    let identity = value.identity().as_raw();
    assert_ne!(identity, 0, "original object identity token");
    Arc::new(MessageObject::Rust { value, identity })
}

/// # Safety
/// raw borrows a live Message. The returned root is the original mObj reference and remains
/// valid across queue recycling; no callback or downcast runs under the extra field mutex.
pub unsafe fn rust_object(raw: *const c_void) -> Option<Arc<dyn RustMessageObject>> {
    let object = message(raw).fields.lock().unwrap().object.clone();
    match object.as_deref() {
        Some(MessageObject::Rust { value, .. }) => Some(Arc::clone(value)),
        _ => None,
    }
}

/// Original Message.writeToParcel's object check; the writer invokes this at mObj's original
/// position after writing what/arg1/arg2, not as a preflight before those Parcel side effects.
/// # Safety
/// raw borrows a live Message. This is not a remote Messenger codec/readiness claim.
pub unsafe fn object_for_parcel(raw: *const c_void) -> Result<Option<Parcelable>, CallbackFailure> {
    let object = message(raw).fields.lock().unwrap().object.clone();
    match object.as_deref() {
        None => Ok(None),
        Some(MessageObject::Foreign { value, .. }) => Ok(Some(value.clone())),
        Some(MessageObject::Rust { value, .. }) => match value.original_parcelable()?{
            Some(value)=>Ok(Some(value)),
            None=>Err(cannot_marshal_object()),
        },
    }
}
impl Default for Fields {
    fn default() -> Self {
        Self {
            scalars: Scalars {
                what: 0,
                arg1: 0,
                arg2: 0,
                sending_uid: UID_NONE,
                work_source_uid: UID_NONE,
                flags: 0,
                when: 0,
            },
            data: None,
            object: None,
            callback: None,
            target: None,
            reply_to: None,
            outward_references: 0,
        }
    }
}
struct Message {
    fields: Mutex<Fields>,
}
impl Message {
    fn new_outward() -> Arc<Self> {
        let mut fields = Fields::default();
        fields.retain_outward();
        Arc::new(Self { fields: Mutex::new(fields) })
    }

    fn scalars(&self) -> Scalars {
        self.fields.lock().unwrap().scalars
    }

    fn set_asynchronous(&self, value: bool) {
        let mut fields = self.fields.lock().unwrap();
        if value { fields.scalars.flags |= ASYNCHRONOUS; }
        else { fields.scalars.flags &= !ASYNCHRONOUS; }
    }

    fn object_identity(&self) -> u64 {
        self.fields.lock().unwrap().object.as_ref().map_or(0, |object| object.identity())
    }

    fn release_outward(&self) {
        let retired = {
            let mut fields = self.fields.lock().unwrap();
            assert_ne!(fields.outward_references, 0, "owned outward Message reference");
            fields.outward_references -= 1;
            if fields.outward_references == 0 {
                fields.target.as_mut().and_then(|target| target.root.take())
            } else {
                None
            }
        };
        // Dropping the queue root may destroy the queue and reenter this owner.
        drop(retired);
    }

    fn replace_target(&self, mut target: Option<MessageTarget>) {
        let (old, retired) = {
            let mut fields = self.fields.lock().unwrap();
            let retired = if fields.outward_references == 0 {
                target.as_mut().and_then(|target| target.root.take())
            } else {
                None
            };
            (std::mem::replace(&mut fields.target, target), retired)
        };
        drop((old, retired));
    }

    fn replace_callback(&self, callback: Option<Arc<dyn RustMessageCallback>>) {
        let old = std::mem::replace(&mut self.fields.lock().unwrap().callback, callback);
        drop(old);
    }

    fn replace_object(&self, object: Option<Arc<MessageObject>>) {
        let old = std::mem::replace(&mut self.fields.lock().unwrap().object, object);
        drop(old);
    }
}
unsafe fn message<'a>(raw: *const c_void) -> &'a Message {
    &*raw.cast::<Message>()
}
unsafe fn acquire(raw: *const c_void) -> Arc<Message> {
    Arc::increment_strong_count(raw.cast::<Message>());
    Arc::from_raw(raw.cast::<Message>())
}

// Same original Message object/pool and field lifecycle as the public Message enqueue path.
// This resident Framework binding uses direct Rust calls, not another C callback registration.
#[cfg(target_os = "android")]
/// Message / queue loan / same queued Message / dispatch recycling, remove, reject or quit.
struct RustQueueMessage(Arc<Message>);
#[cfg(target_os = "android")]
impl RustQueueMessage {
    fn raw(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }
}
#[cfg(target_os = "android")]
/// Message / outward loan / same reentrant dump target / completion or failure of the dump.
struct RustMessageDumpReference(ObtainedMessage);
#[cfg(target_os = "android")]
impl crate::native_handler_runtime_owner::RustMessageDump for RustMessageDumpReference {
    fn queue_message_identity(&self) -> usize { self.0.as_raw() as usize }
    fn dump_message_text(&self, now: i64) -> Result<Vec<u16>, crate::native_handler_runtime_owner::CallbackFailure> {
        unsafe { message_to_string(self.0.as_raw(), now) }.map_err(|failure| unsafe {
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle())
        })
    }
}

#[cfg(target_os = "android")]
impl crate::native_handler_runtime_owner::RustMessageLifecycle for RustQueueMessage {
    fn queue_message_identity(&self) -> usize { self.raw() as usize }
    fn dump_reference(&self) -> Arc<dyn crate::native_handler_runtime_owner::RustMessageDump> {
        // A Java dump local is a real outward Message reference: only retaining the
        // queue payload Arc would lose dynamic target roots after reentrant recycle.
        let value = self.0.clone();
        value.fields.lock().unwrap().retain_outward();
        Arc::new(RustMessageDumpReference(ObtainedMessage(value)))
    }
    unsafe fn prepare(&self, owned_target: *const c_void, work_source_uid: i32,
        asynchronous: bool) {
        native_message_prepare_enqueue(self.raw(), owned_target, work_source_uid, asynchronous);
    }
    fn check_in_use(&self) -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let failure = unsafe { native_message_check_in_use(self.raw()) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(failure) })
        }
    }
    fn mark_enqueued(&self, when: u64) {
        unsafe { native_message_mark_enqueued(self.raw(), when); }
    }
    fn recycle(&self) -> Box<dyn Send> {
        unsafe {
            let fields = Box::new(clear_fields(self.raw()));
            return_to_pool(self.raw());
            fields
        }
    }
    fn dispatch(&self) -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        // Take the original target reference, then release the extra field guard before
        // invoking that subclass. The active queue payload roots this same Message until return.
        let target = self.0.fields.lock().unwrap().rooted_target()
            .expect("queued Message target");
        unsafe { dispatch_for_handler(self.raw(), target.into_owned_native_handle()) }
            .map_err(|failure| unsafe { crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()) })
    }
}

/// Original Handler.dispatchMessage callback-first rule on this SAME Message.
/// Handler.Callback / subclass handling stays in the original Handler owner;
/// a sender cannot replace it with another per-send dispatcher.
/// # Safety
/// Message is borrowed live and Handler transfers one original public handle.
/// Call on that original queue owner, with the same Message/source alive.
#[cfg(target_os = "android")]
pub unsafe fn dispatch_for_handler(raw: *const c_void, owned_handler: *const c_void)
    -> Result<(), CallbackFailure> {
    let handler = crate::native_handler_runtime_owner::handler_from_owned_native_handle(owned_handler);
    if let Some(callback) = rust_callback(raw) {
        return callback.run();
    }
    let handler = Arc::into_raw(Arc::new(handler)).cast();
    crate::native_handler_runtime_owner::handle_shared_message(handler, raw)
        .map_err(|failure| CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle()))
}

/// Same-platform original Handler.sendMessageDelayed for this owner's actual Message.
/// # Safety
/// Message is a live borrowed shared handle. Handler transfers one same-owner public SDK
/// handle with any original enclosing-object source already attached. After acceptance the
/// sender must not mutate Message; queue rejection/recycle retain the original pool semantics.
#[cfg(target_os = "android")]
pub unsafe fn send_to_handler_delayed(raw: *const c_void, owned_handler: *const c_void,
    delay_millis: i64) -> Result<bool, *mut c_void> {
    send_delayed(acquire(raw), owned_handler, delay_millis)
}

#[cfg(target_os = "android")]
unsafe fn send_delayed(message: Arc<Message>, owned_handler: *const c_void,
    delay_millis: i64) -> Result<bool, *mut c_void> {
    let (payload, options) = queue_message(message);
    crate::native_handler_runtime_owner::enqueue_rust_message_delayed(owned_handler,
        payload, options, delay_millis)
        .map_err(crate::native_handler_runtime_owner::CallbackFailure::into_owned_runtime_handle)
}

/// Same-platform original Handler.sendMessageAtFrontOfQueue for this same Message.
/// # Safety
/// Message is borrowed live and Handler transfers one canonical SDK handle with its
/// escaping source. Acceptance/rejection has the same no-mutation/recycle contract
/// as send_to_handler_delayed; zero is the original queue-front sentinel.
#[cfg(target_os = "android")]
pub unsafe fn send_to_handler_at_front(raw: *const c_void, owned_handler: *const c_void)
    -> Result<bool, *mut c_void> {
    let (payload, options) = queue_message(acquire(raw));
    crate::native_handler_runtime_owner::enqueue_rust_message_at_front(owned_handler, payload, options)
        .map_err(crate::native_handler_runtime_owner::CallbackFailure::into_owned_runtime_handle)
}

/// Original sendMessageAtTime of this SAME Message. Handler transfers one
/// canonical public reference; absolute uptime stays unchanged through enqueue.
/// # Safety
/// Original accepted-message/source/lifecycle contract as the delayed sender.
#[cfg(target_os = "android")]
pub unsafe fn send_to_handler_at_time(raw: *const c_void, owned_handler: *const c_void,
    uptime: u64) -> Result<bool, *mut c_void> {
    let handler = crate::native_handler_runtime_owner::handler_from_owned_native_handle(owned_handler);
    send_at_time(acquire(raw), &handler, uptime)
        .map_err(crate::native_handler_runtime_owner::CallbackFailure::into_owned_runtime_handle)
}

#[cfg(target_os = "android")]
fn send_at_time(message: Arc<Message>, handler: &crate::native_handler_runtime_owner::Handler,
    uptime: u64) -> Result<bool, crate::native_handler_runtime_owner::CallbackFailure> {
    let (payload, options) = queue_message(message);
    crate::native_handler_runtime_owner::enqueue_rust_message_at_time(handler, payload, options, uptime)
}

#[cfg(target_os = "android")]
fn queue_message(message: Arc<Message>)
    -> (Arc<dyn crate::native_handler_runtime_owner::RustMessageLifecycle>,
        crate::native_handler_runtime_owner::MessageOptions) {
    let (mut options, callback) = {
        let fields = message.fields.lock().unwrap();
        let identity = fields.object.as_ref().map_or(0, |object| object.identity());
        (crate::native_handler_runtime_owner::MessageOptions {
            what: fields.scalars.what,
            asynchronous: fields.scalars.flags & ASYNCHRONOUS != 0,
            object_token: if identity == 0 { None } else {
                // The live object field supplies an identity from the same Runtime issuer.
                Some(unsafe { crate::native_handler_runtime_owner::ObjectToken::from_raw(identity) })
            },
            ..Default::default()
        }, fields.callback.clone())
    };
    // Even native capability metadata is read outside the Message field loan.
    options.callback_token = callback.as_ref().map(|callback| {
        // This same live Runnable supplies its original callback identity.
        unsafe { crate::native_handler_runtime_owner::CallbackToken::from_raw(callback.identity().as_raw()) }
    });
    (Arc::new(RustQueueMessage(message)), options)
}

fn illegal_state(text: &str) -> *mut c_void {
    native_throwable_sdk::illegal_state_message(Some(&text.to_utf16_vec())).into_owned_handle()
}
fn cannot_marshal_object() -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(
        &"Can't marshal non-Parcelable objects across processes.".to_utf16_vec()))
}

#[no_mangle]
pub extern "C" fn native_message_obtain() -> *const c_void {
    Arc::into_raw(obtain_outward()).cast()
}

fn obtain_outward() -> Arc<Message> {
    let value = {
        let sync = pool_sync();
        let _monitor = sync.enter();
        let value = {
            let mut pool = POOL.lock().unwrap();
            if pool.size == 0 { None } else {
                pool.size -= 1;
                let index = pool.size;
                pool.entries[index].take()
            }
        };
        // No pool-storage borrow spans field access. A recycled Message has
        // already retired its references; outward bookkeeping cannot release one.
        if let Some(value) = &value {
            let mut fields = value.fields.lock().unwrap();
            fields.scalars.flags = 0;
            fields.retain_outward();
        }
        value
    };
    // A pool miss constructs Message after the original inner sPoolSync block.
    // An obtainMessage caller may still hold its own recursive outer acquisition.
    value.unwrap_or_else(Message::new_outward)
}
/// # Safety
/// raw is a live borrowed Message from this owner; acquires one independent reference.
/// outward is true for Android Message handles, false only for the queue's internal payload.
#[no_mangle]
pub unsafe extern "C" fn native_message_retain(raw: *const c_void, outward: bool) {
    Arc::increment_strong_count(raw.cast::<Message>());
    if outward { message(raw).fields.lock().unwrap().retain_outward(); }
}
/// # Safety
/// raw owns exactly one live Message reference, consumed once. outward matches its acquisition.
#[no_mangle]
pub unsafe extern "C" fn native_message_release(raw: *const c_void, outward: bool) {
    let original = Arc::from_raw(raw.cast::<Message>());
    if outward { original.release_outward(); }
}
/// # Safety
/// raw is borrowed and live throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_message_scalars(raw: *const c_void) -> Scalars {
    message(raw).scalars()
}
macro_rules! scalar_setter {
    ($name:ident, $field:ident) => {
        /// # Safety
        /// raw is borrowed and live; caller obeys Message's no-modification-after-send rule.
        #[no_mangle]
        pub unsafe extern "C" fn $name(raw: *const c_void, value: i32) {
            message(raw).fields.lock().unwrap().scalars.$field = value;
        }
    };
}
scalar_setter!(native_message_set_what, what);
scalar_setter!(native_message_set_arg1, arg1);
scalar_setter!(native_message_set_arg2, arg2);
scalar_setter!(native_message_set_sending_uid, sending_uid);
/// # Safety
/// raw is borrowed and live; caller obeys Message's no-modification-after-send rule.
#[no_mangle]
pub unsafe extern "C" fn native_message_set_asynchronous(raw: *const c_void, value: bool) {
    message(raw).set_asynchronous(value);
}
/// # Safety
/// raw is borrowed and live. Non-null result owns one original Bundle reference.
#[no_mangle]
pub unsafe extern "C" fn native_message_data(raw: *const c_void, create: bool) -> *const c_void {
    let data = {
        let mut fields = message(raw).fields.lock().unwrap();
        if create && fields.data.is_none() {
            fields.data = Some(Bundle::new());
        }
        fields.data.clone()
    };
    data.map_or(std::ptr::null(), Bundle::into_owned_handle)
}
/// # Safety
/// raw is live; data is null or a live borrowed shared Bundle reference.
#[no_mangle]
pub unsafe extern "C" fn native_message_set_data(raw: *const c_void, data: *const c_void) {
    let data = if data.is_null() {
        None
    } else {
        Some(Bundle::from_owner_reference(data))
    };
    let old = std::mem::replace(&mut message(raw).fields.lock().unwrap().data, data);
    drop(old);
}
/// # Safety
/// raw is live and output writable; transfers nullable original Parcelable ownership.
#[no_mangle]
pub unsafe extern "C" fn native_message_object(
    raw: *const c_void,
    output: *mut ParcelableReference,
) -> *mut c_void {
    let value = message(raw).fields.lock().unwrap().object.clone();
    match value.as_deref() {
        None => output.write(ParcelableReference {
            object: std::ptr::null(), operations: std::ptr::null(),
        }),
        Some(MessageObject::Foreign { value, .. }) => output.write(value.clone().into_owned()),
        Some(MessageObject::Rust { .. }) => {
            // This existing SDK getter projects to Parcelable, not to a Java Object wrapper.
            // A real non-Parcelable mObj must not be silently projected to null.
            return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Native Message Parcelable-only projection is not implemented for this original non-Parcelable object"))
                .into_owned_handle();
        }
    }
    std::ptr::null_mut()
}
/// # Safety
/// raw is live; value is null or a valid borrowed original Parcelable reference/table.
/// A nonnull value requires its SAME class owner's original toString operation, whose code
/// remains loaded as long as the reference. It may reenter and returns retained failures.
#[no_mangle]
pub unsafe extern "C" fn native_message_set_object(
    raw: *const c_void,
    value: *const ParcelableReference,
    to_string: Option<ObjectToString>,
    identity: u64,
) {
    let value = value.as_ref().map(|value| {
        assert_ne!(identity, 0, "original object identity token");
        let object = ((*value.operations).clone_reference)(value.object);
        Arc::new(MessageObject::Foreign {
            value: Parcelable::from_owned(ParcelableReference {
                object,
                operations: value.operations,
            }),
            to_string: to_string.expect("Message object's original toString operation"),
            identity,
        })
    });
    let old = std::mem::replace(&mut message(raw).fields.lock().unwrap().object, value);
    drop(old);
}

/// # Safety
/// raw is a live borrowed Message. Zero represents null, not an object identity.
#[no_mangle]
pub unsafe extern "C" fn native_message_object_identity(raw: *const c_void) -> u64 {
    message(raw).object_identity()
}

/// Original MessageQueue's in-use error, including Message.toString(now), before quit check.
/// # Safety
/// raw is live; caller holds the original recursive queue monitor but no Rust field borrow.
#[no_mangle]
pub unsafe extern "C" fn native_message_check_in_use(raw: *const c_void) -> *mut c_void {
    if message(raw).fields.lock().unwrap().scalars.flags & IN_USE == 0 {
        return std::ptr::null_mut();
    }
    let now = native_handler_runtime::uptime_millis() as i64;
    match message_to_string(raw, now) {
        Ok(mut text) => {
            text.extend(" This message is already in use.".encode_utf16());
            native_throwable_sdk::illegal_state_message(Some(&text)).into_owned_handle()
        },
        Err(failure) => failure.into_owned_handle(),
    }
}

// Message.java toString(long): one actual Message, no copied diagnostic field set.
// Queue/check-in-use callers retain it and permit original object formatting reentry.
unsafe fn message_to_string(raw: *const c_void, now: i64) -> Result<Vec<u16>, CallbackFailure> {
    let when = message(raw).fields.lock().unwrap().scalars.when;
    let mut text: Vec<u16> = "{ when=".to_utf16_vec();
    crate::native_time_utils::append_duration(when.wrapping_sub(now), &mut text)?;
    let has_target = message(raw).fields.lock().unwrap().target.is_some();
    if has_target {
        let callback = rust_callback(raw);
        if let Some(callback) = callback {
            text.extend(" callback=".encode_utf16());
            let Some(name) = callback.class_name_utf16() else {
                return Err(CallbackFailure::new(MissingRunnableClassMetadata));
            };
            text.extend(name);
        } else {
            let what = message(raw).fields.lock().unwrap().scalars.what;
            text.extend(format!(" what={what}").encode_utf16());
        }
        let arg1 = message(raw).fields.lock().unwrap().scalars.arg1;
        if arg1 != 0 { text.extend(format!(" arg1={arg1}").encode_utf16()); }
        let arg2 = message(raw).fields.lock().unwrap().scalars.arg2;
        if arg2 != 0 { text.extend(format!(" arg2={arg2}").encode_utf16()); }
        let object = message(raw).fields.lock().unwrap().object.clone();
        if let Some(object) = object {
            text.extend(" obj=".encode_utf16());
            match message::object_text(&object)? {
                Some(value) => text.extend(value),
                None => text.extend("null".encode_utf16()),
            }
        }
        text.extend(" target=".encode_utf16());
        // Read again after obj.toString: original user code may have replaced the target.
        let target = message(raw).fields.lock().unwrap().rooted_target();
        let Some(target) = target else {
            return Err(native_throwable_sdk::null_pointer_failure());
        };
        text.extend(target.message_class_name().encode_utf16());
    } else {
        let arg1 = message(raw).fields.lock().unwrap().scalars.arg1;
        text.extend(format!(" barrier={arg1}").encode_utf16());
    }
    text.extend(" }".encode_utf16());
    Ok(text)
}
/// # Safety
/// raw is borrowed and live; non-null result owns one original Handler reference.
#[no_mangle]
pub unsafe extern "C" fn native_message_target(raw: *const c_void) -> *const c_void {
    message(raw)
        .fields
        .lock()
        .unwrap()
        .rooted_target()
        .map_or(std::ptr::null(), |value| {
            value.into_owned_native_handle()
        })
}
/// # Safety
/// raw is live; target is null or one owned PUBLIC Handler reference, adopted once.
#[no_mangle]
pub unsafe extern "C" fn native_message_set_target(raw: *const c_void, target: *const c_void) {
    let target = if target.is_null() {
        None
    } else {
        Some(MessageTarget::from_owned(target))
    };
    message(raw).replace_target(target);
}
extern "C" {
    fn AIBinder_incStrong(value: *mut AIBinder);
}
/// # Safety
/// raw is borrowed and live; non-null result owns one AIBinder strong reference.
#[no_mangle]
pub unsafe extern "C" fn native_message_reply_to(raw: *const c_void) -> *mut c_void {
    let binder = message(raw).fields.lock().unwrap().reply_to.clone();
    binder.map_or(std::ptr::null_mut(), |binder| {
        let raw = binder.as_native().cast_mut();
        AIBinder_incStrong(raw);
        raw.cast()
    })
}
/// # Safety
/// raw is live; binder is null or a borrowed live AIBinder.
#[no_mangle]
pub unsafe extern "C" fn native_message_set_reply_to(raw: *const c_void, binder: *mut c_void) {
    let binder = if binder.is_null() {
        None
    } else {
        AIBinder_incStrong(binder.cast());
        new_spibinder(binder.cast())
    };
    let old = std::mem::replace(&mut message(raw).fields.lock().unwrap().reply_to, binder);
    drop(old);
}

#[no_mangle]
pub extern "C" fn native_message_update_check_recycle(target_sdk: i32) {
    if target_sdk < 21 {
        CHECK_RECYCLE.store(false, Ordering::Relaxed);
    }
}
/// # Safety
/// raw is live; caller must not touch the Message after a successful recycle.
/// A non-null result transfers one original Runtime failure reference.
#[no_mangle]
pub unsafe extern "C" fn native_message_recycle(raw: *const c_void) -> *mut c_void {
    let in_use = message(raw).fields.lock().unwrap().scalars.flags & IN_USE != 0;
    if in_use {
        return if CHECK_RECYCLE.load(Ordering::Relaxed) {
            illegal_state("This message cannot be recycled because it is still in use.")
        } else {
            std::ptr::null_mut()
        };
    }
    recycle_unchecked(raw);
    std::ptr::null_mut()
}
unsafe fn recycle_unchecked(raw: *const c_void) {
    let old = clear_fields(raw);
    // Clearing original reference fields precedes entering sPoolSync. Native final releases
    // can reenter owners; never perform them under the extra Rust field or pool lock.
    drop(old);
    return_to_pool(raw);
}
unsafe fn clear_fields(raw: *const c_void) -> Fields {
    let mut cleared = Fields::default();
    cleared.scalars.flags = IN_USE;
    let mut fields = message(raw).fields.lock().unwrap();
    cleared.outward_references = fields.outward_references;
    std::mem::replace(&mut *fields, cleared)
}
unsafe fn return_to_pool(raw: *const c_void) {
    let sync = pool_sync();
    let _monitor = sync.enter();
    let mut pool = POOL.lock().unwrap();
    if pool.size < MAX_POOL_SIZE {
        let index = pool.size;
        pool.entries[index] = Some(acquire(raw));
        pool.size += 1;
    }
}

/// # Safety
/// raw is borrowed live; target transfers one full public Handler reference. Only the original
/// Handler enqueue path calls this, before entering its queue lock and in-use/quit checks.
#[no_mangle]
pub unsafe extern "C" fn native_message_prepare_enqueue(
    raw: *const c_void,
    target: *const c_void,
    work_source_uid: i32,
    asynchronous: bool,
) {
    let mut target = MessageTarget::from_owned(target);
    let (old, retired) = {
        let mut fields = message(raw).fields.lock().unwrap();
        let retired = if fields.outward_references == 0 { target.root.take() } else { None };
        let old = fields.target.replace(target);
        fields.scalars.work_source_uid = work_source_uid;
        if asynchronous {
            fields.scalars.flags |= ASYNCHRONOUS;
        }
        (old, retired)
    };
    drop((old, retired));
}

/// # Safety
/// raw is live; original MessageQueue holds its lock, after in-use/quit checks and before
/// publishing this Message. when carries the original uptime long's bit pattern.
#[no_mangle]
pub unsafe extern "C" fn native_message_mark_enqueued(raw: *const c_void, when: u64) {
    let mut fields = message(raw).fields.lock().unwrap();
    fields.scalars.flags |= IN_USE;
    fields.scalars.when = when as i64;
}

/// # Safety
/// raw is live and this queue entry has reached an original recycleUnchecked point exactly
/// once. Return value owns old field references, released once after leaving the queue guard.
#[no_mangle]
pub unsafe extern "C" fn native_message_recycle_from_queue(raw: *const c_void) -> *mut c_void {
    let old = Box::new(clear_fields(raw));
    return_to_pool(raw);
    Box::into_raw(old).cast()
}

/// # Safety
/// fields is exactly one owned non-null retirement from recycle_from_queue, consumed once.
#[no_mangle]
pub unsafe extern "C" fn native_message_release_retired(fields: *mut c_void) {
    drop(Box::from_raw(fields.cast::<Fields>()));
}
