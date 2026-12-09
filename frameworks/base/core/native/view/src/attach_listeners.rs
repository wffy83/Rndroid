// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View attach-listener COW field and actual callback ownership.
use crate::native_view::{attach_listener_abi as abi, View, ViewObject, ViewReference};
use crate::native_view::object_abi::View as SdkView;
use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void, sync::Arc};

struct Callback<T> {
    instance: T,
    attached: abi::Notify,
    detached: abi::Notify,
}
enum Storage {
    Owner(OwnerLocalValue<Callback<Reference>>),
    Resident(Arc<Callback<SharedReference>>),
    Framework(Arc<AttachStateCallback>),
}
pub(crate) type AttachStateCallback = dyn Fn(&ViewReference, bool) -> Result<(), CallbackFailure> + Send + Sync;

impl Storage {
    unsafe fn invoke(&self, view: &SdkView<'_>, source: &ViewReference, attached: bool) -> Result<*mut c_void, CallbackFailure> {
        match self {
            Self::Owner(local) => local.with(|original| {
                let callback = if attached { original.attached } else { original.detached };
                callback(original.instance.as_ptr(), view)
            }).map_err(CallbackFailure::new),
            Self::Resident(original) => {
                let callback = if attached { original.attached } else { original.detached };
                Ok(callback(original.instance.as_ptr(), view))
            }
            Self::Framework(callback) => { callback(source, attached)?; Ok(std::ptr::null_mut()) }
        }
    }

    fn fence(&self, source: &crate::native_view::ViewReference)
        -> Result<Option<OwnerLocalValue<OwnerLocalValue<Callback<Reference>>>>, CallbackFailure> {
        let Self::Owner(local) = self else { return Ok(None); };
        let source = unsafe { SourceLease::from_reference(source.as_reference()) };
        local.release_fence(source).map(Some).map_err(CallbackFailure::new)
    }
}
/// The original COW element owns its callback data. Its enclosing View is an
/// inward edge (often this same View): it is held only while a dispatch runs,
/// so registration never closes a View -> listener -> View cycle.
pub(super) struct Listener {
    identity: usize,
    enclosing: Option<std::sync::Weak<View>>,
    local: Storage,
}

impl Listener {
    unsafe fn from_input(input: &abi::Listener, resident: bool) -> Result<Arc<Self>, CallbackFailure> {
        let enclosing=input.enclosing.as_ref().map(|enclosing|crate::native_view::object_owner::weak_view(enclosing.object.as_reference())).transpose()?;
        let local = if resident {
            Storage::Resident(Arc::new(Callback {
                instance: SharedReference::from_owned(input.instance.clone()),
                attached: input.attached, detached: input.detached,
            }))
        } else {
            let local = OwnerLocalValue::bind(Callback {
                instance: input.instance.clone(),
                attached: input.attached, detached: input.detached,
            }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
            Storage::Owner(local)
        };
        Ok(Arc::new(Self{identity:input.instance.as_ptr() as usize,enclosing,local}))
    }
    unsafe fn invoke(self:&Arc<Self>,view:&SdkView<'_>,source:&ViewReference,attached:bool)->Result<(),CallbackFailure>{
        let result = self.local.invoke(view, source, attached)?;
        if result.is_null(){Ok(())}else{
            Err(CallbackFailure::from_owned_handle(result))
        }
    }
}
impl View {
    pub(crate) fn add_attach_state_callback(&self, callback: Arc<AttachStateCallback>) -> Result<(), CallbackFailure> {
        let identity = Arc::as_ptr(&callback).cast::<()>() as usize;
        let entry = Arc::new(Listener { identity, enclosing: None, local: Storage::Framework(callback) });
        self.change_attach_listener(Some(entry), None)
    }

    pub(crate) fn remove_attach_state_callback(&self, callback: &Arc<AttachStateCallback>) -> Result<(), CallbackFailure> {
        self.change_attach_listener(None, Some(Arc::as_ptr(callback).cast::<()>() as usize))
    }

    fn change_attach_listener(&self,incoming:Option<Arc<Listener>>,
        remove:Option<usize>)->Result<(),CallbackFailure>{
        let old = {
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Original COW add/remove: mutate a new array, keep the old iterator
            // array intact. No callback or final data release runs under this lock.
            if remove.is_some() && fields.attach_state_listeners.is_none(){return Ok(());}
            let mut values=fields.attach_state_listeners.as_ref()
                .map_or_else(Vec::new,|array|array.as_ref().clone());
            if let Some(identity)=remove{
                let Some(index)=values.iter().position(|listener|listener.as_ref()
                    .map_or(identity==0,|listener|listener.identity==identity)) else{return Ok(());};
                values.remove(index);
            }else{values.push(incoming);}
            fields.listener_info_initialized=true;
            fields.attach_state_listeners.replace(Arc::new(values))
        };
        drop(old);
        Ok(())
    }
    pub(super) unsafe fn dispatch_attach_listeners(&self,attached:bool)->Result<(),CallbackFailure>{
        let array=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attach_state_listeners.clone();
        let Some(array)=array.filter(|array|!array.is_empty()) else{return Ok(());};
        let scope = ();
        let source = self.inherited_view().reference()?;
        let receiver = SdkView::issue(source.as_reference(), &scope);
        // A COW iterator owns ALL old entries, and their enclosing Views, before
        // the first callback can remove them or release another owner.
        let mut enclosing=Vec::new();
        let result=(||{
            for listener in array.iter().flatten(){
                if let Some(view)=&listener.enclosing{
                    let view=view.upgrade().ok_or_else(||CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
                    let source = view.reference()?;
                    enclosing.push((listener.local.fence(&source)?, source));
                }
            }
            for listener in array.iter(){
                listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .invoke(&receiver,&source,attached)?;
            }
            Ok::<_,CallbackFailure>(())
        })();
        // Fixed retirement order on both success and failure. No eager error box.
        let _guard=(array,enclosing,receiver);
        result
    }
}

/// # Safety
/// The borrowed listener and actual View stay on their original Looper.
// API: M:android.view.View#addOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_add_attach_listener(view:*const Reference,
    listener:*const abi::Listener)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let listener=listener.as_ref().map(|input|Listener::from_input(input,false)).transpose()?;
        view.view().change_attach_listener(listener,None)
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same addOnAttachStateChangeListener for a Send+Sync resident listener on any View thread.
/// # Safety
/// The listener instance operations are thread-safe (Arc-backed) and live through final release.
// API: M:android.view.View#addOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_add_resident_attach_listener(view:*const Reference,
    listener:*const abi::Listener)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(view)?;
        let listener=listener.as_ref().map(|input|Listener::from_input(input,true)).transpose()?;
        view.view().change_attach_listener(listener,None)
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same View/original listener identity and serialized hierarchy owner.
// API: M:android.view.View#removeOnAttachStateChangeListener(android.view.View.OnAttachStateChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_remove_attach_listener(view:*const Reference,
    listener:*const Reference)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        view.view().change_attach_listener(None,Some(listener.as_ref()
            .map_or(0,|listener|listener.as_ptr() as usize)))
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
