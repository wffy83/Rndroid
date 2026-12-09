// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original single ViewGroup.mOnHierarchyChangeListener field. Original
//! child-list stores and concrete onViewAdded/Removed run before this callback.
use crate::native_view::{hierarchy_listener_abi as abi,ViewGroup};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void,sync::Arc};
struct Local{instance:Reference,added:unsafe extern "C" fn(*const c_void,*const Reference,*const Reference)->*mut c_void,
    removed:unsafe extern "C" fn(*const c_void,*const Reference,*const Reference)->*mut c_void}
pub(super) struct Listener {
    local: OwnerLocalValue<Local>,
}
impl Listener {
    unsafe fn new(input: &abi::Listener) -> Result<Arc<Self>, CallbackFailure> {
        let local = OwnerLocalValue::bind(Local {
            instance: input.instance.clone(),
            added: input.added,
            removed: input.removed,
        }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Arc::new(Self { local }))
    }
}
impl ViewGroup{
    unsafe fn replace_hierarchy_listener(&self,incoming:Option<Arc<Listener>>)->Result<(),CallbackFailure>{
        let old={let mut fields=self.fields.lock().unwrap();
            std::mem::replace(&mut fields.hierarchy_listener,incoming.clone())};
        // Keep the original incoming argument through a reentrant old Drop.
        drop(old);
        Ok(())
    }
    /// Called ONLY at the original dispatchViewAdded/Removed listener point,
    /// after its concrete virtual method and its accepted side-effect prefix.
    pub(super) unsafe fn notify_hierarchy_listener(&self,child:&Arc<dyn crate::native_view::ViewObject>,added:bool,
        source:Option<&crate::native_view::ViewReference>,child_source:Option<&crate::native_view::ViewReference>)->Result<(),CallbackFailure>{
        let listener=self.fields.lock().unwrap().hierarchy_listener.clone();
        let Some(listener)=listener else{return Ok(());};
        let parent=match source{
            Some(source)=>{
                if !Arc::ptr_eq(source.view(),&self.view){return Err(crate::native_view::construction::unpaired(
                    "hierarchy callback received another actual parent source"));}
                source.as_reference()
            },
            None=>self.view.reference()?.as_reference(),
        };
        let child=match child_source{
            Some(source)=>{
                if !source.inward_binding().same_allocation(&crate::native_view::ViewBinding::from_allocation(child)){
                    return Err(crate::native_view::construction::unpaired("hierarchy callback received another actual child source"));
                }
                source.as_reference()
            },
            None=>child.inherited_view().reference()?.as_reference(),
        };
        let failure = listener.local.with(|local| {
            let invoke = if added { local.added } else { local.removed };
            invoke(local.instance.as_ptr(), &parent, &child)
        });
        drop(listener);
        let failure = failure.map_err(CallbackFailure::new)?;
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
}
/// # Safety
/// Actual same ViewGroup owner and borrowed nullable original listener metadata.
// API: M:android.view.ViewGroup#setOnHierarchyChangeListener(android.view.ViewGroup.OnHierarchyChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_hierarchy_listener(view:*const Reference,input:*const abi::Listener)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(view)?;crate::native_view::object_owner::check_ui_owner(view.view())?;
        let allocation=view.allocation()?;
        let group=allocation.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(None))?;
        let listener=input.as_ref().map(|input|Listener::new(input)).transpose()?;
        group.replace_hierarchy_listener(listener)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
