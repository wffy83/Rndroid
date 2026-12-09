// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LooperIdleLock: the LoaderTask's SAME monitor, not another wait set.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure,IdleHandler,IdleHandlerToken,MessageQueue};
use native_monitor_client::{Monitor,Guard,WaitError};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};

pub struct LooperIdleLock {
    lock:Arc<Monitor>,
    // Java's mLock retains this exact LoaderTask object, not only its monitor
    // allocation. Its original captured fields live until idle registration ends.
    _lock_owner:Arc<crate::model::loader_task::LoaderTask>,
    is_locked:AtomicBool,
    queue:MessageQueue,
    token:Mutex<Option<IdleHandlerToken>>,
}
impl LooperIdleLock {
    /// Called while holding the passed original LoaderTask monitor. The MAIN
    /// idle callback cannot pass its synchronized block before registration ends.
    pub fn new(task:Arc<crate::model::loader_task::LoaderTask>,queue:MessageQueue,source:&Reference)
        ->Result<Arc<Self>,CallbackFailure>{
        let lock=task.monitor();
        let idle=Arc::new(Self{lock,_lock_owner:task,is_locked:AtomicBool::new(true),queue,token:Mutex::new(None)});
        // This actual API keeps source in resident Runtime, outside the APP
        // listener, through the callback and final listener release return.
        let token=idle.queue.add_idle_handler_with_source(idle.clone(),source);
        *idle.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Some(token);
        Ok(idle)
    }
    pub fn await_locked(&self,guard:&Guard<'_>,millis:i64)->Result<bool,CallbackFailure>{
        if self.is_locked.load(Ordering::SeqCst){
            match guard.wait(millis,0){
                Ok(())|Err(WaitError::Interrupted)=>{},
                Err(WaitError::InvalidTimeout)=>return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"timeout value is negative".to_utf16_vec()))),
            }
        }
        Ok(self.is_locked.load(Ordering::SeqCst))
    }
}
impl IdleHandler for LooperIdleLock {
    fn queue_idle(&self)->Result<bool,CallbackFailure>{
        {
            let guard=self.lock.enter();
            self.is_locked.store(false,Ordering::SeqCst);
            guard.notify_one();
        }
        let token=*self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(token)=token{self.queue.remove_idle_handler(token);}
        Ok(false)
    }
}
