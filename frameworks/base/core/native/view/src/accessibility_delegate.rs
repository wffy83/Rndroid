// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View.mAccessibilityDelegate and its actual nested-class allocation.
//! Declaration storage and the platform ListItemAccessibilityDelegate dispatch.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_view::{accessibility_delegate_abi as abi,View};
use crate::{native_accessibility_node_info::AccessibilityNode, native_view::ViewReference};
use native_application_abi::{Reference, SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void,sync::{Arc,Weak}};

struct Local { instance:Reference }
pub(crate) struct AccessibilityDelegate {
    local:Option<OwnerLocalValue<Local>>,
    name:Box<[u16]>,
    activity:Option<Arc<dyn crate::native_view::ComponentFieldSource>>,
    view:Option<Weak<View>>,
    list_item: bool,
}
#[repr(C)]
struct Lease {
    metadata:abi::Metadata,
    // Actual opaque data retires before its explicit enclosing owners. The
    // allocating Looper carries them through deferred final release.
    object:Arc<AccessibilityDelegate>,
    _fence:Option<OwnerLocalValue<OwnerLocalValue<Local>>>,
    _source:Option<Arc<Sources>>,
}
type Sources=(Option<native_application_abi::SharedReference>,Option<crate::native_view::ViewReference>);
// Metadata points into the immutable name retained by object. The lease transports
// the APP fields, and only the allocating Looper can borrow them.
unsafe impl Send for Lease {}
unsafe impl Sync for Lease {}
impl AccessibilityDelegate {
    pub(crate) fn new_list_item(enclosing_view: &Arc<View>) -> Arc<Self> {
        let name: &[u16] = crate::native_view::declaration_name!("android.widget.AbsListView$ListItemAccessibilityDelegate");
        Arc::new(Self {
            local: None,
            name: name.into(),
            activity: None,
            view: Some(Arc::downgrade(enclosing_view)),
            list_item: true,
        })
    }

    pub(super) fn requires_provider_dispatch(&self) -> bool { self.local.is_some() }

    pub(super) unsafe fn initialize_node(&self, host: &ViewReference, node: &mut AccessibilityNode)
        -> Result<(), CallbackFailure> {
        if let Some(view) = self.list_item_owner() {
            let receiver = view.reference()?.allocation()?;
            let list = receiver.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { list.initialize_accessibility_item(host, node)?; }
        }
        Ok(())
    }

    pub(super) unsafe fn perform_action(&self, host: &ViewReference, action: i32)
        -> Result<bool, CallbackFailure> {
        let Some(view) = self.list_item_owner() else { return Ok(false); };
        let receiver = view.reference()?.allocation()?;
        let list = receiver.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        unsafe { list.perform_accessibility_item_action(host, action) }
    }

    fn list_item_owner(&self) -> Option<Arc<View>> {
        if self.list_item { self.view.as_ref().and_then(Weak::upgrade) } else { None }
    }
    unsafe fn new(declaration:Option<&abi::Declaration>)
        ->Result<Arc<Self>,CallbackFailure>{
        let (local,name,activity,view)=if let Some(declaration)=declaration{
            if declaration.instance.as_ptr().is_null() || declaration.class_name_length==0
                || declaration.class_name.is_null(){return Err(invalid());}
            let mut name=Vec::new();name.try_reserve_exact(declaration.class_name_length)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            name.extend_from_slice(std::slice::from_raw_parts(declaration.class_name,declaration.class_name_length));
            let activity=declaration.enclosing_activity.as_ref().map(|source|
                crate::native_view::object_owner::component_backedge(source)).transpose()?;
            let view=declaration.enclosing_view.as_ref().map(|view|
                crate::native_view::object_owner::weak_view(view.object.as_reference())).transpose()?;
            let local = OwnerLocalValue::bind(Local { instance: declaration.instance.clone() }, None)
                .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
            (Some(local), name.into_boxed_slice(), activity, view)
        }else{(None,"android.view.View$AccessibilityDelegate".to_utf16_vec().into_boxed_slice(),None,None)};
        Ok(Arc::new(Self{local,name,activity,view,list_item:false}))
    }
    fn reference(self:&Arc<Self>)->Result<Reference,CallbackFailure>{
        let mut sources:Sources=(None,None);
        if let Some(activity)=&self.activity{sources.0=activity.root_independent()?.map(|owner| unsafe { native_application_abi::SharedReference::from_owned(owner) });}
        if let Some(view)=&self.view{
            let view=view.upgrade().ok_or_else(||CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
            sources.1=Some(view.reference()?);
        }
        let source=if sources.0.is_none()&&sources.1.is_none(){None}else{Some(Arc::new(sources))};
        let fence = self.local.as_ref().zip(source.as_ref()).map(|(local, source)| {
            local.retain_for_release(SourceLease::Rust(source.clone()))
                .map_err(CallbackFailure::new)
        }).transpose()?;
        let metadata=abi::Metadata{struct_size:std::mem::size_of::<abi::Metadata>()as u32,version:2,
            class_name:self.name.as_ptr(),class_name_length:self.name.len(),
            declaring_class:self.local.as_ref().map(|_|declaring_class as unsafe extern "C" fn(
                *const c_void,*mut Reference)->*mut c_void)};
        Ok(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Lease{metadata,object:self.clone(),_fence:fence,_source:source})).cast(),
            retain_lease,release_lease, native_application_abi::ReferenceClass::ACCESSIBILITY_DELEGATE) })
    }
    fn member(self:&Arc<Self>)->abi::Member{
        abi::Member{object:unsafe { native_application_abi::SharedReference::from_owned(
            Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(),retain_member,release_member)) },
            root:root_member}
    }
}

impl crate::native_view::ViewReference {
    pub(crate) fn has_accessibility_delegate(&self) -> bool {
        self.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_delegate.is_some()
    }

    pub(crate) fn set_platform_accessibility_delegate(&self, delegate: Arc<AccessibilityDelegate>)
        -> Result<(), CallbackFailure> {
        crate::native_view::object_owner::check_ui_owner(self.view())?;
        unsafe { self.view().set_accessibility_delegate(Some(delegate), false) }
    }
}
unsafe fn acquire(reference:&Reference)->Result<Arc<AccessibilityDelegate>,CallbackFailure>{
    if !reference.has_class(native_application_abi::ReferenceClass::ACCESSIBILITY_DELEGATE){return Err(invalid());}
    Ok((*reference.as_ptr().cast::<Lease>()).object.clone())
}
fn invalid()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
    "View.AccessibilityDelegate has no same-owner constructor reference"))}
// API: C:android.view.View.AccessibilityDelegate#<init>(), M:android.view.View#getAccessibilityDelegate()
unsafe extern "C" fn retain_lease(data:*const c_void){Arc::increment_strong_count(data.cast::<Lease>());}
// API: C:android.view.View.AccessibilityDelegate#<init>(), M:android.view.View#getAccessibilityDelegate()
unsafe extern "C" fn release_lease(data:*const c_void){drop(Arc::from_raw(data.cast::<Lease>()));}
// API: C:android.view.View.AccessibilityDelegate#<init>(), M:android.view.View#getAccessibilityDelegate()
unsafe extern "C" fn retain_member(data:*const c_void){Arc::increment_strong_count(data.cast::<AccessibilityDelegate>());}
// API: C:android.view.View.AccessibilityDelegate#<init>(), M:android.view.View#getAccessibilityDelegate()
unsafe extern "C" fn release_member(data:*const c_void){drop(Arc::from_raw(data.cast::<AccessibilityDelegate>()));}
// API: C:android.view.View.AccessibilityDelegate#<init>(), M:android.view.View#getAccessibilityDelegate()
unsafe extern "C" fn root_member(data:*const c_void,output:*mut Reference)->*mut c_void{
    Arc::increment_strong_count(data.cast::<AccessibilityDelegate>());
    let object=Arc::from_raw(data.cast::<AccessibilityDelegate>());
    match object.reference(){Ok(reference)=>{output.write(reference);std::ptr::null_mut()},
        Err(original)=>original.into_owned_handle()}
}
// API: C:android.view.View.AccessibilityDelegate#<init>()
unsafe extern "C" fn declaring_class(data:*const c_void,output:*mut Reference)->*mut c_void{
    let lease=&*data.cast::<Lease>();
    let Some(local) = &lease.object.local else { return invalid().into_owned_handle(); };
    match local.with(|local| local.instance.clone()) {
        Ok(reference) => {
            unsafe { output.write(reference) };
            std::ptr::null_mut()
        }
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}

impl View {
    pub(super) fn accessibility_delegate(&self) -> Option<Arc<AccessibilityDelegate>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_delegate.clone()
    }

    pub(crate) fn requires_accessibility_node_provider_dispatch(&self) -> bool {
        self.accessibility_delegate().is_some_and(|delegate| delegate.requires_provider_dispatch())
    }

    pub(super) unsafe fn set_accessibility_delegate(self:&Arc<Self>,incoming:Option<Arc<AccessibilityDelegate>>,
        superclass:bool)->Result<(),CallbackFailure>{
        if !superclass{
            if let Some(class)=self.application_class(){
                if let Some(result)=class.set_accessibility_delegate(self,incoming.as_ref()
                    .map(|delegate|delegate.reference()).transpose()?.as_ref()) {return result;}
            }
        }
        let old={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.accessibility_delegate,incoming)};
        drop(old);
        Ok(())
    }
}

/// # Safety
/// Borrows the declaration on its actual allocating Looper.
// API: C:android.view.View.AccessibilityDelegate#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_view_accessibility_delegate_sdk_new_v2(declaration:*const abi::Declaration,
    output:*mut abi::Object)->*mut c_void{
    let result=(||{let delegate=AccessibilityDelegate::new(declaration.as_ref())?;
        output.write(abi::Object{member:delegate.member(),object:delegate.reference()?});Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original View and nullable delegate on the View owner.
// API: M:android.view.View#setAccessibilityDelegate(android.view.View.AccessibilityDelegate)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_accessibility_delegate(view:*const Reference,
    delegate:*const Reference,superclass:bool)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(view)?;
        let delegate=delegate.as_ref().map(|value|acquire(value)).transpose()?;
        view.view().set_accessibility_delegate(delegate,superclass)})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Original View retained on its Looper and writable output storage.
// API: M:android.view.View#getAccessibilityClassName()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_accessibility_class_name(view: *const Reference,
    output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::sdk::receiver(view)?;
        let name = view.allocation()?.accessibility_class_name();
        let text = crate::native_spannable::PlainText::from_owned(name.to_vec()).rooted();
        output.write(crate::native_spannable::sdk::reference(text));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same original View owner and exclusive nullable getter result slot.
// API: M:android.view.View#getAccessibilityDelegate()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_accessibility_delegate_v2(view:*const Reference,
    present:*mut bool,output:*mut abi::Object)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(view)?;
        let delegate=view.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_delegate.clone();
        present.write(delegate.is_some());if let Some(delegate)=delegate.as_ref(){
            output.write(abi::Object{member:delegate.member(),object:delegate.reference()?});
        }Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
