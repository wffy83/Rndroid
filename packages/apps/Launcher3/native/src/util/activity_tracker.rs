// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityTracker, its weak current Activity and strong COW callbacks.
//! Only resident field/source metadata is read on MODEL. MAIN-only operations
//! never transport or touch an Rc from that worker.
use native_activity_client::ActivitySource;
use native_application_abi::{ActivityCallbackArgument, Reference};
use native_handler_runtime::CallbackFailure;
use super::listener_list::ListenerList;
use std::{marker::PhantomData,rc::Rc,sync::{Arc,Mutex,Weak}};

pub trait TrackedActivity:'static{
    /// Thread-safe storage of actual fields, not an Activity/state snapshot.
    type Fields:Send+Sync+'static;
    fn tracker_fields(&self)->&Arc<Self::Fields>;
    fn tracker_source(&self)->Result<ActivitySource,CallbackFailure>;
    fn is_started(&self)->bool;
}
/// One original non-null WeakReference.get result, with the SAME complete
/// object/image root until field use, callback and last release have returned.
pub struct CreatedActivity<T:TrackedActivity>{
    fields:Arc<T::Fields>,address:usize,_type:PhantomData<fn()->T>,
    source:ActivitySource,
    root:Reference,
}
impl<T:TrackedActivity> Clone for CreatedActivity<T>{
    fn clone(&self)->Self{Self{fields:self.fields.clone(),address:self.address,_type:PhantomData,
        source:self.source.clone(),root:self.root.clone()}}
}
impl<T:TrackedActivity> CreatedActivity<T>{
    pub fn fields(&self)->&T::Fields{&self.fields}
    pub fn original_source(&self)->&Reference{&self.root}
    /// Own image's opaque original allocation, NOT Reference.data or a foreign
    /// Rust layout. The complete Frame source above preserves that same object.
    /// # Safety
    /// Actual MAIN owner. MODEL may read only the resident fields() projection.
    pub unsafe fn with_activity<R>(&self,call:impl FnOnce(&T)->R)->R{
        call(unsafe { &*(self.address as *const T) })
    }
}
pub trait SchedulerCallback<T:TrackedActivity>:Send+Sync{
    fn init(&self,activity:&CreatedActivity<T>,already_on_home:bool)->Result<bool,CallbackFailure>;
}
struct Current<T:TrackedActivity>{
    source:ActivitySource,fields:Weak<T::Fields>,address:usize,
}
impl<T:TrackedActivity> Clone for Current<T>{
    fn clone(&self)->Self{Self{source:self.source.clone(),fields:self.fields.clone(),address:self.address}}
}
pub struct ActivityTracker<T:TrackedActivity>{
    current:Mutex<Option<Current<T>>>,
    callbacks: ListenerList<Option<Arc<dyn SchedulerCallback<T>>>>,
}
impl<T:TrackedActivity> ActivityTracker<T>{
    /// Once, at this original class-static field initialization.
    pub fn new() -> Self {
        Self { current: Mutex::new(None), callbacks: ListenerList::new() }
    }
    /// Actual getCreatedActivity on MODEL or MAIN. Do not borrow a MAIN Rc or
    /// read lifecycle/Resources; actual retirement alone yields original null.
    pub fn created_activity(&self)->Result<Option<CreatedActivity<T>>,CallbackFailure>{
        let current=self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(current)=current else{return Ok(None);};
        let Some(root)=current.source.try_rooted()? else{return Ok(None);};
        let fields=current.fields.upgrade().ok_or_else(||CallbackFailure::new(MissingActualFields))?;
        Ok(Some(CreatedActivity{fields,address:current.address,_type:PhantomData,source:current.source,root}))
    }
    /// Original matching current WeakReference.clear, not destruction of all
    /// callbacks or any other Launcher. Caller retains that same actual object.
    pub fn on_activity_destroyed(&self,activity:&T)->Result<(),CallbackFailure>{
        let current=self.created_activity()?;
        if let Some(current)=current{
            if current.address==activity as *const T as usize{
                let old=self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();drop(old);
            }
        }Ok(())
    }
    /// # Safety
    /// Original MAIN caller/callback owner; store precedes init and false removal.
    pub unsafe fn register_callback(&self,callback:Option<Arc<dyn SchedulerCallback<T>>>)->Result<(),CallbackFailure>{
        let current=self.created_activity()?;
        self.callbacks.add(callback.clone())?;
        if let Some(current)=current{
            let callback=callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let started=unsafe { current.with_activity(TrackedActivity::is_started) };
            if !callback.init(&current,started)?{self.unregister_callback(&Some(callback.clone()))?;}
        }Ok(())
    }
    pub fn unregister_callback(&self,callback:&Option<Arc<dyn SchedulerCallback<T>>>)->Result<(),CallbackFailure>{
        self.callbacks.remove_first(|entry| match (entry, callback) {
            (Some(entry), Some(callback)) => Arc::ptr_eq(entry, callback),
            (None, None) => true,
            _ => false,
        })
    }
    /// Original handleCreate writes its weak current field, then passes the
    /// SAME activity argument to the original COW callback traversal.
    pub(crate) fn handle_create(&self,activity:&Rc<T>,completed_activity:&ActivityCallbackArgument)->Result<bool,CallbackFailure>{
        let source=activity.tracker_source()?;
        let incoming=Current{source:source.clone(),fields:Arc::downgrade(activity.tracker_fields()),
            address:Rc::as_ptr(activity) as usize};
        let retired=self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(incoming);drop(retired);
        { self.handle_intent(false,move ||CreatedActivity{
            fields:activity.tracker_fields().clone(),address:Rc::as_ptr(activity) as usize,
            _type:PhantomData,source,root:completed_activity.as_reference().clone(),
        }) }
    }
    /// Dispatches on the original Activity callback owner.
    pub fn handle_new_intent(&self,activity:&Rc<T>)->Result<bool,CallbackFailure>{
        let source=activity.tracker_source()?;let root=source.rooted()?;
        let current=CreatedActivity{fields:activity.tracker_fields().clone(),address:Rc::as_ptr(activity) as usize,
            _type:PhantomData,source,root};
        self.handle_intent(activity.is_started(),move ||current)
    }
    fn handle_intent(&self,already_on_home:bool,
        create_activity:impl FnOnce()->CreatedActivity<T>)->Result<bool,CallbackFailure>{
        // Declare both before the snapshot: its entries retire
        // before the callback Activity capability on success or failure.
        let mut create_activity=Some(create_activity);
        let mut activity=None;
        let callbacks = self.callbacks.snapshot();
        let mut handled = false;
        for slot in callbacks.iter() {
            let callback = slot.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Null slots never consume the Activity argument.
            // A real callback may clone/store its complete original capability.
            let activity=activity.get_or_insert_with(||create_activity.take()
                .expect("one original Activity argument per COW traversal")());
            if !callback.init(activity,already_on_home)?{
                self.unregister_callback(&Some(callback.clone()))?;
            }
            handled = true;
        }
        Ok(handled)
    }
}
#[derive(Debug)]struct MissingActualFields;
impl std::fmt::Display for MissingActualFields{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("ActivityTracker lost its same original field/source publication")}}
impl std::error::Error for MissingActualFields{}
