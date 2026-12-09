// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BufferInfo, ActiveBuffer and HistoricalBuffer allocations.
//! Partial construction after linkToDeath is intentionally not rolled back.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_shared_memory;

use super::{GraphicsStatsService,Result,CallbackFailure,units,now,lock,boundary,is_io,status_failure};
use native_application_abi::Reference;
use binder::{Strong,SpIBinder};
use crate::native_graphics_stats::IGraphicsStatsCallback;
use crate::native_shared_memory::SharedMemory;
use native_core_oj::native_direct_buffer::MappedByteBuffer;
use native_binder_death::BinderDeathRecipient;
use crate::native_parcel_file_descriptor::ParcelFileDescriptor;
use std::{any::Any,ffi::c_void,sync::{Arc,Weak,Mutex,atomic::{AtomicI64,Ordering}}};
pub(super) struct BufferInfo{
    pub(super) package:Vec<u16>,
    pub(super) version:i64,
    pub(super) start:i64,
    pub(super) end:AtomicI64,
}
pub(super) struct ActiveBuffer{
    identity:native_handler_runtime::ObjectToken,
    pub(super) info:Arc<BufferInfo>,
    pub(super) uid:i32,
    pub(super) pid:i32,
    pub(super) callback:Strong<dyn IGraphicsStatsCallback>,
    token:SpIBinder,
    recipient:BinderDeathRecipient,
    memory:Mutex<Option<Arc<SharedMemory>>>,
    mapping:Mutex<Option<MappedByteBuffer>>,
    owner:Weak<GraphicsStatsService>,
}
// The original DeathRecipient's strong global reference to ActiveBuffer also
// owns its actual enclosing service. This lease exists only for this remote
// registration, never in ActiveBuffer's own inward outer field.
struct DeathOwner{_active:Arc<ActiveBuffer>,_outer:Arc<GraphicsStatsService>}
impl ActiveBuffer{
    pub(super) fn object_token(&self)->native_handler_runtime::ObjectToken{self.identity}
    pub(super) fn new(owner:&Arc<GraphicsStatsService>,callback:Option<Strong<dyn IGraphicsStatsCallback>>,
        uid:i32,pid:i32,package:Option<&[u16]>,version:i64)->Result<Arc<Self>>{
        let package=package.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut package_copy=Vec::new();package_copy.try_reserve_exact(package.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        package_copy.extend_from_slice(package);
        let info=Arc::new(BufferInfo{package:package_copy,version,start:now(),end:AtomicI64::new(0)});
        let callback=callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token=callback.as_binder();
        let value=Arc::new_cyclic(|same:&Weak<Self>|{
            let capture=same.clone();
            Self{identity:native_handler_runtime::ObjectToken::new(),info,uid,pid,callback,token,owner:Arc::downgrade(owner),
                memory:Mutex::new(None),mapping:Mutex::new(None),
                recipient:BinderDeathRecipient::new_fallible(move |_|{
                    let active=capture.upgrade().ok_or_else(||boundary("original registered ActiveBuffer retired"))?;
                    active.binder_died()
                })}
        });
        value.recipient.link_rooted(&value.token,&Arc::new(DeathOwner{_active:value.clone(),_outer:owner.clone()}))
            .map_err(|error|status_failure(error.original_link_exception_status()))?;
        // link is already externally registered. Preserve each subsequent
        // assignment and failure; no RAII rollback unlinks this recipient.
        let memory=SharedMemory::create(Some(&format!("GFXStats-{pid}").encode_utf16().collect::<Vec<_>>()),owner.ashmem_size)
            .map_err(memory_error)?;
        *lock(&value.memory)=Some(memory.clone());
        let mapping=memory.map_read_write().map_err(memory_error)?;
        *lock(&value.mapping)=Some(mapping);
        {
            let mapping=lock(&value.mapping);
            let mapping=mapping.as_ref().expect("assigned mMapping");
            mapping.position(0).map_err(buffer_failure)?;
            unsafe{mapping.put_bytes(&owner.zero_data).map_err(buffer_failure)?;}
        }
        Ok(value)
    }
    pub(super) fn package(&self)->String{String::from_utf16(&self.info.package)
        .expect("AppOps checked scalar package from original request")}
    pub(super) fn start_time(&self)->i64{self.info.start}
    pub(super) fn binder_died(self:&Arc<Self>)->Result<()>{
        // The temporary Native outer lease protects exactly this old service
        // while unlink removes its registered global-reference lease.
        let owner=self.owner.upgrade().ok_or_else(||boundary("ActiveBuffer outer service retired"))?;
        self.recipient.unlink_registration(&self.token)
            .map_err(|error|status_failure(error.unlink_exception_status()))?;
        owner.process_died(self)
    }
    pub(super) fn close_all(&self)->Result<()>{
        let mapping=lock(&self.mapping).clone();
        if let Some(mapping)=mapping{
            // Original call's existing serialization: reached only after the
            // service removed this buffer or while it holds the same mLock.
            unsafe{SharedMemory::unmap(Some((&mapping).into()))?;}
            let retired=lock(&self.mapping).take();drop(retired);
        }
        let memory=lock(&self.memory).clone();
        if let Some(memory)=memory{
            memory.close()?;
            let retired=lock(&self.memory).take();drop(retired);
        }Ok(())
    }
    pub(super) fn pfd(&self)->Result<Arc<ParcelFileDescriptor>>{
        let memory=lock(&self.memory).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        memory.get_fd_dup().map_err(|error|{
            if is_io(&error){
                match native_throwable_sdk::retained_cause(&error){
                    Some(cause)=>native_throwable_sdk::illegal_state_message_cause(
                        Some(&units("Failed to get PFD from memory file")),cause),
                    None=>error,
                }
            }else{error}
        })
    }
    fn read_bytes(&self,data:&mut[u8])->Result<()>{
        let mapping=lock(&self.mapping);
        let mapping=mapping.as_ref().ok_or_else(||native_throwable_sdk::io_message(
            Some(&units("SharedMemory has been deactivated"))))?;
        mapping.position(0).map_err(buffer_failure)?;
        // No callback/foreign view operation is performed while this bounded
        // raw byte read holds its per-buffer language storage guard.
        unsafe{mapping.get_bytes(data).map_err(buffer_failure)}
    }
}
pub(super) struct HistoricalBuffer{
    identity:native_handler_runtime::ObjectToken,
    identity_hash:std::sync::OnceLock<i32>,
    // Original HistoricalBuffer.this$0: this is an actual escaping object,
    // never stored in the service's ActiveBuffer fields, so no inward cycle.
    pub(super) _owner:Arc<GraphicsStatsService>,
    pub(super) info:Arc<BufferInfo>,
    pub(super) data:Vec<u8>,
}
impl HistoricalBuffer{
    pub(super) fn object_token(&self)->native_handler_runtime::ObjectToken{self.identity}
    pub(super) fn new(owner:&Arc<GraphicsStatsService>,active:&Arc<ActiveBuffer>)->Result<Arc<Self>>{
        // Its instance initializer allocates the original mData before the
        // body aliases SAME mInfo and writes the new end time.
        let mut data=Vec::new();data.try_reserve_exact(owner.ashmem_size as usize)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        data.resize(owner.ashmem_size as usize,0);
        let info=active.info.clone();info.end.store(now(),Ordering::Relaxed);
        active.read_bytes(&mut data)?;
        Ok(Arc::new(Self{identity:native_handler_runtime::ObjectToken::new(),
            identity_hash:std::sync::OnceLock::new(),_owner:owner.clone(),info,data}))
    }
}
impl crate::native_message::RustMessageObject for HistoricalBuffer{
    fn as_any(&self)->&dyn Any{self}
    fn identity(&self)->native_handler_runtime::ObjectToken{
        self.object_token()
    }
    unsafe fn to_string_utf16(&self)->Result<Option<Vec<u16>>>{
        let hash=*self.identity_hash.get_or_init(||{
            extern "C"{fn arc4random()->u32;}
            (arc4random()&0x7fff_ffff).max(1)as i32
        });
        native_object_sdk::default_to_string(
            "android.graphics.GraphicsStatsService$HistoricalBuffer",hash).map(Some)
    }
}
fn memory_error(error:native_shared_memory::MemoryError)->CallbackFailure{
    match error.rethrow_as_io(){Some(io)=>io,None=>error.into_callback_failure()}
}
fn buffer_failure(code:i32)->CallbackFailure{match code{
    1=>native_throwable_sdk::illegal_state_message(Some(&units("buffer is inaccessible"))),
    2|3|4=>native_throwable_sdk::illegal_argument_message(None),
    // These are outside the actual fixed-size, position-zero mData access
    // profile. Preserve an explicit boundary, not a guessed IOException.
    _=>boundary("unpaired original DirectByteBuffer bounds/write exception"),
}}
pub(super) fn active_reference(value:&Arc<ActiveBuffer>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain_active,release_active, ACTIVE_REFERENCE_CLASS.identity()) }
}
/// # Safety
/// Only this class-issued original resident Core list element is accepted.
pub(super) unsafe fn active_from_reference(reference:&Reference)->Result<Arc<ActiveBuffer>>{
    if !reference.has_class(ACTIVE_REFERENCE_CLASS.identity()){
        return Err(boundary("Core ArrayList member is not original ActiveBuffer"));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<ActiveBuffer>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<ActiveBuffer>()))
}
// API: M:java.util.Collection#add(E), M:java.util.ArrayList#get(int), M:java.util.Collection#toArray()
unsafe extern "C" fn retain_active(data:*const c_void){Arc::increment_strong_count(data.cast::<ActiveBuffer>());}
// API: M:java.util.Collection#add(E), M:java.util.ArrayList#get(int), M:java.util.Collection#toArray()
unsafe extern "C" fn release_active(data:*const c_void){drop(Arc::from_raw(data.cast::<ActiveBuffer>()));}
pub(super) fn historical_reference(value:&Arc<HistoricalBuffer>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain_historical,release_historical, HISTORICAL_REFERENCE_CLASS.identity()) }
}
pub(super) unsafe fn historical_from_reference(reference:&Reference)->Result<Arc<HistoricalBuffer>>{
    if !reference.has_class(HISTORICAL_REFERENCE_CLASS.identity()){
        return Err(boundary("Core ArrayList member is not original HistoricalBuffer"));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<HistoricalBuffer>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<HistoricalBuffer>()))
}
// API: M:java.util.Collection#add(E), M:java.util.ArrayList#get(int)
unsafe extern "C" fn retain_historical(data:*const c_void){Arc::increment_strong_count(data.cast::<HistoricalBuffer>());}
// API: M:java.util.Collection#add(E), M:java.util.ArrayList#get(int)
unsafe extern "C" fn release_historical(data:*const c_void){drop(Arc::from_raw(data.cast::<HistoricalBuffer>()));}

static ACTIVE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static HISTORICAL_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
