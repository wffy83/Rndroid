// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 RemoteAnimationDefinition/Adapter, with their original SparseArray
//! and logical IRemoteAnimationRunner field. Only actual native operations publish a peer.

#[cfg(not(native_framework_libcore))]
extern crate self as native_remote_animation;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_sparse_array;

use binder::{binder_impl::BorrowedParcel,SpIBinder};
use native_application_abi::SharedReference;
use native_binder_death::BinderDeathRecipient;
use native_handler_runtime::CallbackFailure;
use crate::native_sparse_array::{SparseArray,SparseValue};
use std::sync::{Arc,Mutex};
mod sdk;
mod runner_sdk;
pub use sdk::{adapter_from_sdk_reference, definition_from_sdk_reference};

enum Runner{Native(SpIBinder),Logical(SharedReference)}
/// Original adapter fields, including server-assigned calling identity.
pub struct RemoteAnimationAdapter{
    runner:Option<Runner>,duration:i64,status_bar_transition_delay:i64,
    change_needs_snapshot:bool,calling_application:Option<SpIBinder>,calling:Mutex<(i32,i32)>,
}
impl RemoteAnimationAdapter{
    /// Retains the original nullable runner and supplied animation timing/snapshot fields.
    pub fn new(runner:Option<SpIBinder>,duration:i64,delay:i64,snapshot:bool)->Arc<Self>{
        Self::with_runner(runner.map(Runner::Native),duration,delay,snapshot,None)
    }
    fn with_runner(runner:Option<Runner>,duration:i64,delay:i64,snapshot:bool,application:Option<SpIBinder>)->Arc<Self>{
        Arc::new(Self{runner,duration,status_bar_transition_delay:delay,change_needs_snapshot:snapshot,
            calling_application:application,calling:Mutex::new((0,0))})
    }
    /// Original calling-application overload, with changeNeedsSnapshot defaulting false.
    pub fn with_calling_application(runner:Option<SpIBinder>,duration:i64,delay:i64,application:Option<SpIBinder>)->Arc<Self>{
        Self::with_runner(runner.map(Runner::Native),duration,delay,false,application)
    }
    /// Actual asBinder/native boundary, not an eager constructor side effect.
    pub fn runner(&self)->Result<Option<SpIBinder>,CallbackFailure>{
        self.runner.as_ref().map(|runner|match runner{
            Runner::Native(value)=>Ok(value.clone()),
            Runner::Logical(value)=>crate::native_framework_binder::binder_from_logical(value.as_reference()),
        }).transpose()
    }
    /// Original stored animation duration.
    pub fn duration(&self)->i64{self.duration}
    /// Original stored status-bar transition delay.
    pub fn status_bar_transition_delay(&self)->i64{self.status_bar_transition_delay}
    /// Original stored change-needs-snapshot flag.
    pub fn change_needs_snapshot(&self)->bool{self.change_needs_snapshot}
    /// Borrows the same nullable application-thread Binder.
    pub fn calling_application(&self)->Option<&SpIBinder>{self.calling_application.as_ref()}
    /// Reads the calling pid and uid from this same adapter's synchronized fields.
    pub fn calling_pid_uid(&self)->(i32,i32){*lock(&self.calling)}
    /// Assigns the original server-supplied pid and uid to this same adapter.
    pub fn set_calling_pid_uid(&self,pid:i32,uid:i32){*lock(&self.calling)=(pid,uid);}
    /// Writes this adapter's original Parcelable body.
    pub fn write_body(&self,parcel:&mut BorrowedParcel<'_>)->Result<(),CallbackFailure>{
        parcel.write(&self.runner()?).map_err(parcel_failure)?;
        parcel.write(&self.duration).map_err(parcel_failure)?;
        parcel.write(&self.status_bar_transition_delay).map_err(parcel_failure)?;
        parcel.write(&(self.change_needs_snapshot as i32)).map_err(parcel_failure)?;
        parcel.write(&self.calling_application).map_err(parcel_failure)
    }
    /// Reads the original Parcelable body; Binder calling identity is assigned by ATMS later.
    pub fn read_body(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let runner:Option<SpIBinder>=parcel.read().map_err(parcel_failure)?;
        let duration=parcel.read().map_err(parcel_failure)?;
        let delay=parcel.read().map_err(parcel_failure)?;
        let snapshot=parcel.read::<i32>().map_err(parcel_failure)?!=0;
        let application=parcel.read().map_err(parcel_failure)?;
        Ok(Self::with_runner(runner.map(Runner::Native),duration,delay,snapshot,application))
    }
}
struct Entry{adapter:Option<Arc<RemoteAnimationAdapter>>,activity_type_filter:i32}
/// Original one SparseArray, keyed by the old transition integer.
pub struct RemoteAnimationDefinition{entries:Mutex<SparseArray<Arc<Entry>>>}
impl RemoteAnimationDefinition{
    /// Constructs the original definition with its empty SparseArray.
    pub fn new()->Result<Arc<Self>,CallbackFailure>{Self::with_capacity(0)}
    fn with_capacity(capacity:i32)->Result<Arc<Self>,CallbackFailure>{
        Ok(Arc::new(Self{entries:Mutex::new(SparseArray::try_with_capacity(capacity)?)}))
    }
    /// Original transition mapping replacement, retaining the same nullable adapter.
    pub fn add_remote_animation(&self,transit:i32,activity_type_filter:i32,
        adapter:Option<Arc<RemoteAnimationAdapter>>)->Result<(),CallbackFailure>{
        let entry=Arc::new(Entry{adapter,activity_type_filter});
        // An outer input reference survives failed value-array growth. Retired
        // entries are released only after the original SparseArray storage loan.
        let result=lock(&self.entries).put(transit,entry.clone());
        let result=match result{Ok(old)=>{drop(old);Ok(())},Err(error)=>Err(error)};
        // This independent incoming guard is still needed on failed growth:
        // its final runner/source destruction must not occur under entries.
        // Retire it after the old entry/CF result, in the original return scope.
        drop(entry);
        result
    }
    /// Returns the same mapped adapter only when its original activity-type filter matches.
    pub fn adapter(&self,transit:i32,activity_types:&[i32])->Option<Arc<RemoteAnimationAdapter>>{
        let entry=lock(&self.entries).get(transit)?;
        if entry.activity_type_filter==0||activity_types.contains(&entry.activity_type_filter){entry.adapter.clone()}else{None}
    }
    /// Original hasTransition query, including its activity-type filter.
    pub fn has_transition(&self,transit:i32,activity_types:&[i32])->bool{self.adapter(transit,activity_types).is_some()}
    /// Propagates the caller identity through the original reverse live sparse traversal.
    pub fn set_calling_pid_uid(&self,pid:i32,uid:i32)->Result<(),CallbackFailure>{
        let mut index=lock(&self.entries).api_size()-1;
        while index>=0{
            let slot=lock(&self.entries).value_at_compacted(index)?;
            let entry=match slot{SparseValue::Null=>return Err(native_throwable_sdk::null_pointer_failure()),
                SparseValue::Value(entry)=>entry,SparseValue::Deleted=>return Err(native_throwable_sdk::class_cast_message(Some(
                    &"java.lang.Object cannot be cast to android.view.RemoteAnimationDefinition$RemoteAnimationAdapterEntry".encode_utf16().collect::<Vec<_>>()))) };
            entry.adapter.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_calling_pid_uid(pid,uid);
            index-=1;
        }Ok(())
    }
    /// Links each original runner to the same recipient and independently rooted owner.
    pub fn link_to_death<T:Send+Sync+'static>(&self,recipient:&BinderDeathRecipient,root:&Arc<T>)->Result<(),CallbackFailure>{
        let mut index=0;
        while index<lock(&self.entries).api_size(){
            let slot=lock(&self.entries).value_at_compacted(index)?;
            let entry=match slot{SparseValue::Null=>return Err(native_throwable_sdk::null_pointer_failure()),
                SparseValue::Value(entry)=>entry,SparseValue::Deleted=>return Err(native_throwable_sdk::class_cast_message(Some(
                    &"java.lang.Object cannot be cast to android.view.RemoteAnimationDefinition$RemoteAnimationAdapterEntry".encode_utf16().collect::<Vec<_>>()))) };
            let adapter=entry.adapter.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let runner=adapter.runner()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Err(error)=recipient.link_rooted(&runner,root){
                if error.is_remote_failure(){
                    crate::native_log_output::error(crate::native_log_output::SYSTEM,"RemoteAnimationDefinition","Failed to link to death recipient");
                    return Ok(());
                }
                return Err(native_binder_failure_sdk::status_to_callback_failure(error.original_link_exception_status()));
            }
            index+=1;
        }Ok(())
    }
    /// Writes the original sparse keys and nullable entry/adapter fields in Parcel order.
    pub fn write_to_parcel(&self,parcel:&mut BorrowedParcel<'_>)->Result<(),CallbackFailure>{
        let size=lock(&self.entries).api_size();
        parcel.write(&size).map_err(parcel_failure)?;
        for index in 0..size{
            let key=lock(&self.entries).key_at_compacted(index)?;
            parcel.write(&key).map_err(parcel_failure)?;
            let slot=lock(&self.entries).value_at_compacted(index)?;
            // writeTypedObject's erased T extends Parcelable argument casts here,
            // before that method can write its null/present marker.
            let entry=match slot{SparseValue::Null=>None,SparseValue::Value(entry)=>Some(entry),
                SparseValue::Deleted=>return Err(native_throwable_sdk::class_cast_message(Some(
                    &"java.lang.Object cannot be cast to android.os.Parcelable".encode_utf16().collect::<Vec<_>>()))) };
            parcel.write(&(entry.is_some()as i32)).map_err(parcel_failure)?;
            if let Some(entry)=entry{
                parcel.write(&(entry.adapter.is_some()as i32)).map_err(parcel_failure)?;
                if let Some(adapter)=&entry.adapter{adapter.write_body(parcel)?;}
                parcel.write(&entry.activity_type_filter).map_err(parcel_failure)?;
            }
        }Ok(())
    }
    /// Reconstructs the original nullable sparse entries from their ordered Parcel fields.
    pub fn read_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let size=parcel.read::<i32>().map_err(parcel_failure)?;
        let definition=Self::with_capacity(size)?;
        for _ in 0..size{
            let transit=parcel.read().map_err(parcel_failure)?;
            let entry=if parcel.read::<i32>().map_err(parcel_failure)?==0{None}else{
                let adapter=if parcel.read::<i32>().map_err(parcel_failure)?==0{None}else{Some(RemoteAnimationAdapter::read_body(parcel)?)};
                Some(Arc::new(Entry{adapter,activity_type_filter:parcel.read().map_err(parcel_failure)?}))
            };
            let old=lock(&definition.entries).put_nullable(transit,entry.clone())?;
            drop(old);
        }Ok(definition)
    }
}
fn lock<T>(value:&Mutex<T>)->std::sync::MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn parcel_failure(status:binder::StatusCode)->CallbackFailure{native_binder_failure_sdk::status_to_callback_failure(status.into())}

