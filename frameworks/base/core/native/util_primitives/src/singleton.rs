// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/Singleton.java.
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc,Mutex};
/// Same lazily assigned mInstance, protected by this object's recursive monitor.
/// Holding table: instance / member / original created object / overwrite or drop.
/// The virtual create body is borrowed for a call, never stored as a capture.
pub struct Singleton<T:?Sized>{instance:Mutex<Option<Arc<T>>>,monitor:Monitor}
/// Original abstract create method; a subclass must supply its actual body.
pub trait SingletonFactory<T:?Sized>{
    /// Constructs the subclass's nullable object, retaining original errors.
    fn create(&self)->Result<Option<Arc<T>>,CallbackFailure>;
}
impl<T:?Sized,F:Fn()->Result<Option<Arc<T>>,CallbackFailure>> SingletonFactory<T> for F{
    fn create(&self)->Result<Option<Arc<T>>,CallbackFailure>{self()}
}
impl<T:?Sized> Default for Singleton<T>{fn default()->Self{Self::new()}}
impl<T:?Sized> Singleton<T>{
    /// Original empty constructor and null instance field.
    pub fn new()->Self{Self{instance:Mutex::new(None),monitor:Monitor::new()}}
    /// Original final get; create is this subclass's actual override. A null or
    /// failed creation is not cached. Reentrant creation may overwrite a value
    /// published by a nested get, exactly where Java assigns mInstance.
    pub fn get(&self,factory:&impl SingletonFactory<T>)
        ->Result<Option<Arc<T>>,CallbackFailure>{
        let _monitor=self.monitor.enter();
        let current={self.instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        if current.is_some(){return Ok(current)}
        let value=factory.create()?;
        let old={std::mem::replace(&mut *self.instance.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),value.clone())};
        drop(old);Ok(value)
    }
}
