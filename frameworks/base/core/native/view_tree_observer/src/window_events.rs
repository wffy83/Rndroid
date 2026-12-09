// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! All six original recursive O lists use the same CoreOj COW owner.
//! Per-list monitors and actual snapshots remain in the original collection owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{OnWindowFocusChangeListener, OnWindowVisibilityChangeListener, OnGlobalFocusChangeListener,
    OnTouchModeChangeListener, OnWindowAttachListener, OnEnterAnimationCompleteListener,
    ObserverRead, OnWindowShownListener};
use super::pre_draw::{Collection, SelectedCollection};
use native_application_abi::{Reference, SourceLease};
use native_application_abi::fields::{CallbackBorrow, CallbackSource};
use native_core_oj::native_copy_on_write_array_list::{Change, CopyOnWriteArrayList, Element, Snapshot};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

enum WindowElement {
    GlobalFocus(Arc<dyn OnGlobalFocusChangeListener>),
    Focus(Arc<dyn OnWindowFocusChangeListener>),
    Visibility(Arc<dyn OnWindowVisibilityChangeListener>),
    TouchMode(Arc<dyn OnTouchModeChangeListener>),
    WindowAttach(Arc<dyn OnWindowAttachListener>),
    EnterAnimation(Arc<dyn OnEnterAnimationCompleteListener>),
}
impl WindowElement {
    fn identity(&self) -> usize {
        match self {
            Self::GlobalFocus(listener) => listener.external_identity().unwrap_or_else(|| Arc::as_ptr(listener).cast::<()>() as usize),
            Self::Focus(listener) => listener.external_identity().unwrap_or_else(|| Arc::as_ptr(listener).cast::<()>() as usize),
            Self::Visibility(listener) => listener.external_identity().unwrap_or_else(|| Arc::as_ptr(listener).cast::<()>() as usize),
            Self::TouchMode(listener) => Arc::as_ptr(listener).cast::<()>() as usize,
            Self::WindowAttach(listener) => Arc::as_ptr(listener).cast::<()>() as usize,
            Self::EnterAnimation(listener) => Arc::as_ptr(listener).cast::<()>() as usize,
        }
    }
    fn capture(&self) -> Result<Option<CallbackSource>, CallbackFailure> {
        match self {
            Self::GlobalFocus(listener) => listener.capture_callback(),
            Self::Focus(listener) => listener.capture_callback(),
            Self::Visibility(listener) => listener.capture_callback(),
            Self::TouchMode(listener) => listener.capture_callback(),
            Self::WindowAttach(listener) => listener.capture_callback(),
            Self::EnterAnimation(listener) => listener.capture_callback(),
        }
    }
}
// API: M:android.view.ViewTreeObserver#addOnWindowFocusChangeListener(android.view.ViewTreeObserver.OnWindowFocusChangeListener), M:android.view.ViewTreeObserver#addOnWindowVisibilityChangeListener(android.view.ViewTreeObserver.OnWindowVisibilityChangeListener)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<WindowElement>()); }
// API: M:android.view.ViewTreeObserver#addOnWindowFocusChangeListener(android.view.ViewTreeObserver.OnWindowFocusChangeListener), M:android.view.ViewTreeObserver#addOnWindowVisibilityChangeListener(android.view.ViewTreeObserver.OnWindowVisibilityChangeListener)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<WindowElement>())); }
fn element(value: WindowElement) -> Arc<Element> {
    let identity = value.identity();
    let value = Arc::new(value);
    unsafe { Element::new(Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release), identity) }
}
fn target(element: &Element) -> &WindowElement {
    // Only the sealed list above issues this actual typed allocation.
    unsafe { &*element.as_reference().as_ptr().cast::<WindowElement>() }
}
pub(super) struct WindowArray { list: CopyOnWriteArrayList }
impl WindowArray {
    fn edit(&self, prepare: impl Fn() -> Result<Option<Change>, CallbackFailure>) -> Result<(), CallbackFailure> {
        loop {
            let monitor=self.list.monitor().enter();
            let change=prepare();
            // Same original writer monitor. Old target destruction is kept out
            // of it; no field-publisher lock or callback source construction.
            let result=match change {
                Ok(Some(change))=>Some(self.list.publish(change)),
                Ok(None)=>None,
                Err(error)=>{drop(monitor);return Err(error)}
            };
            drop(monitor);
            match result {None=>return Ok(()),Some(Ok(retired))=>{drop(retired);return Ok(())},
                Some(Err(change))=>drop(change)}
        }
    }
    fn add(self:&Arc<Self>,value:Option<WindowElement>)->Result<(),CallbackFailure>{
        let value=value.map(element);
        self.edit(||self.list.prepare_add(value.clone()).map(Some))
    }
    fn remove(self:&Arc<Self>,identity:Option<usize>)->Result<(),CallbackFailure>{
        let Some(removal)=self.list.find_remove(identity) else{return Ok(())};
        self.edit(||self.list.prepare_remove(&removal))
    }
}
impl Collection for WindowArray {
    fn new()->Self {Self{list:CopyOnWriteArrayList::new()}}
    fn append(&self,other:&Arc<Self>)->Result<(),CallbackFailure>{
        let source=other.list.snapshot();
        if source.is_empty(){return Ok(())}
        self.edit(||self.list.prepare_add_all(&source))
    }
}
impl SelectedCollection<WindowArray>{
    fn snapshot(&self)->Result<WindowSnapshot,CallbackFailure>{
        let mut snapshot=WindowSnapshot{data:self.array.list.snapshot(),captures:Vec::new(),
            owner:unsafe{CallbackSource::new(SourceLease::Rust(self.observer.clone()),Vec::new())}};
        let result=(||{
            snapshot.captures.try_reserve_exact(snapshot.data.len()).map_err(|_|super::pre_draw::oom())?;
            for value in snapshot.data.elements(){
                snapshot.captures.push(match value{Some(value)=>target(value).capture()?,None=>None});
            }
            Ok::<_,CallbackFailure>(())
        })();
        match result{Ok(())=>Ok(snapshot),Err(error)=>Err(error)}
    }
}
struct WindowSnapshot{data:Snapshot,captures:Vec<Option<CallbackSource>>,owner:CallbackSource}
impl WindowSnapshot {
    fn borrow(&self,index:usize,target:usize)->Result<CallbackBorrow<'_>,CallbackFailure>{
        let capture=self.captures.get(index).ok_or_else(super::unpaired_scope)?;
        Ok(unsafe{CallbackBorrow::from_source(target,capture.as_ref().unwrap_or(&self.owner))})
    }

}
impl ObserverRead<'_> {
    /// Adds the same nullable focus listener, retaining original duplicate entries.
    fn add_on_window_focus_change_listener_body(&self, listener: Option<Arc<dyn OnWindowFocusChangeListener>>)
        -> Result<(), CallbackFailure> { self.add_on_window_focus_change_listener_with(|| Ok(listener)) }
    /// Checks alive and ensures the original list before constructing its listener.
    #[inline(never)]
    fn add_on_window_focus_change_listener_with_body(&self,
        make: &mut dyn FnMut() -> Result<Option<Arc<dyn OnWindowFocusChangeListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let list = self.window_focus_listeners.ensure_array(self)?;
        list.add(make()?.map(WindowElement::Focus))
    }
    /// Removes the first entry matching this original nullable focus listener.
    fn remove_on_window_focus_change_listener_body(&self, listener: Option<&Arc<dyn OnWindowFocusChangeListener>>)
        -> Result<(), CallbackFailure> {
        let identity = listener.map(|listener| listener.external_identity().unwrap_or_else(|| Arc::as_ptr(listener).cast::<()>() as usize));
        self.remove_on_window_focus_change_listener_identity(identity)
    }
    /// Removes the first focus entry with that same original object identity.
    fn remove_on_window_focus_change_listener_identity_body(&self, identity: Option<usize>) -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        if let Some(list) = self.window_focus_listeners.array() { list.remove(identity)?; }
        Ok(())
    }
    /// Adds the same nullable visibility listener, retaining original duplicate entries.
    fn add_on_window_visibility_change_listener_body(&self, listener: Option<Arc<dyn OnWindowVisibilityChangeListener>>)
        -> Result<(), CallbackFailure> { self.add_on_window_visibility_change_listener_with(|| Ok(listener)) }
    /// Checks alive and ensures the original list before constructing its listener.
    #[inline(never)]
    fn add_on_window_visibility_change_listener_with_body(&self,
        make: &mut dyn FnMut() -> Result<Option<Arc<dyn OnWindowVisibilityChangeListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let list = self.window_visibility_listeners.ensure_array(self)?;
        list.add(make()?.map(WindowElement::Visibility))
    }
    /// Removes the first entry matching this original nullable visibility listener.
    fn remove_on_window_visibility_change_listener_body(&self, listener: Option<&Arc<dyn OnWindowVisibilityChangeListener>>)
        -> Result<(), CallbackFailure> {
        let identity = listener.map(|listener| listener.external_identity().unwrap_or_else(|| Arc::as_ptr(listener).cast::<()>() as usize));
        self.remove_on_window_visibility_change_listener_identity(identity)
    }
    /// Removes the first visibility entry with that same original object identity.
    fn remove_on_window_visibility_change_listener_identity_body(&self, identity: Option<usize>) -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        if let Some(list) = self.window_visibility_listeners.array() { list.remove(identity)?; }
        Ok(())
    }

}

impl ObserverRead<'_> {
    /// Original nullable-list publication after checkIsAlive, preserving duplicates.
    fn add_on_global_focus_change_listener_body(&self,listener:Option<Arc<dyn OnGlobalFocusChangeListener>>)->Result<(),CallbackFailure>{
        self.check_is_alive()?;
        self.global_focus_listeners.ensure_array(self)?.add(listener.map(WindowElement::GlobalFocus))
    }
    /// Original first identity match removal on the same COW list.
    fn remove_on_global_focus_change_listener_body(&self,listener:Option<&Arc<dyn OnGlobalFocusChangeListener>>)->Result<(),CallbackFailure>{
        self.check_is_alive()?;
        let identity=listener.map(|value|value.external_identity().unwrap_or_else(||Arc::as_ptr(value).cast::<()>() as usize));
        if let Some(array)=self.global_focus_listeners.array(){array.remove(identity)?;}
        Ok(())
    }

}

impl ObserverRead<'_> {
    /// Original alive check, lazy CoreOj COW list and nullable add.
    fn add_on_touch_mode_change_listener_body(&self, listener: Option<Arc<dyn OnTouchModeChangeListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        self.touch_mode_listeners.ensure_array(self)?.add(listener.map(WindowElement::TouchMode))
    }
    /// Original first identity match, preserving absent-list/null semantics.
    fn remove_on_touch_mode_change_listener_body(&self, listener: Option<&Arc<dyn OnTouchModeChangeListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let identity = listener.map(|listener| Arc::as_ptr(listener).cast::<()>() as usize);
        if let Some(list) = self.touch_mode_listeners.array() { list.remove(identity)?; }
        Ok(())
    }

    /// Original alive check, lazy CoreOj COW owner and nullable registration.
    fn add_on_window_attach_listener_body(&self, listener: Option<Arc<dyn OnWindowAttachListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        self.window_attach_listeners.ensure_array(self)?.add(listener.map(WindowElement::WindowAttach))
    }
    /// Original absent-list return and first matching nullable listener removal.
    fn remove_on_window_attach_listener_body(&self, listener: Option<&Arc<dyn OnWindowAttachListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let identity = listener.map(|listener| Arc::as_ptr(listener).cast::<()>() as usize);
        if let Some(list) = self.window_attach_listeners.array() { list.remove(identity)?; }
        Ok(())
    }

    /// Original alive check, lazy CoreOj COW list and nullable add.
    fn add_on_enter_animation_complete_listener_body(&self, listener: Option<Arc<dyn OnEnterAnimationCompleteListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        self.enter_animation_complete_listeners.ensure_array(self)?.add(listener.map(WindowElement::EnterAnimation))
    }
    /// Original first matching listener removal; absent collection stays absent.
    fn remove_on_enter_animation_complete_listener_body(&self, listener: Option<&Arc<dyn OnEnterAnimationCompleteListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let identity = listener.map(|listener| Arc::as_ptr(listener).cast::<()>() as usize);
        if let Some(list) = self.enter_animation_complete_listeners.array() { list.remove(identity)?; }
        Ok(())
    }

}

impl ObserverRead<'_> {
    /// Original COW iterator, including recursive dispatch and dispatch on a
    /// dead observer. Only add/remove check alive; no new generation veto.
    /// # Safety
    /// Same hierarchy/main owner and resident listener issuers.
    pub unsafe fn dispatch_on_window_focus_change(&self, has_focus: bool) -> Result<(), CallbackFailure> {
        let Some(list) = self.window_focus_listeners.selected(self)? else { return Ok(()); };
        if list.list.size() == 0 { return Ok(()); }
        let snapshot = list.snapshot()?;
        for (entry_index, value) in snapshot.data.elements().iter().enumerate() {
            let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let WindowElement::Focus(listener) = target(value) else { unreachable!("sealed focus list issuer") };
            listener.on_window_focus_changed_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?, has_focus)?;
        }
        Ok(())
    }
    /// # Safety
    /// Same hierarchy/main owner; full old snapshot remains rooted to RETURN.
    pub unsafe fn dispatch_on_window_visibility_change(&self, visibility: i32) -> Result<(), CallbackFailure> {
        let Some(list) = self.window_visibility_listeners.selected(self)? else { return Ok(()); };
        if list.list.size() == 0 { return Ok(()); }
        let snapshot = list.snapshot()?;
        for (entry_index, value) in snapshot.data.elements().iter().enumerate() {
            let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let WindowElement::Visibility(listener) = target(value) else { unreachable!("sealed visibility list issuer") };
            listener.on_window_visibility_changed_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?, visibility)?;
        }
        Ok(())
    }
    /// Original recursive global-focus dispatch uses one original COW snapshot.
    /// # Safety
    /// Same hierarchy owner and borrowed original View references, with all old
    /// listener/capture sources retained through callbacks and release RETURN.
    pub unsafe fn dispatch_on_global_focus_change(&self,old:Option<&Reference>,new:Option<&Reference>)->Result<(),CallbackFailure>{
        let Some(list)=self.global_focus_listeners.selected(self)?else{return Ok(());};
        if list.list.size()==0{return Ok(());}
        let snapshot=list.snapshot()?;
        for (entry_index, value) in snapshot.data.elements().iter().enumerate(){
            let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let WindowElement::GlobalFocus(listener)=target(value)else{unreachable!("sealed global-focus list issuer")};
            listener.on_global_focus_changed_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?, old,new)?;
        }
        Ok(())
    }
    /// Original recursive iterator, no alive check and no start/end state.
    /// # Safety
    /// Same actual hierarchy/main owner; all old captures remain held to RETURN.
    pub unsafe fn dispatch_on_touch_mode_changed(&self, in_touch_mode: bool) -> Result<(), CallbackFailure> {
        let Some(list) = self.touch_mode_listeners.selected(self)? else { return Ok(()); };
        if list.list.size() == 0 { return Ok(()); }
        let snapshot = list.snapshot()?;
        for (entry_index, value) in snapshot.data.elements().iter().enumerate() {
            let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let WindowElement::TouchMode(listener) = target(value) else { unreachable!("sealed touch-mode list issuer") };
            listener.on_touch_mode_changed_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?, in_touch_mode)?;
        }
        Ok(())
    }
    /// Original iterator captures this same recursive list at dispatch entry.
    /// # Safety
    /// Same hierarchy/main owner; no listener storage lock crosses callbacks.
    pub unsafe fn dispatch_on_window_attached_change(&self, attached: bool) -> Result<(), CallbackFailure> {
        let Some(list) = self.window_attach_listeners.selected(self)? else { return Ok(()); };
        if list.list.size() == 0 { return Ok(()); }
        let snapshot = list.snapshot()?;
        for (entry_index, value) in snapshot.data.elements().iter().enumerate() {
            let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let WindowElement::WindowAttach(listener) = target(value) else { unreachable!("sealed window-attach list issuer") };
            if attached { listener.on_window_attached_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?)?; } else { listener.on_window_detached_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?)?; }
        }
        Ok(())
    }
    /// Original recursive COW iterator; Android 14 does not merge this field.
    /// # Safety
    /// Same hierarchy/main owner, actual callback/code and full old captures.
    pub unsafe fn dispatch_on_enter_animation_complete(&self) -> Result<(), CallbackFailure> {
        let Some(list) = self.enter_animation_complete_listeners.selected(self)? else { return Ok(()); };
        if list.list.size() == 0 { return Ok(()); }
        let snapshot = list.snapshot()?;
        for (entry_index, value) in snapshot.data.elements().iter().enumerate() {
            let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let WindowElement::EnterAnimation(listener) = target(value) else { unreachable!("sealed enter-animation list issuer") };
            listener.on_enter_animation_complete_in_borrow(&snapshot.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?)?;
        }
        Ok(())
    }
}

impl ObserverRead<'_> {
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_window_focus_change_listener(&self, listener: Option<Arc<dyn OnWindowFocusChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_window_focus_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_window_focus_change_listener_with(&self,
        make: impl FnOnce() -> Result<Option<Arc<dyn OnWindowFocusChangeListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        let result = {
            // Drop an uncalled factory before retaining the original failure,
            // just as the old by-value body did. No allocation or eager call.
            let mut make = Some(make);
            self.add_on_window_focus_change_listener_with_body(&mut ||
                make.take().expect("one original listener factory")())
        };
        result
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_window_focus_change_listener(&self, listener: Option<&Arc<dyn OnWindowFocusChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_window_focus_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_window_focus_change_listener_identity(&self, identity: Option<usize>) -> Result<(), CallbackFailure>{
        self.remove_on_window_focus_change_listener_identity_body(identity)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_window_visibility_change_listener(&self, listener: Option<Arc<dyn OnWindowVisibilityChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_window_visibility_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_window_visibility_change_listener_with(&self,
        make: impl FnOnce() -> Result<Option<Arc<dyn OnWindowVisibilityChangeListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        let result = {
            // Drop an uncalled factory before retaining the original failure,
            // just as the old by-value body did. No allocation or eager call.
            let mut make = Some(make);
            self.add_on_window_visibility_change_listener_with_body(&mut ||
                make.take().expect("one original listener factory")())
        };
        result
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_window_visibility_change_listener(&self, listener: Option<&Arc<dyn OnWindowVisibilityChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_window_visibility_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_window_visibility_change_listener_identity(&self, identity: Option<usize>) -> Result<(), CallbackFailure>{
        self.remove_on_window_visibility_change_listener_identity_body(identity)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_global_focus_change_listener(&self,listener:Option<Arc<dyn OnGlobalFocusChangeListener>>)->Result<(),CallbackFailure>{
        self.add_on_global_focus_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_global_focus_change_listener(&self,listener:Option<&Arc<dyn OnGlobalFocusChangeListener>>)->Result<(),CallbackFailure>{
        self.remove_on_global_focus_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_touch_mode_change_listener(&self, listener: Option<Arc<dyn OnTouchModeChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_touch_mode_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_touch_mode_change_listener(&self, listener: Option<&Arc<dyn OnTouchModeChangeListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_touch_mode_change_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_window_attach_listener(&self, listener: Option<Arc<dyn OnWindowAttachListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_window_attach_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_window_attach_listener(&self, listener: Option<&Arc<dyn OnWindowAttachListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_window_attach_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_enter_animation_complete_listener(&self, listener: Option<Arc<dyn OnEnterAnimationCompleteListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_enter_animation_complete_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_enter_animation_complete_listener(&self, listener: Option<&Arc<dyn OnEnterAnimationCompleteListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_enter_animation_complete_listener_body(listener)
    }
}

impl ObserverRead<'_> {
    /// Register before the original synchronous callback for an already shown window.
    /// # Safety
    /// Use this hierarchy's actual callback owner/thread. The selected entry's
    /// captures and code remain held through the call and release RETURN.
    pub unsafe fn add_on_window_shown_listener(&self, listener: Option<Arc<dyn OnWindowShownListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        self.window_shown_listeners.ensure_array(self)?;
        let array = self.window_shown_listeners.selected(self)?.ok_or_else(super::unpaired_scope)?;
        array.add(listener.clone())?;
        let result = if self.window_shown.load(std::sync::atomic::Ordering::Relaxed) {
            (|| {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let entry = array.capture_entry(listener)?;
                let result = listener.on_window_shown_in_borrow(&entry.borrow(listener)?);
                super::finish_dispatch(result, (listener.clone(), entry))
            })()
        } else { Ok(()) };
        // Publication precedes the immediate callback, including failure.
        super::finish_dispatch(result, listener)
    }
    /// Remove the first entry with this same original nullable listener identity.
    pub fn remove_on_window_shown_listener(&self, listener: Option<&Arc<dyn OnWindowShownListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        if let Some(array) = self.window_shown_listeners.array() { array.remove_same(listener)?; }
        Ok(())
    }
    /// Mark shown before reading listeners, then use the original Access/finally end.
    /// # Safety
    /// Dispatch on the original hierarchy owner/thread; preserve each old entry's
    /// actual receiver and code through invocation, CF and final release RETURN.
    pub unsafe fn dispatch_on_window_shown(&self) -> Result<(), CallbackFailure> {
        self.window_shown.store(true, std::sync::atomic::Ordering::Relaxed);
        let Some(array) = self.window_shown_listeners.selected(self)? else { return Ok(()); };
        if array.size() == 0 { return Ok(()); }
        let access = array.start()?;
        let result = (|| {
            for (index, listener) in access.data().iter().enumerate() {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                listener.on_window_shown_in_borrow(&access.borrow(index, Arc::as_ptr(listener).cast::<()>() as usize)?)?;
            }
            Ok(())
        })();
        array.end();
        access.finish(result)
    }
}
