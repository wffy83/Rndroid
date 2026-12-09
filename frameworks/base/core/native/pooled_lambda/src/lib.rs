// Copyright (C) 2018 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original com.android.internal.util.function.pooled selected Runnable owner.
//! The original independent sPool and Message-callback pool use the same Pools owner;
//! no APP-local pool, executor or Java-function compatibility machinery is introduced.

#[cfg(not(native_framework_libcore))]
extern crate self as native_pooled_lambda;
#[cfg(not(native_framework_libcore))]
extern crate native_message;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::{runnable_abi, CallbackFailure, CallbackToken};
use native_monitor_client::Monitor;
use crate::native_pools::SynchronizedPool;
use once_cell::sync::Lazy;
use std::{ffi::c_void,sync::{Arc,Mutex,MutexGuard}};

const RECYCLED:u32=1<<11;
const RECYCLE_ON_USE:u32=1<<12;
const MESSAGE_CALLBACK_POOL:u32=1<<13;
static CLASS:Lazy<Monitor>=Lazy::new(Monitor::new);
static POOL:Mutex<Option<Arc<SynchronizedPool<PooledRunnable>>>>=Mutex::new(None);
static MESSAGE_POOL:Mutex<Option<Arc<SynchronizedPool<PooledRunnable>>>>=Mutex::new(None);
// This is the same named original PooledLambdaImpl object, not a generated
// function class or a Rust type-name substitute. Its static metadata is shared
// by both existing Message callback projections.
static RUNNABLE_CLASS:Lazy<Vec<u16>>=Lazy::new(||
    "com.android.internal.util.function.pooled.PooledLambdaImpl".encode_utf16().collect());
/// Actual selected obtainRunnable/obtainMessage overload argument counts.
#[derive(Clone,Copy)]
pub enum Arity { /// BiConsumer(callback, sessionId).
    Two, /// TriConsumer(callback, sessionId, boolean/float).
    Three,
    /// Original six-bound-argument PooledLambda.obtainMessage callback.
    Six }
/// Original mFunc and the actual typed mArgs, lowered together inside the SAME
/// platform build. This is a private record, not an APP Rust ABI or an Object
/// registry; the declaring Android caller owns its callback/id/value fields.
pub trait Invocation:Send+Sync {
    /// Actual selected overload argument count, before recycling those captures.
    fn arity(&self)->Arity;
    /// Calls the original stateless method reference with these same captures.
    fn invoke(&self)->Result<(),CallbackFailure>;
}
struct Fields { invocation:Option<Arc<dyn Invocation>>,arity:Arity,flags:u32 }
/// Same PooledLambdaImpl allocation across acquire/recycle. Its original
/// Runnable identity/token survives reuse; only invocation captures are reset.
pub struct PooledRunnable {fields:Mutex<Fields>,token:CallbackToken}
fn pool()->Result<Arc<SynchronizedPool<PooledRunnable>>,CallbackFailure>{
    let _class=CLASS.enter();
    if let Some(pool)=lock(&POOL).clone(){return Ok(pool);}
    let pool=Arc::new(SynchronizedPool::new(50)?);
    *lock(&POOL)=Some(pool.clone());Ok(pool)
}
fn message_pool()->Result<Arc<SynchronizedPool<PooledRunnable>>,CallbackFailure>{
    let _class=CLASS.enter();
    if let Some(pool)=lock(&MESSAGE_POOL).clone(){return Ok(pool);}
    let pool=Arc::new(SynchronizedPool::with_lock(50,crate::native_message::pool_sync())?);
    *lock(&MESSAGE_POOL)=Some(pool.clone());Ok(pool)
}
/// Native projection of the same PooledLambdaImpl in Message.callback. The wrapper
/// issues no identity and has no second function/args fields or independent pool.
struct MessageCallback { runnable:Arc<PooledRunnable> }
impl crate::native_message::RustMessageCallback for MessageCallback {
    fn identity(&self)->CallbackToken {self.runnable.token}
    fn class_name_utf16(&self)->Option<Vec<u16>>{
        Some(RUNNABLE_CLASS.clone())
    }
    unsafe fn run(&self)->Result<(),CallbackFailure>{self.runnable.run()}
}

impl PooledRunnable {
    /// Original sPool.acquire followed by a new object only on a pool miss.
    /// The caller's typed record contains the reached two/three bound args;
    /// no placeholders, arbitrary function signatures or Message pool are used.
    pub fn obtain(invocation:Arc<dyn Invocation>)->Result<Arc<Self>,CallbackFailure>{
        let pool=pool()?;
        let this=pool.acquire()?.unwrap_or_else(||Arc::new(Self{
            fields:Mutex::new(Fields{invocation:None,arity:Arity::Two,flags:0}),token:CallbackToken::new()}));
        let arity=invocation.arity();
        let retired={let mut fields=lock(&this.fields);fields.flags&=!RECYCLED;fields.arity=arity;
            std::mem::replace(&mut fields.invocation,Some(invocation))};
        // Even a replaced stale original argument retires outside storage.
        drop(retired);Ok(this)
    }
    /// Original PooledLambda.obtainMessage(HexConsumer,...): one Message.sPoolSync
    /// acquisition spans the same message-callback pool and actual Message.obtain.
    /// what/arg1/arg2/obj stay at the original defaults; Handler.sendMessage later
    /// sets the original target. Cancel/reject does not run or recycle the lambda.
    pub fn obtain_message(invocation:Arc<dyn Invocation>)
        ->Result<crate::native_message::ObtainedMessage,CallbackFailure>{
        let sync=crate::native_message::pool_sync();
        let _message_pool=sync.enter();
        let pool=message_pool()?;
        let this=pool.acquire()?.unwrap_or_else(||Arc::new(Self{
            fields:Mutex::new(Fields{invocation:None,arity:Arity::Six,flags:0}),
            token:CallbackToken::new()}));
        let retired={let mut fields=lock(&this.fields);fields.flags&=!RECYCLED;
            fields.flags|=MESSAGE_CALLBACK_POOL;fields.arity=invocation.arity();
            std::mem::replace(&mut fields.invocation,Some(invocation))};
        drop(retired);
        let message=crate::native_message::obtain_with_callback(None);
        let this=this.recycle_on_use();
        message.set_callback(Some(Arc::new(MessageCallback { runnable: this })));
        Ok(message)
    }
    /// Original recycleOnUse returns this SAME Runnable, not a wrapper task.
    pub fn recycle_on_use(self:Arc<Self>)->Arc<Self>{lock(&self.fields).flags|=RECYCLE_ON_USE;self}
    /// Original run invokes the stateless method with its same bound args,
    /// and executes doRecycle in finally on success AND original Throwable.
    pub fn run(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let invocation={let fields=lock(&self.fields);
            if fields.flags&RECYCLED!=0{
                drop(fields);
                let hash=Arc::as_ptr(self)as usize as u32;
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &format!("Instance is recycled: <recycled PooledLambda@{hash:x}>")
                        .to_utf16_vec())));
            }
            // popArg only clears an invocation-time placeholder; these
            // obtainRunnable overloads have exclusively bound arguments.
            // Their same callback/id/value therefore remain in mArgs through
            // invocation and re-entry, until doRecycle's finally clears them.
            fields.invocation.clone()
        };
        let result=match invocation.as_ref(){Some(invocation)=>invocation.invoke(),
            // No admitted obtain creates an absent stateless method record.
            None=>Err(native_throwable_sdk::null_pointer_failure())};
        let result=result;
        drop(invocation);
        // Read the CURRENT flags, as the original finally does; do not invent
        // a generation gate or automatically recycle an unexecuted Runnable.
        let recycle_on_use={lock(&self.fields).flags&RECYCLE_ON_USE!=0};
        if recycle_on_use{self.recycle()?;}
        result
    }
    /// Original explicit recycle is a no-op once already recycled. It clears
    /// function/args before publishing to sPool, including when that pool is full.
    pub fn recycle(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let (retired,from_message_pool)={let mut fields=lock(&self.fields);
            if fields.flags&RECYCLED!=0{return Ok(());}
            let from_message_pool=fields.flags&MESSAGE_CALLBACK_POOL!=0;
            fields.flags=RECYCLED;(fields.invocation.take(),from_message_pool)
        };
        // Callback, APP payload and independent source retirement all finish
        // before acquiring the original pool lock. Only cleared Frame objects
        // are stored there; no foreign release crosses either storage lock.
        drop(retired);
        let pool=if from_message_pool{message_pool()?}else{pool()?};
        pool.release(Some(self))?;Ok(())
    }
    /// Same public Runnable declaration for an original Executor/Handler call.
    /// The independent source lasts through invoke and release RETURN. Missing
    /// generic diagnostic projection is not replaced by default Object text:
    /// PooledLambdaImpl has its OWN toString override, outside this run path.
    pub fn runnable(self:&Arc<Self>)->runnable_abi::Runnable{
        runnable_abi::Runnable{instance:unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(),retain,release) },
            callback_token:self.token.as_raw(),run,class_name:RUNNABLE_CLASS.as_ptr(),
            class_name_length:RUNNABLE_CLASS.len(),owner_local:false}
    }
}
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<PooledRunnable>());}
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<PooledRunnable>()));}
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn run(data:*const c_void)->*mut c_void{
    Arc::increment_strong_count(data.cast::<PooledRunnable>());
    let this=Arc::from_raw(data.cast::<PooledRunnable>());
    this.run().err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
