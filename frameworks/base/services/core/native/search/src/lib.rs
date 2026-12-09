// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 SearchManagerService.Lifecycle and its original user cache.
//! Search operations not selected by QSB retain the interface's UNKNOWN_TRANSACTION.
#[cfg(target_os = "android")]
use native_framework::native_search_manager;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod searchables;
use searchables::Searchables;
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor},
    native_intent::{Intent,component_reference::ComponentReference},
    native_content_runtime::{ContentUri,NativeContentObserverTransport,allocate_content_observer_id},
    native_binder_process::{BinderCallingIdentity,BinderTransactionContext}};
use native_search_manager::binder::{BnSearchManager,ISearchManager};
use native_framework::native_package_monitor::{PackageCallbacks,PackageEvents,PackageMonitorContext,PackageMonitorRegistration};
use crate::native_system_service::{SystemService,SystemServicePhaseFailure,TargetUser};
use native_monitor_client::Monitor;
use std::sync::{Arc,Mutex,MutexGuard};
type Result<T> = std::result::Result<T,CallbackFailure>;
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn status(error:binder::Status)->CallbackFailure{native_binder_failure_sdk::status_to_callback_failure(error)}
fn native(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported,message))}
fn illegal_state(message:String)->CallbackFailure{
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}

struct SearchManagerService {
    context:NativeApplicationContext,
    // This is the original SparseArray monitor, not a lock on another cache.
    monitor:Monitor,
    searchables:native_framework::native_sparse_array::ResidentSparseArray,
    handler:Mutex<Option<Handler>>,
}
impl SearchManagerService {
    fn new(context:NativeApplicationContext)->Result<Arc<Self>>{
        let owner=Arc::new(Self{context,monitor:Monitor::new(),
            searchables:native_framework::native_sparse_array::ResidentSparseArray::new(),handler:Mutex::new(None)});
        // register(context,null,ALL,true) chooses BackgroundThread INSIDE the
        // original PackageMonitor register, before any ContentObserver exists.
        let registration=PackageMonitorRegistration::new(native_framework::native_process_uid::my_uid() as u32);
        let handler=native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(CallbackFailure::new)?.handler();
        let context=PackageMonitorContext{application_context:owner.context.clone(),
            package_name:owner.context.package_name(),feature_id:owner.context.attribution_tag().map(str::to_owned),
            user_id:owner.context.user_id() as i32};
        registration.register_in_context(&context,
            "com.android.server.search.SearchManagerService$MyPackageMonitor",
            Box::new(MyPackageMonitor{owner:owner.clone(),events:PackageEvents::new()}),
            &handler,Some(-1),true)?;
        // The registered receiver/observer, not a destructor guard or a new
        // owner table, holds accepted prefixes if the rest of construction fails.
        let resolver=owner.context.content_resolver().map_err(|error|CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,error)))?;
        let callback_owner=owner.clone();
        let observer=NativeContentObserverTransport::new_fallible_direct_original(
            allocate_content_observer_id(),Arc::new(move |_|callback_owner.global_setting_changed()))
            .map_err(|error|error.into_callback_failure())?;
        let uri=ContentUri::parse("content://settings/secure/search_global_search_activity")
            .map_err(|error|error.into_callback_failure())?;
        resolver.register_retained_content_observer(
            &native_framework::native_content_adapter::framework_content_service().map_err(status)?,&uri,false,
            observer,resolver.context_user_id(),resolver.context_target_sdk())
            .map_err(|error|error.into_callback_failure())?;
        // Original mHandler assignment is after both registrations. This is the
        // SAME BackgroundThread singleton; it does not create another thread.
        *lock(&owner.handler)=Some(native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(CallbackFailure::new)?.handler());
        Ok(owner)
    }
    fn get_searchables(&self,user:i32,force:bool)->Result<Arc<Searchables>>{
        {
            let _identity=BinderCallingIdentity::clear();
            let manager=self.context.user_manager().map_err(status)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if manager.get_user_info(user).map_err(status)?.is_none(){
                return Err(illegal_state(format!("User {user} doesn't exist")));
            }
            if !manager.is_user_unlocking_or_unlocked(user).map_err(status)?{
                return Err(illegal_state(format!("User {user} isn't unlocked")));
            }
        }
        let _monitor=self.monitor.enter();
        let current=self.searchables.get(user).map(|value|Searchables::from_reference(value.as_reference())).transpose()?;
        if let Some(current)=current{
            if force{current.update_searchable_list()?;}
            return Ok(current);
        }
        let created=Arc::new(Searchables::new(self.context.clone(),user)?);
        created.update_searchable_list()?;
        let reference=created.reference();
        // This actual Searchables reference is issued by process-resident SS.
        // Its existing strong Context is an object field, not a code lease.
        unsafe{self.searchables.append(user,&reference)?;}
        Ok(created)
    }
    fn unlock_user(&self,user:i32)->Result<()>{
        match self.get_searchables(user,true){
            Ok(_)=>Ok(()),
            Err(error) if native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::IllegalState)=>Ok(()),
            Err(error)=>Err(error),
        }
    }
    fn cleanup_user(&self,user:i32)->Result<()>{
        let _monitor=self.monitor.enter();
        self.searchables.remove(user);Ok(())
    }
    fn packages_changed(&self,user:i32)->Result<()>{
        {
            let _monitor=self.monitor.enter();
            // SparseArray's size/keyAt/valueAt compact at the original reads.
            let size=self.searchables.size();
            for index in 0..size{
                let key=self.searchables.key_at(index as i32)?;
                if key==user{let value=self.searchables.value_at(index as i32)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    Searchables::from_reference(value.as_reference())?.update_searchable_list()?;break;}
            }
        }
        self.context.send_broadcast_as_user(Intent{action:Some(
            "android.search.action.SEARCHABLES_CHANGED".to_owned()),flags:0x2400_0000,
            ..Default::default()},user,None)
    }
    fn global_setting_changed(&self)->Result<()>{
        {
            let _monitor=self.monitor.enter();
            // Preserve a live size/valueAt traversal under the original monitor.
            let mut index=0;
            loop{
                if index>=self.searchables.size(){break;}
                let current=self.searchables.value_at(index as i32)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Searchables::from_reference(current.as_reference())?.update_searchable_list()?;
                index+=1;
            }
        }
        self.context.send_broadcast_as_user(Intent{action:Some(
            "android.search.action.GLOBAL_SEARCH_ACTIVITY_CHANGED".to_owned()),flags:0x2000_0000,
            ..Default::default()},-1,None)
    }
    fn global_search_activity(&self)->Result<Option<ComponentReference>>{
        let user=(BinderTransactionContext::capture().calling_uid()/100_000) as i32;
        self.get_searchables(user,false)?.global_search_activity()
    }
}

struct MyPackageMonitor{owner:Arc<SearchManagerService>,events:PackageEvents}
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for MyPackageMonitor{
    fn on_receive(&mut self,delivery:&native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _pending:&mut native_framework::native_activity_thread_runtime::BroadcastPendingResult)
        -> std::result::Result<(),native_framework::native_activity_thread_runtime::ReceiverCallbackError>{
        self.events.receive(&delivery.intent,&SearchPackageCallbacks(self.owner.clone()))
            .map(|_|()).map_err(native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original)
    }
}
struct SearchPackageCallbacks(Arc<SearchManagerService>);
impl PackageCallbacks for SearchPackageCallbacks{
    fn update_finished(&self,_:&PackageEvents,_:&str,_:i32)->Result<()>{Ok(())}
    fn update_started(&self,_:&PackageEvents,_:&str,_:i32)->Result<()>{Ok(())}
    fn package_modified(&self,state:&PackageEvents,_:&str)->Result<()>{self.0.packages_changed(state.changing_user())}
    fn force_stop(&self,_:&PackageEvents,_:&Intent,_:i32,_:bool)->Result<bool>{Ok(false)}
    fn some_changed(&self,state:&PackageEvents)->Result<()>{self.0.packages_changed(state.changing_user())}
}
struct SearchBinder(Arc<SearchManagerService>);
impl binder::Interface for SearchBinder{}
impl ISearchManager for SearchBinder{
    fn global_search_activity(&self)->Result<Option<ComponentReference>>{self.0.global_search_activity()}
}

/// The original Lifecycle: construction/registration precedes binder publication.
pub struct Lifecycle{context:NativeApplicationContext,owner:Mutex<Option<Arc<SearchManagerService>>>}
impl Lifecycle{
    /// Stores the original system Context; onStart constructs and publishes its service.
    pub fn new(context:NativeApplicationContext)->Self{Self{context,owner:Mutex::new(None)}}
    fn start(&self)->Result<()>{
        let owner=SearchManagerService::new(self.context.clone())?;
        // mService assignment precedes publishBinderService, including publication failure.
        let previous=lock(&self.owner).replace(owner.clone());drop(previous);
        let service=BnSearchManager::new_binder(SearchBinder(owner),binder::BinderFeatures::default());
        native_framework::native_framework_service_manager::add_service("search",service.as_binder())
            .map_err(CallbackFailure::new)
    }
    fn post_unlock(&self,user:i32)->Result<()>{
        let owner=lock(&self.owner).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handler=lock(&owner.handler).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match HandlerExecutor::new(&handler).execute_fallible(move||owner.unlock_user(user)){
            Ok(())|Err(native_framework::native_handler_runtime::HandlerError::QueueClosed)=>Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error))=>Err(error),
            Err(error)=>Err(CallbackFailure::new(error)),
        }
    }
}
impl SystemService for Lifecycle{
    fn name(&self)->&'static str{"com.android.server.search.SearchManagerService$Lifecycle"}
    fn on_start(&self)->std::result::Result<(),String>{self.start().map_err(|error|error.to_string())}
    fn on_start_typed(&self)->std::result::Result<(),SystemServicePhaseFailure>{
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_unlocking(&self,user:&TargetUser)->std::result::Result<(),String>{
        self.post_unlock(user.user_id() as i32).map_err(|error|error.to_string())
    }
    fn on_user_unlocking_typed(&self,user:&TargetUser)->std::result::Result<(),SystemServicePhaseFailure>{
        self.post_unlock(user.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_stopped(&self,user:&TargetUser)->std::result::Result<(),String>{
        self.on_user_stopped_typed(user).map_err(|error|match error{
            SystemServicePhaseFailure::Original(error)=>error.to_string(),
            SystemServicePhaseFailure::Diagnostic(error)=>error,
        })
    }
    fn on_user_stopped_typed(&self,user:&TargetUser)->std::result::Result<(),SystemServicePhaseFailure>{
        let owner=lock(&self.owner).clone().ok_or_else(||SystemServicePhaseFailure::Original(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        owner.cleanup_user(user.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }
}
