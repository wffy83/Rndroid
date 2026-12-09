// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/SomeArgs.java
//   Copyright (C) 2012 The Android Open Source Project

//! Original com.android.internal.os.SomeArgs, shared once inside Framework.
//! The existing Message/Handler owners retain and retire these same objects.
#![deny(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_some_args;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use crate::native_message::RustMessageObject;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::OnceLock;
use std::{any::Any, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, Ordering}}};

mod sdk;

/// Original non-waiting state.
pub const WAIT_NONE: i32 = 0;
/// Original state established by HandlerCaller's synchronous waiter.
pub const WAIT_WAITING: i32 = 1;
/// Original state published by complete before notifyAll.
pub const WAIT_FINISHED: i32 = 2;
/// Same original reference field; no object copy or substitute identity.
pub type Object = Arc<dyn Any + Send + Sync>;

/// Original seven object, six int and two long argument fields.
/// Holding table: objects[*] / member / actual argument objects / explicit
/// recycle.clear or final non-pooled object release; selected readers retain separately.
#[derive(Default)]
pub struct Fields {
    /// arg1 through arg7, retaining their actual owner allocations.
    pub objects: [Option<Object>; 7],
    /// argi1 through argi6.
    pub integers: [i32; 6],
    /// argl1 and argl2.
    pub longs: [i64; 2],
}
/// Holding table: head / member / original bounded process pool / obtain or process exit.
struct Pool { head: Option<Arc<SomeArgs>>, size: usize }
static POOL: Mutex<Pool> = Mutex::new(Pool { head: None, size: 0 });
static POOL_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One original SomeArgs allocation. Pool reuse preserves its object identity.
/// Holding table: fields / member / original argument state / recycle.clear or final drop.
/// Holding table: next / member / original bounded pool chain / obtain detaches this link.
/// Holding table: monitor / member / same complete/wait monitor / final allocation drop.
/// There is no automatic recycle on Message retirement; the original consumer
/// remains responsible. Clearing retires payloads outside native data locks and
/// the pool monitor, since their final Drop can invoke other owners.
pub struct SomeArgs {
    identity: ObjectToken,
    identity_hash: OnceLock<i32>,
    fields: Mutex<Fields>,
    next: Mutex<Option<Arc<SomeArgs>>>,
    in_pool: AtomicBool,
    wait_state: AtomicI32,
    monitor: Monitor,
}
impl SomeArgs {
    /// Acquires this same original allocation for another in-platform API owner.
    pub fn from_reference(value: &native_application_abi::Reference) -> Result<Arc<Self>, CallbackFailure> {
        let value = unsafe { sdk::original(value)? } as *const Self;
        unsafe { Arc::increment_strong_count(value); Ok(Arc::from_raw(value)) }
    }
    /// Original obtain: LIFO pool hit detaches that same object; only a miss allocates.
    pub fn obtain() -> Arc<Self> {
        let _monitor = POOL_MONITOR.enter();
        let mut pool = lock(&POOL);
        if pool.size != 0 {
            let args = pool.head.take().expect("original nonempty SomeArgs pool head");
            pool.head = lock(&args.next).take();
            args.in_pool.store(false, Ordering::Relaxed);
            pool.size -= 1;
            return args;
        }
        drop(pool);
        Arc::new(Self { identity: ObjectToken::new(), identity_hash: OnceLock::new(),
            fields: Mutex::new(Fields::default()), next: Mutex::new(None),
            in_pool: AtomicBool::new(false), wait_state: AtomicI32::new(WAIT_NONE),
            monitor: Monitor::new() })
    }
    /// Short native storage access to these original fields. No external callback,
    /// final reference release or wait may run while this borrow is held.
    pub fn with_fields<T>(&self, read: impl FnOnce(&mut Fields) -> T) -> T {
        read(&mut lock(&self.fields))
    }
    /// Original object's one monitor, reused by complete and its actual waiter.
    pub fn monitor(&self) -> &Monitor { &self.monitor }
    /// Original package field, read by HandlerCaller under the original monitor.
    pub fn wait_state(&self) -> i32 { self.wait_state.load(Ordering::Relaxed) }
    /// Original package field assignment; the actual waiter owns this object's monitor.
    pub fn set_wait_state(&self, value: i32) { self.wait_state.store(value, Ordering::Relaxed); }
    /// Original WAIT_WAITING -> WAIT_FINISHED + notifyAll, on this same object.
    pub fn complete(&self) -> Result<(), CallbackFailure> {
        let monitor = self.monitor.enter();
        if self.wait_state() != WAIT_WAITING {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Not waiting".to_utf16_vec())));
        }
        self.wait_state.store(WAIT_FINISHED, Ordering::Relaxed);
        monitor.notify_all();
        Ok(())
    }
    /// Original recycle. Message.recycle never calls this on the receiver's behalf.
    /// The actual references retire after the pool/field locks and original monitor exit.
    pub fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.in_pool.load(Ordering::Relaxed) {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Already recycled.".to_utf16_vec())));
        }
        if self.wait_state() != WAIT_NONE { return Ok(()); }
        let retired;
        {
            let _monitor = POOL_MONITOR.enter();
            let mut pool = lock(&POOL);
            retired = std::mem::take(&mut *lock(&self.fields));
            if pool.size < 10 {
                *lock(&self.next) = pool.head.take();
                self.in_pool.store(true, Ordering::Relaxed);
                pool.head = Some(self.clone());
                pool.size += 1;
            }
        }
        drop(retired);
        Ok(())
    }
    /// Stores appTransitionStarting's two original Long.valueOf references in
    /// arg1/arg2. Cache aliases belong to the sole Core owner; replacement and
    /// final old-value release follow field order outside the data borrow.
    pub fn set_transition_times(&self, first: i64, second: i64) -> Result<(), CallbackFailure> {
        for (index, value) in [first, second].into_iter().enumerate() {
            let value: Object = native_core_oj::native_long_sdk_owner::object_owner::value_of(value)?;
            let retired = self.with_fields(|fields| fields.objects[index].replace(value));
            drop(retired);
        }
        Ok(())
    }
    /// Reads the same arg1/arg2 references without changing their aliasing.
    pub fn transition_times(&self) -> Result<[i64; 2], CallbackFailure> {
        let mut values = [0; 2];
        for (index, value) in values.iter_mut().enumerate() {
            let object = self.with_fields(|fields| fields.objects[index].clone())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let long = object.downcast_ref::<native_core_oj::native_long_sdk_owner::object_owner::Long>()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                    "NativeBoundary: transition SomeArgs field does not carry its original Core Long")))?;
            *value = long.long_value();
        }
        Ok(values)
    }

    /// Carries this original allocation's already-issued token through all projections.
    pub fn object_token(&self) -> ObjectToken { self.identity }
    /// Original inherited Object.toString, using this allocation's stable whole-object hash.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let hash = *self.identity_hash.get_or_init(|| {
            extern "C" { fn arc4random() -> u32; }
            (unsafe { arc4random() } & 0x7fff_ffff).max(1) as i32
        });
        native_object_sdk::default_to_string("com.android.internal.os.SomeArgs", hash)
    }
    /// Same non-Parcelable object in Message.obj, never a transport Event shell.
    pub fn message_object(self: &Arc<Self>) -> Arc<dyn RustMessageObject> {
        Arc::new(MessageArgs(self.clone()))
    }
    /// Original typed cast from this owner's Message.obj projection.
    pub fn from_message_object(object: &dyn RustMessageObject) -> Option<Arc<Self>> {
        object.as_any().downcast_ref::<MessageArgs>().map(|value| value.0.clone())
    }
}
/// Holding table: 0 / outward / same arguments in Message.obj / actual Message
/// object retirement; never a weak proxy or an implicit SomeArgs.recycle.
struct MessageArgs(Arc<SomeArgs>);
impl RustMessageObject for MessageArgs {
    fn as_any(&self) -> &dyn Any { self }
    fn identity(&self) -> ObjectToken { self.0.object_token() }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.0.to_string_utf16().map(Some)
    }
}
