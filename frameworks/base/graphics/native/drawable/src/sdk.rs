// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Public Drawable/ColorDrawable SDK over the original shared Drawable allocation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "set_tint_sdk.rs"]
mod set_tint;
#[path = "shape_constructor_sdk.rs"]
mod shape_constructor;
#[path="tint_list_sdk.rs"] mod tint_list;
#[path="layer_constructor_sdk.rs"] mod layer_constructor;
#[path="transition_sdk.rs"] mod transition;

/// Original explicit BitmapDrawable constructor, not decoder class selection.
/// # Safety
/// Same paired retained Resources/Bitmap, serialized owner and writable output.
// API: C:android.graphics.drawable.BitmapDrawable#<init>(android.content.res.Resources,android.graphics.Bitmap)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_drawable_sdk_new(
    resources:*const native_resources_read_abi::ResourcesSdkView,bitmap:*const Reference,
    output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{
    let result=(||{
        let bitmap=bitmap.as_ref().map(|bitmap|crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)).transpose()?;
        let object=Arc::new(Mutex::new(super::owner_abi::bitmap_instance(resources.as_ref(),bitmap)?));
        output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(reference(&object)));Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original three-layer public Adaptive constructor; absent layers remain null.
/// # Safety
/// Same original Drawable API arguments/caller; output written only on success.
// API: C:android.graphics.drawable.AdaptiveIconDrawable#<init>(android.graphics.drawable.Drawable,android.graphics.drawable.Drawable,android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_adaptive_icon_sdk_new(background:*const Reference,foreground:*const Reference,
    monochrome:*const Reference,output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{
    let result=(||{
        let drawable = adaptive_icon([background.as_ref(), foreground.as_ref(), monochrome.as_ref()])?;
        output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(reference(&drawable)));
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

pub(crate) unsafe fn adaptive_icon(children: [Option<&Reference>; 3]) -> Result<DrawableReference, CallbackFailure> {
    let instance = super::DrawableInstance::new_adaptive().map_err(super::owner_abi::property_failure)?;
    let handle = super::owner_abi::own_instance(instance);
    let raw = handle.as_native_handle();
    let object = Arc::new(Mutex::new(handle));
    for (index, child) in children.into_iter().enumerate() {
        if let Some(child) = child {
            super::borrow_instance(raw).adaptive_add_child(index, original_instance(child)?)?;
        }
    }
    Ok(object)
}
unsafe fn adaptive_layer(source:*const Reference,index:usize,present:*mut bool,output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{
    let result=(||{
        let drawable=receiver(source)?;
        let original=super::borrow_instance(handle(&drawable));
        if !original.is_adaptive(){return Err(CallbackFailure::new(InvalidDrawableReceiver));}
        let child=original.adaptive_child(index);
        present.write(child.is_some());
        if let Some(child)=child{output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(child.sdk_reference()));}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Returns the same nullable original background field.
/// # Safety
/// Same Adaptive object/output/caller through return.
// API: M:android.graphics.drawable.AdaptiveIconDrawable#getBackground()
#[no_mangle]
pub unsafe extern "C" fn native_adaptive_icon_sdk_background(source:*const Reference,present:*mut bool,
    output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{adaptive_layer(source,0,present,output)}
/// Returns the same foreground, including its original declaring class metadata.
/// # Safety
/// Same Adaptive object/output/caller through return.
// API: M:android.graphics.drawable.AdaptiveIconDrawable#getForeground()
#[no_mangle]
pub unsafe extern "C" fn native_adaptive_icon_sdk_foreground(source:*const Reference,present:*mut bool,
    output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{adaptive_layer(source,1,present,output)}
/// Returns the same nullable original monochrome field.
/// # Safety
/// Same Adaptive object/output/caller through return.
// API: M:android.graphics.drawable.AdaptiveIconDrawable#getMonochrome()
#[no_mangle]
pub unsafe extern "C" fn native_adaptive_icon_sdk_monochrome(source:*const Reference,present:*mut bool,
    output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{adaptive_layer(source,2,present,output)}
/// Original live mutable mask Path field, not a copied geometry snapshot.
/// # Safety
/// Same Adaptive/Path owner, serialized original graphics use.
// API: M:android.graphics.drawable.AdaptiveIconDrawable#getIconMask()
#[no_mangle]
pub unsafe extern "C" fn native_adaptive_icon_sdk_mask(source:*const Reference,output:*mut Reference)->*mut c_void{
    let result=(||{
        let drawable=receiver(source)?;let original=super::borrow_instance(handle(&drawable));
        if !original.is_adaptive(){return Err(CallbackFailure::new(InvalidDrawableReceiver));}
        output.write(crate::native_graphics_path_sdk_owner::reference_for_shared(&original.adaptive_mask()));
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original BitmapDrawable.getBitmap on the actual native concrete class.
/// # Safety
/// Same original Drawable and output storage remain alive through return.
// API: M:android.graphics.drawable.BitmapDrawable#getBitmap()
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_drawable_sdk_bitmap(source:*const Reference,
    present:*mut bool,output:*mut Reference)->*mut c_void{
    match receiver(source){
        Ok(drawable)=>{
            let bitmap=super::borrow_instance(handle(&drawable)).bitmap_drawable_bitmap();
            present.write(bitmap.is_some());
            if let Some(bitmap)=bitmap{output.write(bitmap.as_reference());}
            std::ptr::null_mut()
        },Err(error)=>error.into_owned_handle(),
    }
}
/// Original BitmapDrawable.setTargetDensity(int), preserving comparison/invalidation.
/// # Safety
/// Same canonical original BitmapDrawable and serialized graphics caller.
// API: M:android.graphics.drawable.BitmapDrawable#setTargetDensity(int)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_drawable_sdk_target_density(source:*const Reference,density:i32)->*mut c_void{
    receiver(source).and_then(|drawable|super::borrow_instance(handle(&drawable))
        .set_bitmap_target_density(density)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Same original Drawable.mutate result; the selected original classes return
/// this allocation after their superclass/child mutation, never a replacement.
/// # Safety
/// Same graphics caller keeps receiver/code alive through mutation/failure return.
// API: M:android.graphics.drawable.Drawable#mutate()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_mutate(source:*const Reference,output:*mut Reference)->*mut c_void{
    let result=(||{
        let drawable=receiver(source)?;
        super::borrow_instance(handle(&drawable)).mutate()?;
        output.write((*source).clone());Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original ColorDrawable.setColor on its same final Paint and mutable ColorState.
/// # Safety
/// Same actual original ColorDrawable and graphics serialization through callbacks.
// API: M:android.graphics.drawable.ColorDrawable#setColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_color_drawable_sdk_set_color(source:*const Reference,color:u32)->*mut c_void{
    receiver(source).and_then(|drawable|super::borrow_instance(handle(&drawable)).set_color(color)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original DrawableWrapper(Drawable) constructor with actual declaring-class metadata.
/// A null class table is the ordinary Wrapper; a class table keeps only real overrides.
/// # Safety
/// Every argument is a paired original API object. Declaring fields obey their actual
/// declaration's Looper or shared field policy through final release.
// API: C:android.graphics.drawable.DrawableWrapper#<init>(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_wrapper_sdk_new(child:*const Reference,
    operations:*const super::class_abi::ClassOperations,
    class_name:*const u16,class_name_length:usize,
    output:*mut super::class_abi::DeclaredObject)->*mut c_void{
    let result=(||{
        let class=if !operations.is_null(){
            Some(super::application_class::ApplicationClass::new(operations,
                true,
                if class_name_length==0{&[]}else{std::slice::from_raw_parts(class_name,class_name_length)})?)
        }else{None};
        let instance=super::DrawableInstance::new_plain_wrapper(class).map_err(super::owner_abi::property_failure)?;
        let handle = super::owner_abi::own_instance(instance);
        let raw = handle.as_native_handle();
        // This actual constructor root is established before original setters.
        // Failure retires the same wrapper/child; it never publishes output.
        let object=Arc::new(Mutex::new(handle));
        let child=child.as_ref().map(|child|original_instance(child)).transpose()?;
        super::borrow_instance(raw).set_wrapped_drawable(child)?;
        let same = super::owner_abi::retain_instance(&object.lock().unwrap());
        let inward = weak_reference(Arc::downgrade(&same));
        output.write(super::class_abi::DeclaredObject{object:super::class_abi::DrawableValue::from_owner(reference(&object)),inward});
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
unsafe fn original_instance(reference:&Reference)->Result<Arc<Mutex<super::DrawableInstance>>,CallbackFailure>{
    let original = receiver(reference)?;
    let owned = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(super::owner_abi::retain_instance(&owned))
}
/// Same-platform DrawableInflater consumes the original API result while
/// preserving its allocation and declaring inward identity. It must NEVER
/// take/move this instance as a fresh built-in Drawable value.
/// # Safety
/// source came from the verified same-LoadedApk declaring constructor.
pub unsafe fn original_for_declared_xml(source:Reference)
    ->Result<Arc<Mutex<super::DrawableInstance>>,CallbackFailure>{
    original_instance(&source)
}
/// Same-platform declaring return validation before any APP fields are projected.
/// # Safety
/// source is a canonical Drawable result from the already verified image callback.
pub unsafe fn matches_declaring_name(source:&Reference,expected:&[u16])->Result<bool,CallbackFailure>{
    let original=original_instance(source)?;
    let matches=original.lock().unwrap().application_class.as_ref().map_or(false,|class|
        class.declaring_name().as_ref()==expected);
    Ok(matches)
}
/// Original setDrawable changes this wrapper's same strong child, not a copied state.
/// # Safety
/// Actual wrapper/child/source survive setters, callbacks and final retirement.
// API: M:android.graphics.drawable.DrawableWrapper#setDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_wrapper_sdk_set_drawable(wrapper:*const Reference,
    child:*const Reference)->*mut c_void{
    let result=(||{
        let wrapper=receiver(wrapper)?;
        let child=child.as_ref().map(|child|original_instance(child)).transpose()?;
        super::borrow_instance(handle(&wrapper)).set_wrapped_drawable(child)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original getDrawable returns this same nullable child allocation.
/// # Safety
/// Wrapper stays retained; output is written only for a nonnull original child.
// API: M:android.graphics.drawable.DrawableWrapper#getDrawable()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_wrapper_sdk_get_drawable(wrapper:*const Reference,
    present:*mut bool,output:*mut crate::native_graphics_drawable::class_abi::DrawableValue)->*mut c_void{
    let result=receiver(wrapper).and_then(|wrapper|super::borrow_instance(handle(&wrapper)).wrapped_drawable());
    match result{Ok(child)=>{
        present.write(child.is_some());
        if let Some(child)=child{output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(child.sdk_reference()));}
        std::ptr::null_mut()
    },Err(error)=>error.into_owned_handle()}
}
/// Original explicit superclass draw on the same software/hardware Canvas.
/// # Safety
/// Same original serialized caller; all class/native objects survive return.
// API: M:android.graphics.drawable.DrawableWrapper#draw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_wrapper_sdk_draw(wrapper:*const Reference,
    canvas:*const Reference)->*mut c_void{
    let result=(||{
        let wrapper=receiver(wrapper)?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        super::borrow_instance(handle(&wrapper)).draw_wrapper_super(&canvas.borrowed())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use super::DrawableInstanceHandle;
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};

/// Original same-object Drawable reference used by View's background field.
pub type DrawableReference = Arc<Mutex<DrawableInstanceHandle>>;

/// Same-platform acquisition of the canonical Drawable API result.
/// This clones its SAME original allocation, not a new Drawable or a private cast.
/// # Safety
/// The canonical source and its independent declaring/source root remain valid
/// throughout this borrow and any subsequent use/foreign release return.
pub unsafe fn acquire(source: &Reference) -> Result<DrawableReference, CallbackFailure> {
    receiver(source)
}

/// Issues the canonical API reference for this SAME retained original instance.
/// No instance/state is cloned; the independent returned lease owns a retention.
/// # Safety
/// The actual original instance lease and its declaring/source root remain live
/// through this synchronous metadata issuance and final foreign release RETURN.
pub unsafe fn reference_from_instance(instance:&DrawableInstanceHandle)->Reference{
    reference_from_retained(super::owner_abi::retain_instance(instance))
}

pub(super) fn reference_from_retained(instance: Arc<Mutex<super::DrawableInstance>>) -> Reference {
    reference(&Arc::new(Mutex::new(super::owner_abi::from_instance(instance))))
}

/// Original Drawable.setVisible on the same class and its actual weak callback.
/// # Safety
/// Canonical input, serialized graphics owner and writable bool output.
// API: M:android.graphics.drawable.Drawable#setVisible(boolean,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_visible(input:*const Reference,visible:bool,restart:bool,
    output:*mut bool)->*mut c_void{
    let result=(||{
        let drawable=receiver(input)?;
        output.write(super::borrow_instance(handle(&drawable)).set_visible(visible,restart)?);Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),|error|{
        error.into_owned_handle()
    })
}
/// Original Drawable.getPadding, preserving writes made before a later failure.
/// # Safety
/// Same canonical Drawable, four initialized writable rectangle fields and bool output.
// API: M:android.graphics.drawable.Drawable#getPadding(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_padding(input:*const Reference,padding:*mut i32,
    output:*mut bool)->*mut c_void{
    let result=(||{
        let drawable=receiver(input)?;
        let mut fields=super::Insets{left:*padding,top:*padding.add(1),right:*padding.add(2),bottom:*padding.add(3)};
        let result=super::borrow_instance(handle(&drawable)).get_padding(&mut fields);
        std::ptr::copy_nonoverlapping([fields.left,fields.top,fields.right,fields.bottom].as_ptr(),padding,4);
        output.write(result?);Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),|error|{
        error.into_owned_handle()
    })
}

// The only public part is the exact C-layout metadata prefix. The following
// resident-owned original object is never read as a Rust type by an APP.
#[repr(C)]
struct Object{
    metadata:super::class_abi::ObjectMetadata,
    original:DrawableReference,
    _class_name:Arc<[u16]>,
}

/// Ordinary original Drawable API result. No View/Context is retained by a
/// Drawable's weak callback, and no native Drawable state is copied into an APP.
pub fn reference(drawable: &DrawableReference) -> Reference {
    let original=unsafe{super::borrow_instance(handle(drawable))};
    let class=original.application_class();
    let name:Arc<[u16]>=class.as_ref().map(|class|class.declaring_name()).unwrap_or_else(||
        original.builtin_class_name().map(|name|name.to_utf16_vec())
            .unwrap_or_default().into());
    let metadata=super::class_abi::ObjectMetadata{
        struct_size:std::mem::size_of::<super::class_abi::ObjectMetadata>()as u32,version:3,
        adaptive:original.is_adaptive(),
        class_name:name.as_ptr(),class_name_length:name.len(),
        sdk_class_identity: class.as_ref().map_or(0, |class| class.sdk_class_identity()),
        declaring_class:class.map(|_|declaring_class as unsafe extern "C" fn(
            *const c_void,*mut Reference)->*mut c_void),
        identity:handle(drawable)as usize,
    };
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Object{metadata,original:drawable.clone(),_class_name:name})).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

/// Same-platform PM cache reader; APP ABI remains the original Drawable API.
/// # Safety
/// Original canonical Drawable reference survives the concrete getter/return.
pub unsafe fn original_constant_state(source:&Reference)
    ->Result<Option<super::owner_abi::OriginalConstantState>,CallbackFailure>{
    let drawable=receiver(source)?;
    super::borrow_instance(handle(&drawable)).original_constant_state()
}
// API: M:android.view.View#getBackground()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Object>());
}
// API: M:android.view.View#getBackground()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Object>()));
}
// API: M:android.graphics.drawable.AdaptiveIconDrawable#getForeground()
unsafe extern "C" fn declaring_class(data:*const c_void,output:*mut Reference)->*mut c_void{
    let source=&*data.cast::<Object>();
    // Only the caller's actual original Drawable/class thread policy applies.
    // There is no Frame->APP Rust cast, global instance lookup, or MAIN hop.
    let class=super::borrow_instance(handle(&source.original)).application_class()
        .expect("immutable declaring-class descriptor");
    match class.declaring_instance() {
        Ok(instance) => {
            output.write(instance);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
unsafe fn receiver(reference: *const Reference) -> Result<DrawableReference, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(InvalidDrawableReceiver));
    }
    Ok((*reference.as_ptr().cast::<Object>()).original.clone())
}
fn handle(drawable: &DrawableReference) -> *const c_void {
    drawable.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle()
}

/// Original optional declaring setFilterBitmap override (base implementation is empty).
/// # Safety
/// Same original serialized Drawable and class/source through callback return.
// API: M:android.graphics.drawable.Drawable#setFilterBitmap(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_filter_bitmap(input:*const Reference,value:bool)->*mut c_void{
    let result=receiver(input).and_then(|drawable|{
        let raw=handle(&drawable);
        super::borrow_instance(raw).set_filter_bitmap_virtual(value)
    });
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original declaring setColorFilter, including null; no color/errno reconstruction.
/// # Safety
/// Same actual Drawable and nullable original ColorFilter capability.
// API: M:android.graphics.drawable.Drawable#setColorFilter(android.graphics.ColorFilter)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_color_filter(input:*const Reference,filter:*const native_application_abi::SharedReference)->*mut c_void{
    let result=receiver(input).and_then(|drawable|{
        let raw=handle(&drawable);
        super::borrow_instance(raw).set_filter_virtual(filter.as_ref())
    });
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original declaring getColorFilter, retaining the same nullable API object.
/// # Safety
/// Same retained Drawable and paired uninitialized output; absence does not write it.
// API: M:android.graphics.drawable.Drawable#getColorFilter()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_color_filter(input:*const Reference,
    present:*mut bool,output:*mut Reference)->*mut c_void{
    let result=receiver(input).and_then(|drawable|{
        let raw=handle(&drawable);
        super::borrow_instance(raw).filter_virtual()
    });
    match result{Ok(value)=>{present.write(value.is_some());if let Some(value)=value{output.write(value);}
        std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original isStateful virtual.
/// # Safety
/// Same live serialized Drawable and writable result.
// API: M:android.graphics.drawable.Drawable#isStateful()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_is_stateful(input:*const Reference,output:*mut bool)->*mut c_void{
    match receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).is_stateful()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// Original nullable same int[] base field.
/// # Safety
/// Same original Drawable, array and paired output through synchronous return.
// API: M:android.graphics.drawable.Drawable#getState()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_state(input:*const Reference,
    present:*mut bool,output:*mut super::class_abi::StateArray)->*mut c_void{
    match receiver(input){Ok(drawable)=>{
        let state=super::borrow_instance(handle(&drawable)).state();
        present.write(state.is_some());if let Some(state)=state{output.write(super::application_class::state_array(state));}
        std::ptr::null_mut()
    },Err(error)=>error.into_owned_handle()}
}
/// Original setState, comparing values before storing this same nullable int[] and virtual call.
/// # Safety
/// Original actual array issuer, serialized field owner and callback/source survive return.
// API: M:android.graphics.drawable.Drawable#setState(int[])
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_state(input:*const Reference,
    state:*const super::class_abi::StateArray,output:*mut bool)->*mut c_void{
    let result=receiver(input).and_then(|drawable|{
        let state=state.as_ref().map(|state|super::application_class::acquire_state(state)).transpose()?;
        super::borrow_instance(handle(&drawable)).set_state(state)
    });
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

/// An APP's freshly constructed state int[] for the original setState overload.
/// # Safety
/// `values` points to the APP's complete state array initializer until return.
// API: M:android.graphics.drawable.Drawable#setState(int[])
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_new_state_array(values: *const u32,
    length: usize, output: *mut super::class_abi::StateArray) -> *mut c_void {
    let result = (|| {
        let mut fields = Vec::new();
        fields.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        fields.extend_from_slice(std::slice::from_raw_parts(values, length));
        output.write(super::application_class::state_array(crate::native_state_set::new_drawable_state(fields)));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The original Drawable and its serialized graphics owner are retained through return.
// API: T:android.graphics.drawable.NinePatchDrawable
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_is_nine_patch(input: *const Reference,
    output: *mut bool) -> *mut c_void {
    let result = receiver(input).map(|drawable| {
        let drawable = super::borrow_instance(handle(&drawable));
        output.write(drawable.is_nine_patch());
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original getConstantState; the same factory fields/code can escape this Drawable.
/// # Safety
/// Same declaring main owner and actual image lease through publication and release return.
// API: M:android.graphics.drawable.Drawable#getConstantState()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_constant_state(input:*const Reference,
    present:*mut bool,output:*mut super::class_abi::ConstantState)->*mut c_void{
    let result=receiver(input).and_then(|drawable|{
        let raw=handle(&drawable);
        let drawable = super::borrow_instance(raw);
        if drawable.is_native_vector() && drawable.application_class().is_none() {
            return Ok(drawable.original_constant_state()?.map(|state| super::class_abi::ConstantState {
                object: unsafe { Reference::from_raw_parts(
                    Arc::into_raw(state.0).cast(),
                    retain_vector_state,
                    release_vector_state,
                ) },
                new_drawable: new_vector_drawable,
            }));
        }
        drawable.declared_constant_state()
    });
    match result{Ok(value)=>{present.write(value.is_some());if let Some(value)=value{output.write(value);}
        std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

// API: M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn retain_vector_state(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<super::DrawableConstantState>());
}

// API: M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn release_vector_state(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<super::DrawableConstantState>()));
}

// API: M:android.graphics.drawable.Drawable.ConstantState#newDrawable(), M:android.graphics.drawable.Drawable.ConstantState#newDrawable(android.content.res.Resources)
unsafe extern "C" fn new_vector_drawable(data: *const c_void,
    resources: *const native_resources_read_abi::ResourcesSdkView, output: *mut super::class_abi::DrawableValue) -> *mut c_void {
    let result = (|| {
        Arc::increment_strong_count(data.cast::<super::DrawableConstantState>());
        let state = Arc::from_raw(data.cast::<super::DrawableConstantState>());
        let resources = resources.as_ref().cloned().map(|view|
            native_system_resources_client::Resources::from_sdk_view(view));
        let density = resources.as_ref().map(|resources| resources.display_metrics()
            .map(|metrics| metrics.density_dpi())).transpose()?;
        // VectorDrawable copies its native tree for independent rendering state.
        let instance = super::DrawableInstance::from_constant_state_with_target_density(state, density)
            .map_err(super::owner_abi::property_failure)?;
        let handle = super::owner_abi::own_instance(instance);
        output.write(super::class_abi::DrawableValue::from_owner(reference(&Arc::new(Mutex::new(handle)))));
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Actual Drawable() base and original declaring-class virtuals. No ColorDrawable,
/// BitmapDrawable or Resources object is constructed as a replacement superclass.
/// # Safety
/// Paired SDK storage and same real declaring image. The allocating Looper owns
/// local fields. Sharing requires actual Send+Sync declaring
/// fields/retention and callbacks valid on their original serialized caller.
// API: C:android.graphics.drawable.Drawable#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_new_declared(
    operations:*const super::class_abi::ClassOperations,
    class_name:*const u16,class_name_length:usize,
    output:*mut super::class_abi::DeclaredObject)->*mut c_void{
    let result=(||{
        let name=if class_name_length==0{&[]}else{std::slice::from_raw_parts(class_name,class_name_length)};
        let class=super::application_class::ApplicationClass::new(operations,false,name)?;
        let instance=super::DrawableInstance::new_declared_base(class).map_err(|error|match error{
            super::DrawableError::Original(error)|super::DrawableError::Parser(error)=>error,
            error=>CallbackFailure::new(error),
        })?;
        let handle = super::owner_abi::own_instance(instance);
        let same = super::owner_abi::retain_instance(&handle);
        let inward = weak_reference(Arc::downgrade(&same));
        drop(same);
        output.write(super::class_abi::DeclaredObject{
            object:super::class_abi::DrawableValue::from_owner(reference(&Arc::new(Mutex::new(handle)))),inward});
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
fn weak_reference(value:Weak<Mutex<super::DrawableInstance>>)->super::class_abi::WeakDrawable{
    unsafe {
        super::class_abi::WeakDrawable::from_owner_parts(
            native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(value)).cast(), retain_weak, release_weak,
            )),
            root_weak,
        )
    }
}
// API: C:android.graphics.drawable.Drawable#<init>()
unsafe extern "C" fn retain_weak(data:*const c_void){Arc::increment_strong_count(data.cast::<Weak<Mutex<super::DrawableInstance>>>());}
// API: C:android.graphics.drawable.Drawable#<init>()
unsafe extern "C" fn release_weak(data:*const c_void){drop(Arc::from_raw(data.cast::<Weak<Mutex<super::DrawableInstance>>>()));}
// API: C:android.graphics.drawable.Drawable#<init>()
unsafe extern "C" fn root_weak(data: *const c_void,
    output: *mut super::class_abi::DrawableValue) -> *mut c_void {
    let Some(value) = (*data.cast::<Weak<Mutex<super::DrawableInstance>>>()).upgrade() else {
        return CallbackFailure::new(ReleasedDrawable).into_owned_handle();
    };
    let handle = Arc::as_ptr(&value).cast();
    if let Some(class) = super::borrow_instance(handle).application_class() {
        if let Err(error) = class.ensure_current_owner() {
            return error.into_owned_handle();
        }
    }
    let original = super::owner_abi::sdk_reference_for_instance(handle);
    output.write(super::class_abi::DrawableValue::from_owner(original));
    std::ptr::null_mut()
}

/// Original getAlpha virtual, with the same actual base/declaring fields.
/// # Safety
/// Same serialized Drawable and writable output.
// API: M:android.graphics.drawable.Drawable#getAlpha()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_alpha(input:*const Reference,output:*mut i32)->*mut c_void{
    let result=receiver(input).and_then(|drawable|{
        let raw=handle(&drawable);let instance=super::borrow_instance(raw);
        instance.alpha_virtual()
    });
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

/// Original Drawable.isVisible final base-field read.
/// # Safety
/// Same retained original Drawable and writable output.
// API: M:android.graphics.drawable.Drawable#isVisible()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_is_visible(input:*const Reference,output:*mut bool)->*mut c_void{
    match receiver(input){Ok(drawable)=>{output.write(super::borrow_instance(handle(&drawable)).is_visible());
        std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original getBounds scalar projection from the same live Rect, not another bounds owner.
/// # Safety
/// Same retained Drawable and four writable integers.
// API: M:android.graphics.drawable.Drawable#getBounds()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_bounds(input:*const Reference,output:*mut i32)->*mut c_void{
    let result=receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).bounds());
    match result{Ok(bounds)=>{std::ptr::copy_nonoverlapping(
        [bounds.left,bounds.top,bounds.right,bounds.bottom].as_ptr(),output,4);std::ptr::null_mut()},
        Err(error)=>error.into_owned_handle()}
}
/// Original invalidateSelf weak callback promotion, after releasing field guards.
/// # Safety
/// Same retained original Drawable and actual callback/source through return.
// API: M:android.graphics.drawable.Drawable#invalidateSelf()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_invalidate_self(input:*const Reference)->*mut c_void{
    receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).invalidate_self())
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Drawable.setAlpha virtual call on the same actual instance.
/// # Safety
/// Same serialized Drawable/weak callback owner remains live through return.
// API: M:android.graphics.drawable.Drawable#setAlpha(int)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_alpha(reference:*const Reference,alpha:i32)->*mut c_void{
    receiver(reference).and_then(|drawable|super::borrow_instance(handle(&drawable)).set_alpha(alpha))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Drawable.setDither on this same retained receiver.
/// # Safety
/// Actual main/graphics owner and weak callback targets survive release return.
// API: M:android.graphics.drawable.Drawable#setDither(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_dither(reference:*const Reference,dither:bool)->*mut c_void{
    receiver(reference).and_then(|drawable|super::borrow_instance(handle(&drawable)).set_dither(dither))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original ColorDrawable() superclass with only the actual declaring overrides.
/// # Safety
/// The same class fields survive invocation and
/// release RETURN on their declared original graphics owner.
// API: C:android.graphics.drawable.ColorDrawable#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_color_drawable_sdk_new_declared(
    operations:*const super::class_abi::ClassOperations,
    class_name:*const u16,class_name_length:usize,
    output:*mut super::class_abi::DeclaredObject)->*mut c_void{
    let result=(||{
        let name=if class_name_length==0{&[]}else{std::slice::from_raw_parts(class_name,class_name_length)};
        // This concrete superclass implements Drawable's abstract methods.
        let class=super::application_class::ApplicationClass::new(operations,
            true,name)?;
        let instance=super::DrawableInstance::new_declared_color(class)
            .map_err(super::owner_abi::property_failure)?;
        let handle = super::owner_abi::own_instance(instance);
        let same = super::owner_abi::retain_instance(&handle);
        let inward = weak_reference(Arc::downgrade(&same));
        let object = Arc::new(Mutex::new(handle));
        output.write(super::class_abi::DeclaredObject{object:super::class_abi::DrawableValue::from_owner(reference(&object)),inward});
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Actual ColorDrawable(int), original Paint and original shared Drawable owner.
/// # Safety
/// Output is uninitialized writable storage; invoke on the original graphics owner.
// API: C:android.graphics.drawable.ColorDrawable#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_color_drawable_sdk_new(color: u32, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    match super::new_color_instance(color) {
        Ok(value) => { output.write(native_drawable_client::class_abi::DrawableValue::from_owner(reference(&Arc::new(Mutex::new(value))))); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Same class metadata plus ColorDrawable.getColor's real mUseColor result.
/// # Safety
/// Original same-owner Drawable and output storage remain live synchronously.
// API: M:android.graphics.drawable.ColorDrawable#getColor()
#[no_mangle]
pub unsafe extern "C" fn native_color_drawable_sdk_get_color(reference: *const Reference,
    present: *mut bool, output: *mut u32) -> *mut c_void {
    let result = receiver(reference).map(|drawable|
        super::borrow_instance(handle(&drawable)).color_drawable_color());
    match result {
        Ok(value) => { present.write(value.is_some()); if let Some(value) = value { output.write(value); }
            std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Actual Drawable.setBounds over its original live children and weak callbacks.
/// # Safety
/// Same actual Drawable main/graphics owner and retained object.
// API: M:android.graphics.drawable.Drawable#setBounds(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_bounds(reference: *const Reference,
    left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void {
    receiver(reference).and_then(|drawable| super::borrow_instance(handle(&drawable)).set_bounds(
        super::Rect { left, top, right, bottom })).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Actual Drawable.draw into the original raster/RecordingCanvas argument.
/// # Safety
/// Both pointers borrow the original issued API objects through return.
// API: M:android.graphics.drawable.Drawable#draw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_draw(reference: *const Reference,
    canvas: *const Reference) -> *mut c_void {
    let result = (|| {
        let drawable = receiver(reference)?;
        let canvas = canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        super::borrow_instance(handle(&drawable)).draw(&canvas.borrowed())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

#[derive(Debug)]
struct InvalidDrawableReceiver;
/// Original Drawable.isAutoMirrored on the actual resident drawable state.
/// # Safety
/// Same serialized Drawable and writable result through RETURN.
// API: M:android.graphics.drawable.Drawable#isAutoMirrored()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_is_auto_mirrored(input: *const Reference,
    output: *mut bool) -> *mut c_void {
    match receiver(input) {
        Ok(drawable) => {
            output.write(super::borrow_instance(handle(&drawable)).is_auto_mirrored());
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

/// Original Drawable.getOpacity on the actual declaring-class receiver.
/// # Safety
/// Same live serialized Drawable and writable scalar result.
// API: M:android.graphics.drawable.Drawable#getOpacity()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_opacity(input:*const Reference,output:*mut i32)->*mut c_void{
    match receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).opacity()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// Original Drawable.getIntrinsicWidth on the actual declaring-class receiver.
/// # Safety
/// Same live serialized Drawable and writable scalar result.
// API: M:android.graphics.drawable.Drawable#getIntrinsicWidth()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_intrinsic_width(input:*const Reference,output:*mut i32)->*mut c_void{
    match receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).intrinsic_width()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// Original Drawable.getIntrinsicHeight on the actual declaring-class receiver.
/// # Safety
/// Same live serialized Drawable and writable scalar result.
// API: M:android.graphics.drawable.Drawable#getIntrinsicHeight()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_intrinsic_height(input:*const Reference,output:*mut i32)->*mut c_void{
    match receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).intrinsic_height()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// Original Drawable.getMinimumWidth on the actual declaring-class receiver.
/// # Safety
/// Same live serialized Drawable and writable scalar result.
// API: M:android.graphics.drawable.Drawable#getMinimumWidth()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_minimum_width(input:*const Reference,output:*mut i32)->*mut c_void{
    match receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).minimum_width()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// Original Drawable.getMinimumHeight on the actual declaring-class receiver.
/// # Safety
/// Same live serialized Drawable and writable scalar result.
// API: M:android.graphics.drawable.Drawable#getMinimumHeight()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_get_minimum_height(input:*const Reference,output:*mut i32)->*mut c_void{
    match receiver(input).and_then(|drawable|super::borrow_instance(handle(&drawable)).minimum_height()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
#[derive(Debug)]
struct ReleasedDrawable;
impl std::fmt::Display for ReleasedDrawable{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("the original declaring Drawable lost its actual outward root")
    }
}
impl std::error::Error for ReleasedDrawable{}
impl std::fmt::Display for InvalidDrawableReceiver {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Drawable SDK receiver is not the original shared Drawable allocation")
    }
}
impl std::error::Error for InvalidDrawableReceiver {}

/// Original `instanceof LayerDrawable` (kind 1) or `instanceof Animatable` (kind 2) on
/// this same object's actual class. APP-declared Drawable classes cannot extend
/// LayerDrawable here; their Animatable declaration is not represented and is unpaired.
/// # Safety
/// Same original Drawable/output on its serialized owner through return.
// API: T:android.graphics.drawable.LayerDrawable, T:android.graphics.drawable.Animatable, T:android.graphics.drawable.TransitionDrawable
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_instance_of(source: *const Reference, kind: u32,
    output: *mut bool) -> *mut c_void {
    let result = (|| {
        let drawable = receiver(source)?;
        let original = super::borrow_instance(handle(&drawable));
        let value = match kind {
            1 => matches!(original.builtin_class_name(), Some("android.graphics.drawable.LayerDrawable"
                | "android.graphics.drawable.RippleDrawable" | "android.graphics.drawable.TransitionDrawable")),
            2 => {
                if original.application_class().is_some() {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "APP-declared Drawable Animatable membership is not paired")));
                }
                original.is_animatable()?
            }
            3 => original.is_transition_drawable(),
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        output.write(value);
        Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original LayerDrawable.getNumberOfLayers on this same object.
/// # Safety
/// Same original LayerDrawable/output through return.
// API: M:android.graphics.drawable.LayerDrawable#getNumberOfLayers()
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_layer_count(source: *const Reference, output: *mut i32) -> *mut c_void {
    let result = (|| {
        let drawable = receiver(source)?;
        let count = super::borrow_instance(handle(&drawable)).layer_count()?;
        output.write(count as i32);
        Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original LayerDrawable.getDrawable(index): the same nullable child object.
/// # Safety
/// Same original LayerDrawable/outputs through return.
// API: M:android.graphics.drawable.LayerDrawable#getDrawable(int)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_layer_drawable(source: *const Reference, index: i32,
    present: *mut bool, output: *mut crate::native_graphics_drawable::class_abi::DrawableValue) -> *mut c_void {
    let result = (|| {
        let drawable = receiver(source)?;
        let index = usize::try_from(index).map_err(|_| native_throwable_sdk::index_out_of_bounds_failure())?;
        let child = super::borrow_instance(handle(&drawable)).layer_child(index)?;
        present.write(child.is_some());
        if let Some(child) = child { output.write(crate::native_graphics_drawable::class_abi::DrawableValue::from_owner(child.sdk_reference())); }
        Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
