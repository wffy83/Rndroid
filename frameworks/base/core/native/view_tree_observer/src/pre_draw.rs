// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original observer collections own their actual listener data.
//! Only a running snapshot or independently detached callback list captures
//! weak enclosing targets. No publisher, subscription or field receipt graph.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_application_abi::fields::{CallbackBorrow, CallbackSource};
use std::sync::{Arc, Mutex};

pub(super) fn oom() -> CallbackFailure { native_throwable_sdk::out_of_memory_failure() }
pub(super) trait Listener: Send + Sync {
    fn capture(&self) -> Result<Option<CallbackSource>, CallbackFailure>;
    fn external_identity(&self) -> Option<usize> { None }
}
macro_rules! listener {
    ($($name:ident),* $(,)?) => {$ (
        impl Listener for dyn $name {
            fn capture(&self) -> Result<Option<CallbackSource>, CallbackFailure> { self.capture_callback() }
        }
    )*};
}
listener!(OnComputeInternalInsetsListener, OnGlobalLayoutListener, OnScrollChangedListener,
    OnSystemGestureExclusionRectsChanged, FrameCommitRunnable, OnWindowShownListener);
macro_rules! identity_listener {
    ($($name:ident),* $(,)?) => {$ (
        impl Listener for dyn $name {
            fn capture(&self) -> Result<Option<CallbackSource>, CallbackFailure> { self.capture_callback() }
            fn external_identity(&self) -> Option<usize> { $name::external_identity(self) }
        }
    )*};
}
identity_listener!(OnPreDrawListener, OnDrawListener);

type List<T> = Arc<Vec<Option<Arc<T>>>>;
struct ArrayData<T: Listener + ?Sized> { data: List<T>, copy: Option<List<T>>, started: bool }
impl<T: Listener + ?Sized> ArrayData<T> {
    fn logical(&self) -> &List<T> { self.copy.as_ref().unwrap_or(&self.data) }
}
pub(super) struct Array<T: Listener + ?Sized + 'static> { data: Mutex<ArrayData<T>> }
impl<T: Listener + ?Sized + 'static> Array<T> {
    pub fn size(&self) -> usize { self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).logical().len() }
    #[inline(never)]
    fn edit(&self, edit: &dyn Fn(&mut Vec<Option<Arc<T>>>) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let mut state=self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old=state.logical().clone();
        let mut values=Vec::new();
        values.try_reserve_exact(old.len()).map_err(|_|oom())?;
        values.extend(old.iter().cloned());
        let result=edit(&mut values);
        if let Err(error)=result {
            drop(state);
            return Err(error);
        }
        let values=Arc::new(values);
        let retired=if state.started { state.copy.replace(values) }
            else { Some(std::mem::replace(&mut state.data,values)) };
        drop(state); drop(retired); drop(old); Ok(())
    }
    pub fn add(&self, listener: Option<Arc<T>>) -> Result<(), CallbackFailure> {
        self.edit(&|values| { values.try_reserve(1).map_err(|_|oom())?; values.push(listener.clone()); Ok(()) })
    }
    pub fn remove_same(&self, listener: Option<&Arc<T>>) -> Result<(), CallbackFailure> {
        self.remove_matching(&|entry| match (entry,listener) {
            (None,None)=>true,
            (Some(a),Some(b))=>std::ptr::eq(Arc::as_ptr(a).cast::<()>(),Arc::as_ptr(b).cast::<()>()),
            _=>false,
        })
    }
    pub fn remove_external_identity(&self, identity: Option<usize>) -> Result<(), CallbackFailure> {
        self.remove_matching(&|entry|match(entry,identity){
            (None,None)=>true,(Some(entry),Some(identity))=>entry.external_identity()==Some(identity),_=>false
        })
    }
    fn remove_matching(&self, matches: &dyn Fn(&Option<Arc<T>>) -> bool) -> Result<(), CallbackFailure> {
        self.edit(&|values| { if let Some(index)=values.iter().position(matches) { values.remove(index); } Ok(()) })
    }
    fn snapshot(&self) -> List<T> {
        self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data.clone()
    }
    fn capture(data:List<T>, observer:&Arc<ViewTreeObserver>) -> Result<Arc<Access<T>>,CallbackFailure> {
        let mut access=Access { data,captures:Vec::new(),owner:observer_source(observer) };
        let result=(||{
            access.captures.try_reserve_exact(access.data.len()).map_err(|_|oom())?;
            for value in access.data.iter() {
                access.captures.push(match value { Some(value)=>value.capture()?,None=>None });
            }
            Ok::<_,CallbackFailure>(())
        })();
        let access=Arc::new(access);
        result?;
        Ok(access)
    }
    fn start(&self, observer:&Arc<ViewTreeObserver>) -> Result<Arc<Access<T>>,CallbackFailure> {
        let data={
            let mut state=self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.started { return Err(illegal_state("Iteration already started")); }
            state.started=true;
            debug_assert!(state.copy.is_none());
            state.data.clone()
        };
        // Capture may reenter/add/remove. The original start is already active;
        // on capture failure perform the same finally as dispatch failure.
        match Self::capture(data,observer) {
            Ok(access)=>Ok(access),Err(error)=>{self.end();Err(error)}
        }
    }
    pub fn end(&self) {
        let retired={
            let mut state=self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            debug_assert!(state.started);state.started=false;
            state.copy.take().map(|copy|std::mem::replace(&mut state.data,copy))
        };drop(retired);
    }
    fn get(&self,index:usize,observer:&Arc<ViewTreeObserver>)
        ->Result<(Option<Arc<T>>,EntrySupport),CallbackFailure>{
        let (target,len)={
            let state=self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.data.get(index).cloned(),state.data.len())
        };
        let target=target.ok_or_else(||native_throwable_sdk::index_out_of_bounds_message(
            Some(&format!("Index {index} out of bounds for length {len}").to_utf16_vec())))?;
        let capture=match &target {Some(value)=>value.capture()?,None=>None};
        Ok((target,EntrySupport{capture:capture.unwrap_or_else(||observer_source(observer))}))
    }
}
fn observer_source(observer:&Arc<ViewTreeObserver>)->CallbackSource {
    // This is the real Observer allocation, not an issuer or a reconstructed
    // View graph. Source-less callbacks own their data in the actual list.
    unsafe{CallbackSource::new(SourceLease::Rust(observer.clone()),Vec::new())}
}
pub(super) struct EntrySupport { capture:CallbackSource }
impl EntrySupport {
    pub fn borrow<T:?Sized>(&self,target:&Arc<T>)->Result<CallbackBorrow<'_>,CallbackFailure>{
        Ok(unsafe{CallbackBorrow::from_source(Arc::as_ptr(target).cast::<()>() as usize,&self.capture)})
    }
}
pub(super) struct Access<T:Listener+?Sized+'static>{
    data:List<T>,captures:Vec<Option<CallbackSource>>,owner:CallbackSource,
}
impl<T:Listener+?Sized+'static> Access<T>{
    pub fn data(&self)->&[Option<Arc<T>>]{&self.data}
    pub fn borrow(&self,index:usize,target:usize)->Result<CallbackBorrow<'_>,CallbackFailure>{
        let capture=self.captures.get(index).ok_or_else(super::unpaired_scope)?;
        Ok(unsafe{CallbackBorrow::from_source(target,capture.as_ref().unwrap_or(&self.owner))})
    }
    pub fn finish<R>(self:Arc<Self>,result:Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        result
    }
}
pub(super) trait Collection:Send+Sync+'static{
    fn new()->Self;
    fn append(&self,source:&Arc<Self>)->Result<(),CallbackFailure> where Self:Sized;
}
impl<T:Listener+?Sized+'static> Collection for Array<T>{
    fn new()->Self{Self{data:Mutex::new(ArrayData{data:Arc::new(Vec::new()),copy:None,started:false})}}
    fn append(&self,source:&Arc<Self>)->Result<(),CallbackFailure>{
        // Android's addAll reads source.mData, including during active iteration,
        // not its pending mDataCopy. Snapshot BEFORE taking our writer lock.
        let input=source.snapshot();
        self.edit(&|values|{values.try_reserve(input.len()).map_err(|_|oom())?;
            values.extend(input.iter().cloned());Ok(())})
    }
}
pub(super) struct Slot<A:Collection>{value:Mutex<Option<Arc<A>>>}
impl<A:Collection> Slot<A>{
    pub fn new()->Self{Self{value:Mutex::new(None)}}
    pub fn array(&self)->Option<Arc<A>>{self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()}
    pub fn ensure_array(&self,_read:&ObserverRead<'_>)->Result<Arc<A>,CallbackFailure>{
        let mut value=self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(value.get_or_insert_with(||Arc::new(A::new())).clone())
    }
    pub fn merge(&self,source:&Self,_read:&ObserverRead<'_>,_from:&ObserverRead<'_>)->Result<(),CallbackFailure>{
        if let Some(source)=source.array(){self.append_or_share(&source)?;}Ok(())
    }
    pub fn append_or_share(&self,source:&Arc<A>)->Result<(),CallbackFailure>{
        let current={
            let mut value=self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match value.as_ref(){Some(current)=>Some(current.clone()),None=>{*value=Some(source.clone());None}}
        };
        if let Some(current)=current { current.append(source)?; }Ok(())
    }
    pub fn selected(&self,read:&ObserverRead<'_>)->Result<Option<SelectedCollection<A>>,CallbackFailure>{
        Ok(self.array().map(|array|SelectedCollection{array,observer:read.observer.clone()}))
    }
    pub fn take(&self)->Option<Arc<A>>{self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()}
}
pub(super) struct SelectedCollection<A:Collection>{pub(super) array:Arc<A>,pub(super) observer:Arc<ViewTreeObserver>}
impl<A:Collection> std::ops::Deref for SelectedCollection<A>{
    type Target=Arc<A>;fn deref(&self)->&Self::Target{&self.array}
}
impl<T:Listener+?Sized+'static> SelectedCollection<Array<T>>{
    pub fn start(&self)->Result<Arc<Access<T>>,CallbackFailure>{self.array.start(&self.observer)}
    pub fn get(&self,index:usize)->Result<(Option<Arc<T>>,EntrySupport),CallbackFailure>{self.array.get(index,&self.observer)}
    pub fn capture_entry(&self,listener:&Arc<T>)->Result<EntrySupport,CallbackFailure>{
        let capture=listener.capture()?.unwrap_or_else(||observer_source(&self.observer));
        Ok(EntrySupport{capture})
    }
    pub fn capture(&self)->Result<Arc<Access<T>>,CallbackFailure>{Array::capture(self.array.snapshot(),&self.observer)}
}
/// Independent alias of the same actual Observer and its listener data.
/// It does not implicitly retain the enclosing View/Activity graph.
#[derive(Clone)]
pub struct ViewTreeObserverLease { observer:Arc<ViewTreeObserver> }
impl ViewTreeObserverLease{
    pub(super) fn full(observer:Arc<ViewTreeObserver>)->Result<Self,CallbackFailure>{Ok(Self{observer})}
    pub(crate) fn downgrade(&self) -> std::sync::Weak<ViewTreeObserver> {
        Arc::downgrade(&self.observer)
    }
    /// Borrow current fields without building a support graph.
    pub fn read(&self)->Result<ObserverRead<'_>,CallbackFailure>{
        Ok(ObserverRead{observer:&self.observer,_borrow:std::marker::PhantomData})
    }

}
impl std::ops::Deref for ViewTreeObserverLease{
    type Target=ViewTreeObserver;fn deref(&self)->&Self::Target{&self.observer}
}
/// Synchronous main-owner borrow of the same Observer allocation.
pub struct ObserverRead<'a>{pub(super) observer:&'a Arc<ViewTreeObserver>,_borrow:std::marker::PhantomData<&'a std::rc::Rc<()>>}
impl std::ops::Deref for ObserverRead<'_>{
    type Target=ViewTreeObserver;fn deref(&self)->&Self::Target{self.observer}
}
impl ObserverRead<'_>{

}

impl ViewTreeObserverLease {
    /// Original operation on this same independently owned Observer.
    pub fn add_on_draw_listener(&self, listener: Option<Arc<dyn OnDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_draw_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_draw_listener_with(&self,
        listener: impl FnOnce() -> Result<Option<Arc<dyn OnDrawListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_draw_listener_with(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_draw_listener(&self, listener: Option<&Arc<dyn OnDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_draw_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_draw_listener_identity(&self, identity: Option<usize>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_draw_listener_identity(identity)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_system_gesture_exclusion_listener(&self, listener: Option<Arc<dyn OnSystemGestureExclusionRectsChanged>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_system_gesture_exclusion_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_system_gesture_exclusion_listener(&self, listener: Option<&Arc<dyn OnSystemGestureExclusionRectsChanged>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_system_gesture_exclusion_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_pre_draw_listener(&self, listener: Option<Arc<dyn OnPreDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_pre_draw_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_pre_draw_listener_with(&self,
        listener: impl FnOnce() -> Result<Option<Arc<dyn OnPreDrawListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_pre_draw_listener_with(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_pre_draw_listener(&self, listener: Option<&Arc<dyn OnPreDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_pre_draw_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_pre_draw_listener_identity(&self, identity: Option<usize>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_pre_draw_listener_identity(identity)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_compute_internal_insets_listener(&self,
        listener: Option<Arc<dyn OnComputeInternalInsetsListener>>) -> Result<(), CallbackFailure>{
        self.read()?.add_on_compute_internal_insets_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_compute_internal_insets_listener(&self,
        listener: Option<&Arc<dyn OnComputeInternalInsetsListener>>) -> Result<(), CallbackFailure>{
        self.read()?.remove_on_compute_internal_insets_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_window_focus_change_listener(&self, listener: Option<Arc<dyn OnWindowFocusChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_window_focus_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_window_focus_change_listener_with(&self,
        make: impl FnOnce() -> Result<Option<Arc<dyn OnWindowFocusChangeListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_window_focus_change_listener_with(make)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_window_focus_change_listener(&self, listener: Option<&Arc<dyn OnWindowFocusChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_window_focus_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_window_focus_change_listener_identity(&self, identity: Option<usize>) -> Result<(), CallbackFailure>{
        self.read()?.remove_on_window_focus_change_listener_identity(identity)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_window_visibility_change_listener(&self, listener: Option<Arc<dyn OnWindowVisibilityChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_window_visibility_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_window_visibility_change_listener_with(&self,
        make: impl FnOnce() -> Result<Option<Arc<dyn OnWindowVisibilityChangeListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_window_visibility_change_listener_with(make)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_window_visibility_change_listener(&self, listener: Option<&Arc<dyn OnWindowVisibilityChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_window_visibility_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_window_visibility_change_listener_identity(&self, identity: Option<usize>) -> Result<(), CallbackFailure>{
        self.read()?.remove_on_window_visibility_change_listener_identity(identity)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_global_focus_change_listener(&self,listener:Option<Arc<dyn OnGlobalFocusChangeListener>>)->Result<(),CallbackFailure>{
        self.read()?.add_on_global_focus_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_global_focus_change_listener(&self,listener:Option<&Arc<dyn OnGlobalFocusChangeListener>>)->Result<(),CallbackFailure>{
        self.read()?.remove_on_global_focus_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_touch_mode_change_listener(&self, listener: Option<Arc<dyn OnTouchModeChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_touch_mode_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_touch_mode_change_listener(&self, listener: Option<&Arc<dyn OnTouchModeChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_touch_mode_change_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_window_attach_listener(&self, listener: Option<Arc<dyn OnWindowAttachListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_window_attach_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_window_attach_listener(&self, listener: Option<&Arc<dyn OnWindowAttachListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_window_attach_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn add_on_enter_animation_complete_listener(&self, listener: Option<Arc<dyn OnEnterAnimationCompleteListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.add_on_enter_animation_complete_listener(listener)
    }
    /// Original operation on this same independently owned Observer.
    pub fn remove_on_enter_animation_complete_listener(&self, listener: Option<&Arc<dyn OnEnterAnimationCompleteListener>>)
        -> Result<(), CallbackFailure>{
        self.read()?.remove_on_enter_animation_complete_listener(listener)
    }
}

impl ViewTreeObserverLease {
    /// Add the original nullable listener, calling it synchronously if already shown.
    /// # Safety
    /// Use the original callback owner/thread and retain its actual captures
    /// and code through the immediate call, CF and final release RETURN.
    pub unsafe fn add_on_window_shown_listener(&self, listener: Option<Arc<dyn OnWindowShownListener>>)
        -> Result<(), CallbackFailure> {
        self.read()?.add_on_window_shown_listener(listener)
    }
    /// Remove the first original nullable window-shown listener identity.
    pub fn remove_on_window_shown_listener(&self, listener: Option<&Arc<dyn OnWindowShownListener>>)
        -> Result<(), CallbackFailure> {
        self.read()?.remove_on_window_shown_listener(listener)
    }
}
