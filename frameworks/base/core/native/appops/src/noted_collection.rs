// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManager's original process-shared noted callbacks/config and two native TLS fields.
//! Folded once into Framework; Binder/Parcel borrow this owner, never copy it into APP images.

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(not(native_framework_libcore))]
extern crate self as native_appops_framework_noted;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_current_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_appops_framework_metadata;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod service_client;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, Strong};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    INativeAppOps::INativeAppOps, NativeAppOpResult::NativeAppOpResult,
    NativeAsyncNotedAppOp::NativeAsyncNotedAppOp,
};
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

const NUM_OPS: usize = 136;
const BITMASK_LEN: usize = (NUM_OPS - 1) / 64 + 1;
type Notes = Vec<(Option<Vec<u16>>, [u64; BITMASK_LEN])>;
/// Same original OnOpNotedCallback virtuals; registration remains in AppOpsManager's API owner.
pub trait NotedCallback: Send + Sync {
    /// Original onNoted callback under sLock.
    fn on_noted(&self, op: &NativeAppOpResult) -> Result<(), CallbackFailure>;
    /// Original onSelfNoted callback under sLock.
    fn on_self_noted(&self, op: &NativeAppOpResult) -> Result<(), CallbackFailure>;
}
struct NotedState {
    monitor: Monitor,
    callback: Mutex<Option<Arc<dyn NotedCallback>>>,
    config: Mutex<(i32, i32, i64)>,
    unforwarded: Mutex<Vec<NativeAsyncNotedAppOp>>,
    service: Mutex<Option<Strong<dyn INativeAppOps>>>,
}
static STATE: Lazy<NotedState> = Lazy::new(|| NotedState {
    monitor: Monitor::new(), callback: Mutex::new(None), config: Mutex::new((-1, 0, 0)),
    unforwarded: Mutex::new(Vec::new()), service: Mutex::new(None),
});
static FULL_LOG: AtomicBool = AtomicBool::new(false);
// These are the actual Binder UID and notes, not Java keys or a global TLS map.
// Thread's final pending/report and data releases can call Binder after Rust language TLS
// has retired. A private pthread slot remains usable at that native completion boundary.
// pthread clears a slot BEFORE retire_noted_fields; reentrant Binder therefore observes clean
// fields, and any newly installed empty record is retired on the next native TLS iteration.
struct NotedFields {
    uid: std::cell::Cell<Option<i32>>,
    notes: std::cell::RefCell<Option<Arc<Mutex<Notes>>>>,
}
#[cfg(target_os = "android")]
type NotedKey = i32;
#[cfg(not(target_os = "android"))]
type NotedKey = u32;

// One process-lifetime key for this original owner's fixed pair of business fields.
static NOTED_KEY: Mutex<Option<NotedKey>> = Mutex::new(None);
extern "C" {
    fn pthread_key_create(key: *mut NotedKey, destructor: Option<unsafe extern "C" fn(*mut c_void)>) -> i32;
    fn pthread_getspecific(key: NotedKey) -> *mut c_void;
    fn pthread_setspecific(key: NotedKey, value: *const c_void) -> i32;
}
// ABI-INTEROP: pthread_key_create
unsafe extern "C" fn retire_noted_fields(value: *mut c_void) {
    let fields = Box::from_raw(value.cast::<NotedFields>());
    fields.uid.set(None);
    let retired = fields.notes.borrow_mut().take();
    drop(retired); // No data loan spans final map/member retirement or Binder reentry.
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
fn noted_key() -> Result<NotedKey, i32> {
    let mut stored = lock(&NOTED_KEY);
    if let Some(key) = *stored { return Ok(key); }
    let mut key = 0;
    let result = unsafe { pthread_key_create(&mut key, Some(retire_noted_fields)) };
    if result != 0 { return Err(result); }
    *stored = Some(key);
    Ok(key)
}
fn tls_error(code: i32) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::from_raw_os_error(code))
}
// Only primitive reads/writes and cheap Arc retains run in this private storage loan.
// A map's final release is always after this helper has returned, including replacement.
fn with_noted_fields<R>(read: impl FnOnce(&NotedFields) -> R) -> Result<R, CallbackFailure> {
    let key = noted_key().map_err(tls_error)?;
    let mut pointer = unsafe { pthread_getspecific(key) }.cast::<NotedFields>();
    if pointer.is_null() {
        let fields = Box::new(NotedFields {
            uid: std::cell::Cell::new(None), notes: std::cell::RefCell::new(None),
        });
        let result = unsafe { pthread_setspecific(key, (&*fields as *const NotedFields).cast()) };
        if result != 0 { return Err(tls_error(result)); }
        pointer = Box::into_raw(fields);
    }
    Ok(read(unsafe { &*pointer }))
}
fn uid() -> Result<Option<i32>, CallbackFailure> {
    with_noted_fields(|fields| fields.uid.get())
}
fn notes() -> Result<Option<Arc<Mutex<Notes>>>, CallbackFailure> {
    with_noted_fields(|fields| fields.notes.borrow().clone())
}
fn set_uid(value: Option<i32>) -> Result<(), CallbackFailure> {
    with_noted_fields(|fields| fields.uid.set(value))
}
fn set_notes(value: Option<Arc<Mutex<Notes>>>) -> Result<(), CallbackFailure> {
    let retired = with_noted_fields(|fields| fields.notes.replace(value))?;
    drop(retired);
    Ok(())
}
fn boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.to_owned()))
}
fn status(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(error)
}

/// Original non-eng AppOpsManager constructor assignment to shared sFullLog.
pub fn finish_non_eng() { FULL_LOG.store(false, Ordering::Relaxed); }
/// Original sConfig check; absence of an explicit callback does not disable sampling.
pub fn is_collecting_stack_traces() -> bool {
    let (sampled, distance, expiration) = *lock(&STATE.config);
    !(sampled == -1 && distance == 0
        && expiration >= native_handler_runtime::elapsed_realtime_millis() as i64)
}
/// BinderProxy's original static predicate, shared with the actual note consumers.
pub fn is_listening_for_op_noted() -> bool {
    lock(&STATE.callback).is_some() || is_collecting_stack_traces()
}
/// Native representation of the same nullable paused UID/map references, not a snapshot.
pub struct PausedCollection { uid: i32, notes: Option<Arc<Mutex<Notes>>> }
/// Original outbound pause before a synchronous Binder call.
pub fn pause_noted_appops_collection() -> Result<Option<PausedCollection>, CallbackFailure> {
    let Some(uid) = uid()? else { return Ok(None); };
    let notes = notes()?;
    set_uid(None)?;
    set_notes(None)?;
    Ok(Some(PausedCollection { uid, notes }))
}
/// Original finally resume; a null saved map does not clear a reentrant current map.
pub fn resume_noted_appops_collection(paused: Option<PausedCollection>) -> Result<(), CallbackFailure> {
    if let Some(paused) = paused {
        set_uid(Some(paused.uid))?;
        if let Some(notes) = paused.notes {
            set_notes(Some(notes))?;
        }
    }
    Ok(())
}
/// Original inbound start sets only sBinderThreadCallingUid.
pub fn start_noted_appops_collection(calling_uid: i32) -> Result<(), CallbackFailure> {
    set_uid(Some(calling_uid))?;
    Ok(())
}
/// Original inbound finish, before exception handling/reply writing.
pub fn finish_noted_appops_collection() -> Result<(), CallbackFailure> {
    set_uid(None)?;
    set_notes(None)?;
    Ok(())
}
/// Original getNotedOpCollectionMode's non-self UID test, not Binder.getCallingUid.
pub fn is_sync_collection(target_uid: i32) -> Result<bool, CallbackFailure> {
    Ok(uid()? == Some(target_uid))
}
/// Original getNotedOpCollectionMode result after the same shouldCollectNotes cache check.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CollectionMode {
    /// This operation does not require noted-op collection.
    None,
    /// Target UID/package identify this same process and current op package.
    SelfNoted,
    /// Target UID matches the active original Binder-thread collection UID.
    Sync,
    /// Non-self access is delivered through the service's asynchronous notes.
    Async,
}
/// Same Context-process UID/package comparison under sLock, then the actual thread-local UID.
pub fn collection_mode(target_uid: i32, package: Option<&str>) -> Result<CollectionMode, CallbackFailure> {
    {
        let _monitor = STATE.monitor.enter();
        if target_uid == unsafe { getuid() } as i32
            && Some(package.unwrap_or("android")) ==
                native_context_abi::current_op_package_name().map_err(status)?.as_deref() {
            return Ok(CollectionMode::SelfNoted);
        }
    }
    Ok(if is_sync_collection(target_uid)? { CollectionMode::Sync } else { CollectionMode::Async })
}
fn string_hash(value: Option<&[u16]>) -> i32 {
    value.map_or(0, |value| value.iter().fold(0i32,
        |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit))))
}
fn mapped_op_code(code: i32) -> Result<i32, CallbackFailure> {
    let name = crate::native_appops_framework_metadata::op_to_public_name(code)
        .map_err(|length| native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={length}; index={code}").to_utf16_vec())))?;
    // Original Integer unboxing after SyncNotedAppOp.getOp and sOpStrToOp.get.
    crate::native_appops_framework_metadata::str_op_to_op(name)
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn invalid_annotation(annotation: &str, value: i64) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(
        &format!("Invalid @{annotation}: {value}").to_utf16_vec()))
}
fn sync_note(code: i32, tag: Option<String>) -> Result<NativeAppOpResult, CallbackFailure> {
    // Delegating constructor arguments, including currentPackageName, are evaluated
    // before the four-argument constructor's IntRange(from,to) validation.
    let package = crate::native_activity_thread_current_abi::current_package_name()
        .map(|units| String::from_utf16(&units).map_err(CallbackFailure::new)).transpose()?;
    if code < 0 { return Err(invalid_annotation("IntRange(from = 0)", i64::from(code))); }
    if code >= NUM_OPS as i32 {
        return Err(invalid_annotation("IntRange(to = 135)", i64::from(code)));
    }
    Ok(NativeAppOpResult { mode: 1, code, attributionTag: tag, packageName: package })
}
fn async_note(code: i32, tag: Option<String>, message: String)
    -> Result<NativeAsyncNotedAppOp, CallbackFailure> {
    let noting_uid = unsafe { getuid() } as i32;
    let time = native_system_time::current_time_millis();
    // Generated field validation precedes AsyncNotedAppOp.onConstructed. message
    // is non-null by this value type; the time annotation still validates its sign.
    if code < 0 { return Err(invalid_annotation("IntRange(from = 0)", i64::from(code))); }
    if noting_uid < 0 {
        return Err(invalid_annotation("IntRange(from = 0)", i64::from(noting_uid)));
    }
    if time < 0 { return Err(invalid_annotation("CurrentTimeMillisLong", time)); }
    if code >= NUM_OPS as i32 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"opCode is out of range of [0, 135] (too high)".to_utf16_vec())));
    }
    Ok(NativeAsyncNotedAppOp { code, notingUid: noting_uid, attributionTag: tag,
        message, timeMillis: time })
}
/// Original ArrayMap<String,BitSet>, including nullable tags and signed hash ordering.
pub fn collect_noted_op_sync(op: &NativeAppOpResult) -> Result<(), CallbackFailure> {
    let code = mapped_op_code(op.code)? as usize;
    let map = match notes()? {
        Some(map) => map,
        None => {
            let map = Arc::new(Mutex::new(Vec::new()));
            set_notes(Some(map.clone()))?;
            map
        }
    };
    let mut map = lock(&map);
    let tag = op.attributionTag.as_deref().map(|tag| tag.to_utf16_vec());
    let index = match map.iter().position(|(current, _)| current == &tag) {
        Some(index) => index,
        None => {
            let hash = string_hash(tag.as_deref());
            let index = map.iter().position(|(tag, _)| string_hash(tag.as_deref()) > hash)
                .unwrap_or(map.len());
            map.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            map.insert(index, (tag, [0; BITMASK_LEN]));
            index
        }
    };
    map[index].1[code / 64] |= 1u64 << (code % 64);
    Ok(())
}
/// Prefix before the ordinary exception/status header, while this collection is still live.
pub fn prefix_parcel_with_appops_if_needed(output: &mut BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    let Some(map) = notes()? else { return Ok(()); };
    let map = lock(&map);
    native_binder_failure_sdk::write_int(output, -127)?;
    native_binder_failure_sdk::write_int(output, map.len() as i32)?;
    for (tag, mask) in map.iter() {
        native_binder_failure_sdk::write_string(output, tag.as_deref())?;
        for word in mask { native_binder_failure_sdk::write_long(output, *word as i64)?; }
    }
    Ok(())
}
/// Reader starts immediately after EX_HAS_NOTED_APPOPS_REPLY_HEADER (-127).
pub fn read_and_log_noted_appops(input: &BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    let count = unsafe { native_framework_parcel_read_int(input.as_native().cast()) };
    for _ in 0..count {
        let tag = read_tag(input)?.map(|tag| String::from_utf16(&tag)
            .map_err(CallbackFailure::new)).transpose()?;
        let mut words = [0u64; BITMASK_LEN];
        for word in &mut words { *word = native_binder_failure_sdk::read_long(input) as u64; }
        if words.iter().all(|word| *word == 0) { continue; }
        {
            let _monitor = STATE.monitor.enter();
            for code in set_bits(&words) {
                let callback = lock(&STATE.callback).clone();
                if let Some(callback) = callback { callback.on_noted(&sync_note(code, tag.clone())?)?; }
                else {
                    let message = formatted_stack_trace()?;
                    let op = async_note(code, tag.clone(), message)?;
                    let mut pending = lock(&STATE.unforwarded);
                    pending.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    pending.push(op);
                    if pending.len() > 10 { pending.remove(0); }
                }
            }
        }
        for code in set_bits(&words) {
            report_stack_trace_if_needed(&sync_note(code, tag.clone())?)?;
        }
    }
    Ok(())
}
fn set_bits(words: &[u64; BITMASK_LEN]) -> impl Iterator<Item = i32> + '_ {
    words.iter().enumerate().flat_map(|(index, word)| (0..64)
        .filter(move |bit| word & (1u64 << bit) != 0)
        .map(move |bit| (index * 64 + bit) as i32))
}
/// Original callback under sLock, then sMessageCollector outside it.
pub fn collect_noted_op_for_self(op: &NativeAppOpResult) -> Result<(), CallbackFailure> {
    {
        let _monitor = STATE.monitor.enter();
        let callback = lock(&STATE.callback).clone();
        if let Some(callback) = callback { callback.on_self_noted(op)?; }
    }
    report_stack_trace_if_needed(op)
}
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;

extern "C" {
    fn getuid() -> u32;
    fn native_stack_trace_format_frame(trace: *const c_void, index: usize,
        output: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> bool;
    fn native_framework_parcel_read_int(parcel: *const c_void) -> i32;
    fn native_framework_parcel_read_string16(parcel: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize));
}
fn read_tag(input: &BorrowedParcel<'_>) -> Result<Option<Vec<u16>>, CallbackFailure> {
    // API: M:android.os.Parcel#readString()
    unsafe extern "C" fn receive(output: *mut c_void, value: *const u16, length: usize) {
        let result = &mut *output.cast::<Result<Option<Vec<u16>>, CallbackFailure>>();
        if value.is_null() { *result = Ok(None); return; }
        let mut units = Vec::new();
        if units.try_reserve_exact(length).is_err() {
            *result = Err(native_throwable_sdk::out_of_memory_failure()); return;
        }
        units.extend_from_slice(std::slice::from_raw_parts(value, length));
        *result = Ok(Some(units));
    }
    let mut result = Ok(None);
    unsafe { native_framework_parcel_read_string16(input.as_native().cast(),
        (&mut result as *mut Result<Option<Vec<u16>>, CallbackFailure>).cast(), receive); }
    result
}
fn service() -> Result<Strong<dyn INativeAppOps>, CallbackFailure> {
    let _monitor = STATE.monitor.enter();
    if let Some(service) = lock(&STATE.service).as_ref() { return Ok(service.clone()); }
    let mut public = native_framework_service_manager::get_service("appops").ok().flatten()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    use binder::binder_impl::IBinderInternal;
    let service = public.get_extension().map_err(|error| status(error.into()))?
        .ok_or_else(|| boundary("AppOps same-Binder Native extension is unpaired"))?
        .into_interface::<dyn INativeAppOps>().map_err(|error| status(error.into()))?;
    *lock(&STATE.service) = Some(service.clone());
    Ok(service)
}
fn report_stack_trace_if_needed(op: &NativeAppOpResult) -> Result<(), CallbackFailure> {
    if !is_collecting_stack_traces() { return Ok(()); }
    let (sampled, distance, expiration) = *lock(&STATE.config);
    let code = mapped_op_code(op.code)?;
    if (sampled + NUM_OPS as i32 - code) % NUM_OPS as i32 <= distance
        || expiration < native_handler_runtime::elapsed_realtime_millis() as i64 {
        let stack = formatted_stack_trace()?;
        let package = native_context_abi::current_op_package_name().map_err(status)?.unwrap_or_default();
        let result = service_client::report_runtime_access(&service()?,
            &package, code, op.attributionTag.as_deref(), &stack).map_err(status);
        let config = match result {
            Ok(config) => config,
            Err(error) if native_binder_failure_sdk::is_remote_callback_failure(&error) =>
                return Err(native_binder_failure_sdk::rethrow_callback_failure_from_system_server(error)),
            Err(error) => return Err(error),
        };
        *lock(&STATE.config) = (config.sampledOpCode, config.acceptableLeftDistance,
            config.expirationTimeMillis);
    }
    Ok(())
}
/// Original Exception capture and shared Native frame formatter, not a Java-frame fabrication.
/// Native VM representations retain their real symbols/maps; the original newline and
/// 600-UTF16-unit non-full limit apply to those real immutable frame strings.
pub fn formatted_stack_trace() -> Result<String, CallbackFailure> {
    let exception = native_throwable_sdk::exception_message(None, None)?;
    // Format the retained Native capture directly; reading diagnostics neither
    // copies a Java stack array nor mutates this source's captured frames.
    let view = unsafe { exception.readout().root() }
        .ok_or_else(|| boundary("Exception stack readout is unavailable"))?;
    struct FrameText { bytes: Vec<u8>, allocation_failed: bool }
    // ABI-INTEROP: Throwable_nativeGetStackTrace
    // The shared Native trace formatter calls Unwinder::FormatFrame and then
    // invokes this synchronous emitter; no Rust owner-to-owner C call is added.
    unsafe extern "C" fn emit(output: *mut c_void, bytes: *const u8, length: usize) {
        let output = &mut *output.cast::<FrameText>();
        if output.allocation_failed || length == 0 { return; }
        if output.bytes.try_reserve(length).is_err() { output.allocation_failed = true; return; }
        output.bytes.extend_from_slice(std::slice::from_raw_parts(bytes, length));
    }
    let mut frames = Vec::<String>::new();
    let mut index = 0;
    loop {
        let mut text = FrameText { bytes: Vec::new(), allocation_failed: false };
        let present = unsafe { native_stack_trace_format_frame(view.trace, index,
            (&mut text as *mut FrameText).cast(), emit) };
        if text.allocation_failed { return Err(native_throwable_sdk::out_of_memory_failure()); }
        if !present { break; }
        frames.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        frames.push(String::from_utf8(text.bytes).map_err(CallbackFailure::new)?);
        index += 1;
    }
    if frames.is_empty() { return Ok(String::new()); }
    // Only actual Native owner/function identifiers are filtered. Unknown symbols
    // remain real frames; never invent Java classes/source locations for them.
    let mut first = 0;
    for (index, frame) in frames.iter().enumerate() {
        if initial_frame(frame) { first = index; } else { break; }
    }
    let mut last = frames.len() - 1;
    for (index, frame) in frames.iter().enumerate().rev() {
        if final_frame(frame) { last = index; } else { break; }
    }
    let mut output = String::new();
    if first > last { return Ok(output); }
    for (index, frame) in frames[first..=last].iter().enumerate() {
        if index != 0 {
            output.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            output.push('\n');
        }
        if !FULL_LOG.load(Ordering::Relaxed)
            && output.encode_utf16().count() + frame.encode_utf16().count() > 600 { break; }
        output.try_reserve(frame.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.push_str(frame);
    }
    Ok(output)
}
fn initial_frame(frame: &str) -> bool {
    ["native_appops_framework", "native_parcel_owner", "native_binder_death::proxy",
        "native_content_resolver", "native_content_provider_proxy", "native_binder_sdk_",
        "native_exception_sdk_new_message", "native_throwable_sdk::exception_message",
        "native_throwable::exception_sdk"].iter().any(|owner| frame.contains(owner))
}
fn final_frame(frame: &str) -> bool {
    ["native_handler_runtime", "native_thread::", "native_framework_binder_dispatch",
        "native_activity_thread_runtime", "__pthread_start", "__libc_init", "__clone",
        "native_system_server::"].iter().any(|owner| frame.contains(owner))
}
