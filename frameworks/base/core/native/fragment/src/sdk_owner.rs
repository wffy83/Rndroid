// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/app/Fragment.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original Fragment API allocation and same-owner declaring callback adapter.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_fragment::object::{Callbacks,Event,Fragment};
use crate::native_fragment::menu::MenuEvent;
use crate::native_menu::{export_bound_inflater, export_item, export_menu, MenuItem};
use native_application_abi::{LocalFieldValue,Reference,SharedReference,SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_layout_inflater::{InflatedViewReference,LayoutInflater};
use crate::native_view::object_abi::ConstructorContext;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void,sync::{Arc,Weak}};
use crate::native_fragment::sdk_abi as abi;
type Result<T>=std::result::Result<T,CallbackFailure>;
struct Declared{
    name:Vec<u16>,local:LocalFieldValue,
    create:Option<abi::Lifecycle>,resume:Option<abi::Lifecycle>,destroy:Option<abi::Lifecycle>,
    pause: Option<abi::Lifecycle>,
    create_view:Option<abi::CreateView>,
    view_created: Option<abi::ViewCreated>,
    destroy_view: Option<abi::Lifecycle>,
    trim_memory:Option<abi::TrimMemory>,
    create_options_menu: Option<abi::CreateOptionsMenu>,
    prepare_options_menu: Option<abi::PrepareOptionsMenu>,
    options_menu_closed: Option<abi::OptionsMenuClosed>,
    destroy_options_menu: Option<abi::DestroyOptionsMenu>,
    options_item_selected: Option<abi::MenuItemSelected>,
    context_item_selected: Option<abi::MenuItemSelected>,
    hidden_changed: Option<abi::HiddenChanged>,
}
fn checked(failure:*mut c_void)->Result<()>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
struct Outward{fragment:Arc<Fragment>,_source:SourceLease}
/// Actual SDK reference retains the same Fragment's whole current field graph.
pub fn reference(fragment:Arc<Fragment>)->Result<Reference>{
    let source=fragment.callback_source()?;
    Ok(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Outward{fragment,_source:source})).cast(),retain,release, REFERENCE_CLASS.identity()) })
}
/// # Safety
/// Only the original SDK issuer is admitted; no APP data layout is inspected.
pub unsafe fn acquire(input:&Reference)->Result<Arc<Fragment>>{
    if !input.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(Some(
            &"API object is not the same original Fragment".to_utf16_vec())));
    }
    Ok((*input.as_ptr().cast::<Outward>()).fragment.clone())
}
/// Internal manager/field member. It owns the original Fragment, never an
/// outward root back into Activity->manager. Its only foreign member is resident.
pub fn inward_reference(fragment:Arc<Fragment>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(fragment).cast(),retain_inward,release_inward, INWARD_REFERENCE_CLASS.identity()) }
}
/// # Safety
/// Same original manager-issued inward member, retained for this call.
pub unsafe fn inward_acquire(value:&Reference)->Result<Arc<Fragment>>{
    if !value.has_class(INWARD_REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<Fragment>());Ok(Arc::from_raw(value.as_ptr().cast::<Fragment>()))
}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Outward>());}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Outward>()));}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn retain_inward(data:*const c_void){Arc::increment_strong_count(data.cast::<Fragment>());}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn release_inward(data:*const c_void){drop(Arc::from_raw(data.cast::<Fragment>()));}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn retain_source(data:*const c_void){Arc::increment_strong_count(data.cast::<Weak<Fragment>>());}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn release_source(data:*const c_void){drop(Arc::from_raw(data.cast::<Weak<Fragment>>()));}
// API: C:android.app.Fragment#<init>()
unsafe extern "C" fn root_source(data:*const c_void,output:*mut abi::Fragment)->*mut c_void{
    let result=(||{
        let fragment=(*data.cast::<Weak<Fragment>>()).upgrade()
            .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"non-null Fragment member retired")))?;
        output.write(abi::Fragment(reference(fragment)?));Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
impl Declared{
    unsafe fn call<T>(&self,fragment:&Arc<Fragment>,body:impl FnOnce(*const c_void,&abi::Fragment)->Result<T>)->Result<T>{
        let receiver=abi::Fragment(reference(fragment.clone())?);
        let mut object=std::ptr::null();
        checked((self.local.borrow_operation())(self.local.owner().as_ptr(),&mut object))?;
        let object=object.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        body(object.as_ptr(),&receiver)
    }
}
impl Callbacks for Declared{
    unsafe fn hidden_changed(&self, fragment: &Arc<Fragment>, hidden: bool) -> Result<()> {
        let Some(method) = self.hidden_changed else { return Ok(()); };
        unsafe { self.call(fragment, |data, receiver| checked(method(data, receiver, hidden))) }
    }

    unsafe fn options_menu(&self, fragment: &Arc<Fragment>, event: MenuEvent<'_>) -> Result<()> {
        match event {
            MenuEvent::Create(menu, inflater) => {
                let Some(method) = self.create_options_menu else { return Ok(()); };
                self.call(fragment, |data, receiver| {
                    let menu = export_menu(menu.own_reference()?)?;
                    let inflater = export_bound_inflater(inflater.clone())?;
                    checked(method(data, receiver, &menu, &inflater))
                })
            }
            MenuEvent::Prepare(menu) => {
                let Some(method) = self.prepare_options_menu else { return Ok(()); };
                self.call(fragment, |data, receiver| {
                    let menu = export_menu(menu.own_reference()?)?;
                    checked(method(data, receiver, &menu))
                })
            }
            MenuEvent::Close(menu) => {
                let Some(method) = self.options_menu_closed else { return Ok(()); };
                self.call(fragment, |data, receiver| {
                    let menu = menu.map(|menu| export_menu(menu.own_reference()?)).transpose()?;
                    checked(method(data, receiver, menu.as_ref()))
                })
            }
            MenuEvent::Destroy => {
                let Some(method) = self.destroy_options_menu else { return Ok(()); };
                self.call(fragment, |data, receiver| checked(method(data, receiver)))
            }
        }
    }

    unsafe fn menu_item_selected(&self, fragment: &Arc<Fragment>, item: &Arc<MenuItem>, context: bool)
        -> Result<bool> {
        let method = if context { self.context_item_selected } else { self.options_item_selected };
        let Some(method) = method else { return Ok(false); };
        self.call(fragment, |data, receiver| {
            let item = export_item(item.clone())?;
            let mut selected = false;
            checked(method(data, receiver, &item, &mut selected))?;
            Ok(selected)
        })
    }

    unsafe fn trim_memory(&self, fragment:&Arc<Fragment>, level:i32)->Result<()> {
        match self.trim_memory {
            Some(call)=>self.call(fragment,|instance,receiver|checked(call(instance,receiver,level))),
            None=>Ok(()), // Fragment.onTrimMemory is empty; child traversal follows.
        }
    }
    fn class_name(&self)->&[u16]{&self.name}
    fn source(&self,fragment:&Arc<Fragment>)->Result<SourceLease>{
        unsafe{crate::native_view::local_field_value::source_for_owner(&self.local,fragment.clone(),
            Arc::as_ptr(fragment) as usize)}
    }
    unsafe fn inflate(&self,fragment:&Arc<Fragment>,context:&ConstructorContext,attrs:&XmlParserSdkView)->Result<()>{
        fragment.super_inflate(context,attrs)
    }
    unsafe fn attach(&self,fragment:&Arc<Fragment>,_context:&ConstructorContext)->Result<()>{
        fragment.super_attach();Ok(())
    }
    unsafe fn lifecycle(&self,fragment:&Arc<Fragment>,event:Event,saved:Option<&native_bundle_object_client::Bundle>)->Result<()>{
        let method=match event{Event::Create=>self.create,Event::Resume=>self.resume,
            Event::Pause=>self.pause,Event::DestroyView=>self.destroy_view,Event::Destroy=>self.destroy,_=>None};
        let Some(method)=method else{return fragment.super_lifecycle(event)};
        self.call(fragment,|instance,receiver|{
            let saved:Option<Reference>=saved.map(|saved|saved.as_reference());
            checked(method(instance,receiver,saved.as_ref().map_or(std::ptr::null(),|saved|saved as *const Reference)))
        })
    }
    unsafe fn create_view(&self,fragment:&Arc<Fragment>,inflater:&Arc<LayoutInflater>,
        container: Option<&crate::native_view::ViewReference>,
        saved:Option<&native_bundle_object_client::Bundle>)->Result<Option<InflatedViewReference>>{
        let Some(method)=self.create_view else{return Ok(None)};
        self.call(fragment,|instance,receiver|{
            let inflater = inflater.reference()?;
            let inflater = native_layout_inflater_client::LayoutInflaterLease::issue(inflater.as_reference());
            let mut present=false;let mut result=std::mem::MaybeUninit::uninit();
            let scope = ();
            let container = container.map(|view| abi::View::issue(view.as_reference(), &scope));
            let saved:Option<Reference>=saved.map(|saved|saved.as_reference());
            checked(method(instance,receiver,&inflater,
                container.as_ref(),
                saved.as_ref().map_or(std::ptr::null(),|saved|saved as *const Reference),
                &mut present,result.as_mut_ptr()))?;
            if !present{return Ok(None)}
            let result=result.assume_init();
            let view=crate::native_view::ViewReference::acquire_from_reference(result.as_reference())
                .and_then(|view|view.ok_or_else(||CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,"Fragment returned a noncanonical View"))))?;
            Ok(Some(InflatedViewReference::from_framework(&view)))
        })
    }
    unsafe fn view_created(&self, fragment:&Arc<Fragment>, view:&InflatedViewReference,
        saved:Option<&native_bundle_object_client::Bundle>)->Result<()> {
        let Some(method) = self.view_created else { return Ok(()); };
        self.call(fragment, |instance, receiver| {
            let saved = saved.map(|value| value.as_reference());
            let view = abi::View::issue(view.borrowed_reference().clone(), view);
            checked(method(instance, receiver, &view,
                saved.as_ref().map_or(std::ptr::null(), |value| value)))
        })
    }
}
/// Original Fragment() with constructor-issued declaring callbacks and existing
/// MAIN capability/Fields. Outputs keep their original identity and code.
/// # Safety
/// Same actual owner and retained declaring object/code/metadata through RETURN.
// API: C:android.app.Fragment#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_new(declaration:*const abi::Declaration,output:*mut abi::Fragment,
    source:*mut abi::Source)->*mut c_void{
    let result=(||{
        let declaration=declaration.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if declaration.struct_size!=std::mem::size_of::<abi::Declaration>() as u32||declaration.version!=abi::DECLARATION_VERSION{
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"Fragment declaration cohort")));
        }
        let mut name=Vec::new();name.try_reserve_exact(declaration.class_name_length)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        if declaration.class_name_length!=0{name.extend_from_slice(std::slice::from_raw_parts(
            declaration.class_name,declaration.class_name_length));}
        let fragment=Fragment::new(Arc::new(Declared{name,local:declaration.local.clone(),create:declaration.on_create,
            resume:declaration.on_resume,destroy:declaration.on_destroy,create_view:declaration.on_create_view,
            pause:declaration.on_pause,
            view_created:declaration.on_view_created,destroy_view:declaration.on_destroy_view,
            trim_memory:declaration.on_trim_memory,
            create_options_menu: declaration.on_create_options_menu,
            prepare_options_menu: declaration.on_prepare_options_menu,
            options_menu_closed: declaration.on_options_menu_closed,
            destroy_options_menu: declaration.on_destroy_options_menu,
            options_item_selected: declaration.on_options_item_selected,
            context_item_selected: declaration.on_context_item_selected,
            hidden_changed: declaration.on_hidden_changed,
        }));
        let result=reference(fragment.clone())?;
        let backedge = Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Arc::downgrade(&fragment))).cast(), retain_source, release_source);
        source.write(abi::Source { object: SharedReference::from_owned(backedge), root: root_source });
        output.write(abi::Fragment(result));Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Set the original Fragment options-menu flag on the owner Looper.
/// # Safety
/// The reference is the same live SDK Fragment on its original Looper.
// API: M:android.app.Fragment#setHasOptionsMenu(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_set_has_options_menu(input: &Reference, enabled: bool) -> *mut c_void {
    acquire(input).and_then(|fragment| fragment.set_menu_flag(true, enabled))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Set the original Fragment menu-visibility hint on the owner Looper.
/// # Safety
/// The reference is the same live SDK Fragment on its original Looper.
// API: M:android.app.Fragment#setMenuVisibility(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_set_menu_visibility(input: &Reference, visible: bool) -> *mut c_void {
    acquire(input).and_then(|fragment| fragment.set_menu_flag(false, visible))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Fragment.getContext(), with a genuine nullable result.
/// # Safety
/// Same live canonical Fragment and writable nullable Context output.
// API: M:android.app.Fragment#getContext()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_context(input:*const Reference,present:*mut bool,output:*mut ConstructorContext)->*mut c_void{
    let result=(||{
        let fragment=acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let context=fragment.context()?;present.write(context.is_some());if let Some(context)=context{output.write(context)};Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original Fragment receiver during its onDestroyView override.
// API: M:android.app.Fragment#onDestroyView()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_super_destroy_view(input: *const Reference) -> *mut c_void {
    let result = (|| acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?
        .super_lifecycle(Event::DestroyView))();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original Fragment receiver during the parent's pause callback.
// API: M:android.app.Fragment#onPause()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_super_pause(input: *const Reference) -> *mut c_void {
    let result = (|| acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?
        .super_lifecycle(Event::Pause))();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same canonical Fragment receiver and original lifecycle callback/root.
// API: M:android.app.Fragment#onCreate(android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_super_create(input:*const Reference)->*mut c_void{
    let result=(||acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?
        .super_lifecycle(Event::Create))();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same canonical Fragment receiver and original lifecycle callback/root.
// API: M:android.app.Fragment#onResume()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_super_resume(input:*const Reference)->*mut c_void{
    let result=(||acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?
        .super_lifecycle(Event::Resume))();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same canonical Fragment receiver and original lifecycle callback/root.
// API: M:android.app.Fragment#onDestroy()
#[no_mangle]
pub unsafe extern "C" fn native_fragment_sdk_super_destroy(input:*const Reference)->*mut c_void{
    let result=(||acquire(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?
        .super_lifecycle(Event::Destroy))();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static INWARD_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
