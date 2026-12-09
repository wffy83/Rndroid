// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/CrossWindowBlurListeners.java
// Copyright (C) 2021 The Android Open Source Project

//! Original CrossWindowBlurListeners singleton, one sLock and same ArrayMap.
//! The Frame static field is the original external root of its strong listener
//! keys and queued tasks. Callback data explicitly owns its registration captures.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_array_map;
#[path="abi.rs"]pub(crate) mod abi;
use abi::{Listener,ListenerIdentity};
use native_application_abi::{Reference, SharedReference};
use native_array_map::{ArrayMap,KeyHash};
use native_handler_runtime::{CallbackFailure,HandlerExecutor,Handler,Looper};
use native_monitor_client::Monitor;
use binder::StatusCode;
use binder::binder_impl::BorrowedParcel;
use native_binder_constructor_abi::{Bytes,Implementation,Method};
use std::{ffi::c_void,sync::{Arc,Mutex,Weak}};
type Result<T>=std::result::Result<T,CallbackFailure>;
static INSTANCE:Mutex<Option<Arc<CrossWindowBlurListeners>>>=Mutex::new(None);
static LOCK:once_cell::sync::Lazy<Monitor>=once_cell::sync::Lazy::new(Monitor::new);
// API construction requires self-owned MAIN data. The registry/queued Arc
// owns it directly; ordinary delivery borrows it without a field-graph root.
struct Registered{listener:Listener}
impl Registered{
    fn new(listener:&Listener)->Arc<Self>{Arc::new(Self{listener:listener.clone()})}
    unsafe fn invoke(&self,enabled:bool)->Result<()>{
        let mut original=std::ptr::null();
        checked((self.listener.value.borrow_operation())(self.listener.value.owner().as_ptr(),&mut original))?;
        let original=original.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        checked((self.listener.invoke)(original,enabled))
    }
}
#[derive(Clone)]struct Key{identity:u64,hash:i32,listener:Option<Arc<Registered>>}
impl KeyHash for Key{fn original_hash(&self)->i32{self.hash}}
impl PartialEq for Key{fn eq(&self,other:&Self)->bool{self.identity==other.identity}}
impl Eq for Key{}
struct State{listeners:ArrayMap<Key,Arc<HandlerExecutor>>,attached:bool,enabled:bool}
struct CrossWindowBlurListeners{internal:SharedReference,_main_handler:Handler,state:Mutex<State>}
impl CrossWindowBlurListeners{
    fn instance()->Result<Arc<Self>>{
        if let Some(value)=INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        let _lock=LOCK.enter();
        if let Some(value)=INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        // Original field initialization: Internal Stub, then ArrayMap, then
        // Handler(mainLooper). No failed constructor publishes this singleton.
        let binding=Arc::new(Internal{owner:Mutex::new(Weak::new())});
        let internal=new_internal(binding.clone())?;
        let listeners=ArrayMap::new();
        let handler=Handler::new_on_queue(Looper::main_queue().as_ref())?;
        let same=Arc::new(Self{internal,state:Mutex::new(State{listeners,attached:false,enabled:false}),_main_handler:handler});
        *binding.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Arc::downgrade(&same);
        let old=INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(same.clone());drop(old);Ok(same)
    }
    fn attach_if_needed(&self)->Result<()>{
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attached{return Ok(());}
        let peer=crate::native_framework_binder::binder_from_logical(self.internal.as_reference())?;
        match crate::native_window_manager_global::register_cross_window_blur_listener(Some(peer)){
            Ok(enabled)=>{let mut state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.enabled=enabled;state.attached=true;Ok(())},
            Err(error)if error.remote_exception=>{crate::native_log_output::debug(crate::native_log_output::MAIN,
                "CrossWindowBlurListeners","Could not register ICrossWindowBlurEnabledListener");Ok(())},
            Err(error)=>Err(error.original),
        }
    }
    fn notify(listener:Arc<Registered>,executor:Arc<HandlerExecutor>,enabled:bool)->Result<()>{
        // Actual Context HandlerExecutor always posts to its SAME H, including
        // on MAIN. A rejected execute is not an inline callback or false success.
        executor.execute_fallible_original(move||unsafe{listener.invoke(enabled)})
    }
    fn add(&self,executor:Option<&SharedReference>,listener:Option<&Listener>)->Result<()>{
        let listener=listener.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"listener cannot be null".to_utf16_vec())))?;
        let executor=executor.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"executor cannot be null".to_utf16_vec())))?;
        let executor=crate::native_handler_executor_reference::acquire(executor)?;
        let _lock=LOCK.enter();self.attach_if_needed()?;
        // No source acquire, APP borrow, code release or final foreign
        // destruction executes under this short representation storage guard.
        let registered=Registered::new(listener);
        let key=Key{identity:listener.key.identity,hash:listener.key.hash,listener:Some(registered.clone())};
        let (old,enabled)={let mut state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old=state.listeners.try_insert(key,executor.clone()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            (old,state.enabled)};
        drop(old);
        Self::notify(registered,executor,enabled)
    }
    fn remove(&self,listener:Option<&ListenerIdentity>)->Result<()>{
        let listener=listener.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"listener cannot be null".to_utf16_vec())))?;
        let _lock=LOCK.enter();let key=Key{identity:listener.identity,hash:listener.hash,listener:None};
        let (previous,old,unregister)={let mut state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous=state.listeners.iter().find(|(stored,_)|*stored==&key).map(|(stored,_)|stored.clone());
            let old=state.listeners.remove(&key);(previous,old,state.attached&&state.listeners.is_empty())};
        drop(old);drop(previous);
        if unregister{let peer=crate::native_framework_binder::binder_from_logical(self.internal.as_reference())?;
            match crate::native_window_manager_global::unregister_cross_window_blur_listener(Some(&peer)){
            Ok(())=>self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attached=false,
            Err(error)if error.remote_exception=>{crate::native_log_output::debug(crate::native_log_output::MAIN,
                "CrossWindowBlurListeners","Could not unregister ICrossWindowBlurEnabledListener");},
            Err(error)=>return Err(error.original),
        }}Ok(())
    }
    fn changed(&self,enabled:bool)->Result<()>{
        let _lock=LOCK.enter();self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled=enabled;
        let _identity=native_binder_process::BinderCallingIdentity::clear();
        let mut index=0;
        loop{
            let next={let state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let selected=state.listeners.iter().nth(index).map(|(key,executor)|(key.listener.as_ref().expect("stored original Consumer").clone(),executor.clone()));
                selected};
            let Some((listener,executor))=next else{break;};
            Self::notify(listener,executor,enabled)?;index+=1;
        }Ok(())
    }
}
struct Internal{owner:Mutex<Weak<CrossWindowBlurListeners>>}
fn bytes(text:&str)->Bytes{Bytes{data:text.as_ptr(),length:text.len()}}
fn internal_reference(value:&Arc<Internal>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(),retain_internal,release_internal) }}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_internal(data:*const c_void){Arc::increment_strong_count(data.cast::<Internal>());}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_internal(data:*const c_void){drop(Arc::from_raw(data.cast::<Internal>()));}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_peer(data:*mut c_void){drop(Box::from_raw(data.cast::<Arc<Internal>>()));}
fn new_internal(binding:Arc<Internal>)->Result<SharedReference>{
    let source=internal_reference(&binding);
    let implementation=Implementation{context:Box::into_raw(Box::new(binding)).cast(),release:release_peer,on_transact};
    let methods=[Method{code:1,name:bytes("onCrossWindowBlurEnabledChanged"),
        trace:bytes("AIDL::java::ICrossWindowBlurEnabledListener::onCrossWindowBlurEnabledChanged::server")}];
    let logical=unsafe{crate::native_framework_binder::new_attached_logical(implementation,Some(&source),
        b"android.view.ICrossWindowBlurEnabledListener",
        b"android.view.CrossWindowBlurListeners$BlurEnabledListenerInternal",&methods,false,None)};
    Ok(unsafe { SharedReference::from_owned(logical) })
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(context:*mut c_void,code:u32,input:*const c_void,
    _reply:*mut c_void,status:*mut i32)->*mut c_void{
    if code!=1{status.write(StatusCode::UNKNOWN_TRANSACTION as i32);return std::ptr::null_mut();}
    finish((||{let data=BorrowedParcel::from_raw(input.cast_mut().cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let enabled=native_binder_death::proxy::read_int(&data)!=0;
        crate::native_parcel_owner::enforce_no_data_avail(&data)?;
        let same=(&*context.cast::<Arc<Internal>>()).owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        same.changed(enabled)
    })())
}
fn checked(failure:*mut c_void)->Result<()>{if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}}
fn finish(result:Result<()>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
fn reference(value:Arc<CrossWindowBlurListeners>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain,release, REFERENCE_CLASS.identity()) }}
// API: M:android.view.CrossWindowBlurListeners#getInstance()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<CrossWindowBlurListeners>());}
// API: M:android.view.CrossWindowBlurListeners#getInstance()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<CrossWindowBlurListeners>()));}
unsafe fn receiver<'a>(value:*const Reference)->Result<&'a CrossWindowBlurListeners>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(None));}
    Ok(&*value.as_ptr().cast())
}
/// # Safety
/// Writable owned result of the actual same singleton API.
// API: M:android.view.CrossWindowBlurListeners#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_cross_window_blur_sdk_instance(out:*mut Reference)->*mut c_void{
    // getInstance is an active use of this original class, just like reading
    // its final static capability. Initialize that field before sInstance.
    let _supported=*super::SUPPORTED;
    finish(CrossWindowBlurListeners::instance().map(|same|out.write(reference(same))))
}
/// # Safety
/// Actual callback capability/executor/result remain live to synchronous RETURN.
// API: M:android.view.CrossWindowBlurListeners#addListener(java.util.concurrent.Executor,java.util.function.Consumer<java.lang.Boolean>)
#[no_mangle]
pub unsafe extern "C" fn native_cross_window_blur_sdk_add(receiver_value:*const Reference,executor:*const SharedReference,listener:*const Listener)->*mut c_void{
    finish(receiver(receiver_value).and_then(|same|same.add(executor.as_ref(),listener.as_ref())))
}
/// # Safety
/// Same singleton and original nullable callback identity remain borrowed.
// API: M:android.view.CrossWindowBlurListeners#removeListener(java.util.function.Consumer<java.lang.Boolean>)
#[no_mangle]
pub unsafe extern "C" fn native_cross_window_blur_sdk_remove(receiver_value:*const Reference,listener:*const ListenerIdentity)->*mut c_void{
    finish(receiver(receiver_value).and_then(|same|same.remove(listener.as_ref())))
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
