// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless Drawable/ColorDrawable public SDK; no engine/state is linked into APPs.
use native_application_abi::{Reference, SharedReference};
use native_graphics_color_filter_client::ColorFilter;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// Declaring-class SDK operations for the original Drawable API.
#[path="class_abi.rs"]
pub mod class_abi;
mod declaration;
pub use declaration::{ConstantStateDeclaration, DrawableCallbacks, DrawableClass, DrawableDeclaration, DrawableOverrides};
#[path="shape_constructor_client.rs"] mod shape_constructor;
pub use shape_constructor::RoundRectShape;
#[path="tint_list_client.rs"] mod tint_list;
#[path="layer_constructor_client.rs"] mod layer_constructor;
#[path="transition_client.rs"] mod transition;
pub use transition::TransitionDrawable;
extern "C" {
    fn native_color_drawable_sdk_new(color: u32, output: *mut class_abi::DrawableValue) -> *mut c_void;
    fn native_color_drawable_sdk_get_color(drawable: *const Reference,
        present: *mut bool, output: *mut u32) -> *mut c_void;
    fn native_drawable_sdk_set_bounds(drawable: *const Reference, left: i32, top: i32,
        right: i32, bottom: i32) -> *mut c_void;
    fn native_drawable_sdk_draw(drawable: *const Reference, canvas: *const Reference) -> *mut c_void;
}
/// Ordinary original Drawable reference, independent from its former View's lifetime.
#[derive(Clone)]
pub struct Drawable(SharedReference,Option<DrawableWeak>);
#[path = "tint_client.rs"]
mod tint_client;
/// Constructor-issued inward self relation. It never replaces a real outward API root.
#[derive(Clone)]
pub struct DrawableWeak(class_abi::WeakDrawable);
impl DrawableWeak{
    /// Acquires the same live Drawable after the original owner checks its thread.
    pub fn rooted(&self) -> Result<Drawable, CallbackFailure> {
        Ok(Drawable(self.0.rooted()?.0, Some(self.clone())))
    }
}
/// Original ConstantState API result; its actual declaring fields and code stay resident.
#[derive(Clone)]
pub struct ConstantState(class_abi::ConstantState);
impl ConstantState{
    /// Original newDrawable(Resources), preserving nullable Resources and actual same state.
    pub fn new_drawable(&self,resources:Option<&native_resources_read_abi::ResourcesSdkView>)
        ->Result<Drawable,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        unsafe {
            check((self.0.new_drawable)(self.0.object.as_ptr(),
                resources.map_or(std::ptr::null(),|value|value),output.as_mut_ptr()))?;
            Ok(Drawable::from_value(output.assume_init()))
        }
    }
}
/// A retained original int[], not a copied Vec used as another state owner.
#[derive(Clone)]
pub struct StateArray(class_abi::StateArray);
impl StateArray{
    /// Materializes the original caller's fresh int[] for Drawable.setState.
    pub fn new(values: &[u32]) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_drawable_sdk_new_state_array(values: *const u32, length: usize,
                output: *mut class_abi::StateArray) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            check(native_drawable_sdk_new_state_array(values.as_ptr(), values.len(), output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Retains the original owner-issued array received by this callback.
    pub fn from_borrowed(value: &class_abi::StateArray) -> Self { Self(value.clone()) }
    /// Original array length.
    pub fn len(&self)->Result<usize,CallbackFailure>{unsafe{
        let mut value=0;check((self.0.length)(self.0.object.as_ptr(),&mut value))?;Ok(value)
    }}
    /// Whether the original array length is zero.
    pub fn is_empty(&self)->Result<bool,CallbackFailure>{self.len().map(|length|length==0)}
    /// Original indexed read from the same live array.
    pub fn get(&self,index:i32)->Result<i32,CallbackFailure>{unsafe{
        let mut value=0;check((self.0.get)(self.0.object.as_ptr(),index,&mut value))?;Ok(value)
    }}
    /// Original indexed assignment; later getState observes the same array mutation.
    pub fn set(&self,index:i32,value:i32)->Result<(),CallbackFailure>{unsafe{
        check((self.0.set)(self.0.object.as_ptr(),index,value))
    }}
}
impl Drawable {
    /// Same original drawable auto-mirroring setting.
    pub fn is_auto_mirrored(&self) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_drawable_sdk_is_auto_mirrored(input: *const Reference, output: *mut bool) -> *mut c_void;
        }
        unsafe {
            let mut output = false;
            check(native_drawable_sdk_is_auto_mirrored(self.0.as_reference(), &mut output))?;
            Ok(output)
        }
    }

    /// Original BitmapDrawable(Resources,Bitmap), retaining the same nullable
    /// Bitmap rather than decoding it or interpreting its nine-patch chunk.
    pub fn new_bitmap(resources:Option<&native_resources_read_abi::ResourcesSdkView>,
        bitmap:Option<&native_bitmap_client::Bitmap>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_bitmap_drawable_sdk_new(resources:*const native_resources_read_abi::ResourcesSdkView,
            bitmap:*const Reference,output:*mut class_abi::DrawableValue)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        unsafe {
            check(native_bitmap_drawable_sdk_new(resources.map_or(std::ptr::null(),|value|value),
                bitmap.map_or(std::ptr::null(),|value|value.as_reference()),output.as_mut_ptr()))?;
            Ok(Self::from_value(output.assume_init()))
        }
    }
    /// Original setVisible, including its actual weak callback and restart flag.
    pub fn set_visible(&self,visible:bool,restart:bool)->Result<bool,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_set_visible(input:*const Reference,visible:bool,restart:bool,
            output:*mut bool)->*mut c_void;}
        unsafe {
            let mut output=false;check(native_drawable_sdk_set_visible(self.0.as_reference(),visible,restart,&mut output))?;Ok(output)
        }
    }
    /// Original getPadding writes this caller's reusable rectangle fields.
    pub fn padding(&self,padding:&mut [i32;4])->Result<bool,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_padding(input:*const Reference,padding:*mut i32,
            output:*mut bool)->*mut c_void;}
        unsafe {
            let mut output=false;check(native_drawable_sdk_get_padding(self.0.as_reference(),padding.as_mut_ptr(),&mut output))?;Ok(output)
        }
    }
    /// Original nullable three-child AdaptiveIconDrawable constructor.
    pub fn new_adaptive(background:Option<&Self>,foreground:Option<&Self>,monochrome:Option<&Self>)
        ->Result<Self,CallbackFailure>{
        extern "C"{fn native_adaptive_icon_sdk_new(background:*const Reference,foreground:*const Reference,
            monochrome:*const Reference,output:*mut class_abi::DrawableValue)->*mut c_void;}
        unsafe {
            let argument=|value:Option<&Self>|value.map_or(std::ptr::null(),|value|value.as_reference());
            let mut output=MaybeUninit::uninit();
            check(native_adaptive_icon_sdk_new(argument(background),argument(foreground),argument(monochrome),output.as_mut_ptr()))?;
            Ok(Self::from_value(output.assume_init()))
        }
    }
    /// Same nullable original background; it is never a rendered replacement.
    pub fn adaptive_background(&self)->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_adaptive_icon_sdk_background(source:*const Reference,present:*mut bool,
            output:*mut class_abi::DrawableValue)->*mut c_void;}
        unsafe {
            self.read_adaptive_layer(native_adaptive_icon_sdk_background)
        }
    }
    /// Same original foreground class, suitable for the real APP checkcast.
    pub fn adaptive_foreground(&self)->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_adaptive_icon_sdk_foreground(source:*const Reference,present:*mut bool,
            output:*mut class_abi::DrawableValue)->*mut c_void;}
        unsafe {
            self.read_adaptive_layer(native_adaptive_icon_sdk_foreground)
        }
    }
    /// Same nullable monochrome field, without copying pixels or mask.
    pub fn adaptive_monochrome(&self)->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_adaptive_icon_sdk_monochrome(source:*const Reference,present:*mut bool,
            output:*mut class_abi::DrawableValue)->*mut c_void;}
        unsafe {
            self.read_adaptive_layer(native_adaptive_icon_sdk_monochrome)
        }
    }
    unsafe fn read_adaptive_layer(&self,method:unsafe extern "C" fn(*const Reference,*mut bool,*mut class_abi::DrawableValue)->*mut c_void)
        ->Result<Option<Self>,CallbackFailure>{
        let mut present=false;let mut output=MaybeUninit::uninit();check(method(self.0.as_reference(),&mut present,output.as_mut_ptr()))?;
        Ok(if present{Some(Self::from_value(output.assume_init()))}else{None})
    }
    /// Original getIconMask returns its same mutable Path field.
    pub fn adaptive_mask(&self)->Result<native_graphics_path_sdk::Path,CallbackFailure>{
        extern "C"{fn native_adaptive_icon_sdk_mask(source:*const Reference,output:*mut Reference)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();check(native_adaptive_icon_sdk_mask(self.0.as_reference(),output.as_mut_ptr()))?;
            Ok(native_graphics_path_sdk::Path::from_owned_reference(output.assume_init()))
        }
    }
    unsafe fn metadata(&self)->Result<&class_abi::ObjectMetadata,CallbackFailure>{
        let metadata=&*self.0.as_ptr().cast::<class_abi::ObjectMetadata>();
        if metadata.version!=3||metadata.struct_size!=std::mem::size_of::<class_abi::ObjectMetadata>()as u32{
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Drawable API object descriptor is from another SDK cohort")));
        }
        Ok(metadata)
    }
    /// Original instanceof on this same returned Drawable class, without
    /// calling another Android method or interpreting private Frame storage.
    pub fn is_adaptive(&self)->Result<bool,CallbackFailure>{
        unsafe {
            Ok(self.metadata()?.adaptive)
        }
    }
    /// Original `instanceof LayerDrawable` on this same object.
    pub fn is_layer_drawable(&self)->Result<bool,CallbackFailure>{
        unsafe {
            self.instance_of(1)
        }
    }
    /// Original `instanceof Animatable` on this same object.
    pub fn is_animatable(&self)->Result<bool,CallbackFailure>{
        unsafe {
            self.instance_of(2)
        }
    }
    unsafe fn instance_of(&self,kind:u32)->Result<bool,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_instance_of(source:*const Reference,kind:u32,output:*mut bool)->*mut c_void;}
        let mut output=false;
        let failure=native_drawable_sdk_instance_of(self.0.as_reference(),kind,&mut output);
        if failure.is_null(){Ok(output)}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Original LayerDrawable.getNumberOfLayers.
    pub fn layer_count(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_layer_count(source:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut output=0;
            let failure=native_drawable_sdk_layer_count(self.0.as_reference(),&mut output);
            if failure.is_null(){Ok(output)}else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }
    /// Original LayerDrawable.getDrawable(index).
    pub fn layer_drawable(&self,index:i32)->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_layer_drawable(source:*const Reference,index:i32,
            present:*mut bool,output:*mut class_abi::DrawableValue)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            let failure=native_drawable_sdk_layer_drawable(self.0.as_reference(),index,&mut present,output.as_mut_ptr());
            if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
            Ok(present.then(||Self::from_value(output.assume_init())))
        }
    }
    /// The original runtime class name published by this Drawable's constructor.
    pub fn class_name(&self) -> Result<&[u16], CallbackFailure> {
        unsafe {
            let metadata = self.metadata()?;
            if metadata.class_name_length == 0 { return Ok(&[]); }
            Ok(std::slice::from_raw_parts(metadata.class_name, metadata.class_name_length))
        }
    }
    /// Same original object identity from its issuing API result, independently
    /// of how many outward SDK references have been acquired for that object.
    pub fn is_same_instance(&self,other:&Self)->Result<bool,CallbackFailure>{
        unsafe {
            Ok(self.metadata()?.identity==other.metadata()?.identity)
        }
    }
    fn declaring_instance(&self, expected: &str, identity: usize)
        -> Result<Option<Reference>, CallbackFailure> {
        unsafe {
            let metadata = self.metadata()?;
            let actual = if metadata.class_name_length == 0 { &[] } else {
                std::slice::from_raw_parts(metadata.class_name, metadata.class_name_length)
            };
            if actual.is_empty() {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "this Drawable class metadata is not paired",
                )));
            }
            if !actual.iter().copied().eq(expected.encode_utf16()) {
                let mut message = actual.to_vec();
                message.extend(" cannot be cast to ".encode_utf16());
                message.extend(expected.encode_utf16());
                return Err(native_throwable_sdk::class_cast_message(Some(&message)));
            }
            if metadata.sdk_class_identity != identity {
                return Ok(None);
            }
            let Some(project) = metadata.declaring_class else { return Ok(None); };
            let mut output = MaybeUninit::uninit();
            check(project(self.0.as_ptr(), output.as_mut_ptr()))?;
            Ok(Some(output.assume_init()))
        }
    }
    /// Actual BitmapDrawable class projection and same original Bitmap field.
    pub fn bitmap_drawable_bitmap(&self)->Result<Option<native_bitmap_client::Bitmap>,CallbackFailure>{
        extern "C"{fn native_bitmap_drawable_sdk_bitmap(source:*const Reference,present:*mut bool,
            output:*mut Reference)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_bitmap_drawable_sdk_bitmap(self.0.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(native_bitmap_client::Bitmap::from_owned_reference(output.assume_init()))}else{None})
        }
    }
    /// Original DisplayMetrics overload reads this same metrics object's field,
    /// then delegates to the original int-overload owner, not another cache.
    pub fn set_target_density(&self,metrics:&native_display_metrics_object_client::DisplayMetrics)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_bitmap_drawable_sdk_target_density(source:*const Reference,density:i32)->*mut c_void;}
        unsafe {
            check(native_bitmap_drawable_sdk_target_density(self.0.as_reference(),metrics.density_dpi()))
        }
    }
    /// Original same-object mutate for the selected concrete superclass.
    pub fn mutate(&self)->Result<Self,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_mutate(source:*const Reference,output:*mut Reference)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();check(native_drawable_sdk_mutate(self.0.as_reference(),output.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(output.assume_init()), self.1.clone()))
        }
    }
    /// Original ColorDrawable.setColor on this same actual subclass object.
    pub fn set_color(&self,color:u32)->Result<(),CallbackFailure>{
        extern "C"{fn native_color_drawable_sdk_set_color(source:*const Reference,color:u32)->*mut c_void;}
        unsafe {
            check(native_color_drawable_sdk_set_color(self.0.as_reference(),color))
        }
    }
    /// Original ColorDrawable() superclass plus actual declaring overrides.
    /// # Safety
    /// The SDK declaration pairs the fields with their original owner policy.
    pub(crate) unsafe fn new_declared_color(operations:&class_abi::ClassOperations,
        class_name:&[u16])->Result<Self,CallbackFailure>{
        extern "C"{fn native_color_drawable_sdk_new_declared(
            operations:*const class_abi::ClassOperations,
            class_name:*const u16,class_name_length:usize,
            output:*mut class_abi::DeclaredObject)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_color_drawable_sdk_new_declared(operations,class_name.as_ptr(),
            class_name.len(),output.as_mut_ptr()))?;
        let output=output.assume_init();Ok(Self(output.object.0,Some(DrawableWeak(output.inward))))
    }
    /// Original DrawableWrapper(Drawable) superclass plus actual declaring facet.
    /// # Safety
    /// The SDK supplies the original nullable child and paired declaring fields.
    pub(crate) unsafe fn new_declared_wrapper(child:Option<&Drawable>,operations:&class_abi::ClassOperations,
        class_name:&[u16])->Result<Self,CallbackFailure>{
        extern "C"{fn native_drawable_wrapper_sdk_new(child:*const Reference,
            operations:*const class_abi::ClassOperations,
            class_name:*const u16,class_name_length:usize,
            output:*mut class_abi::DeclaredObject)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_drawable_wrapper_sdk_new(child.map_or(std::ptr::null(),|child|child.as_reference()),
            operations,class_name.as_ptr(),class_name.len(),output.as_mut_ptr()))?;
        let output=output.assume_init();Ok(Self(output.object.0,Some(DrawableWeak(output.inward))))
    }
    /// Original nullable same-child field, without constructing a replacement.
    pub fn wrapped_drawable(&self)->Result<Option<Self>,CallbackFailure>{
        extern "C"{fn native_drawable_wrapper_sdk_get_drawable(wrapper:*const Reference,
            present:*mut bool,output:*mut class_abi::DrawableValue)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_drawable_wrapper_sdk_get_drawable(self.0.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(Self::from_value(output.assume_init()))}else{None})
        }
    }
    /// Original setter retains the same child and releases the replaced one.
    pub fn set_wrapped_drawable(&self,child:Option<&Self>)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_wrapper_sdk_set_drawable(wrapper:*const Reference,child:*const Reference)->*mut c_void;}
        unsafe {
            check(native_drawable_wrapper_sdk_set_drawable(self.0.as_reference(),child.map_or(std::ptr::null(),|child|child.as_reference())))
        }
    }
    /// Original FixedScaleDrawable super.draw, not a recursive virtual draw.
    pub fn draw_wrapper_super(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_wrapper_sdk_draw(wrapper:*const Reference,canvas:*const Reference)->*mut c_void;}
        unsafe {
            check(native_drawable_wrapper_sdk_draw(self.0.as_reference(),canvas.as_reference()))
        }
    }
    /// Original nullable ColorFilter setter on the same declaring object.
    pub fn set_color_filter(&self,value:Option<&ColorFilter>)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_sdk_set_color_filter(input:*const Reference,value:*const SharedReference)->*mut c_void;}
        let value = value.map_or(std::ptr::null(), |filter| filter.as_shared_reference());
        unsafe { check(native_drawable_sdk_set_color_filter(self.0.as_reference(), value)) }
    }
    /// Original optional declaring filtering override.
    /// # Safety
    /// Same serialized drawing owner.
    pub unsafe fn set_filter_bitmap(&self,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_sdk_set_filter_bitmap(input:*const Reference,value:bool)->*mut c_void;}
        check(native_drawable_sdk_set_filter_bitmap(self.0.as_reference(),value))
    }
    /// Original isStateful virtual.
    pub fn is_stateful(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_is_stateful(input:*const Reference,output:*mut bool)->*mut c_void;}
        unsafe {
            let mut value=false;check(native_drawable_sdk_is_stateful(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original nullable same int[] field.
    pub fn state(&self)->Result<Option<StateArray>,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_state(input:*const Reference,present:*mut bool,
            output:*mut class_abi::StateArray)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_drawable_sdk_get_state(self.0.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(StateArray(output.assume_init()))}else{None})
        }
    }
    /// Original setState retains this same nullable array before onStateChange.
    /// # Safety
    /// Same graphics serialization and original array/class lifetime through return.
    pub unsafe fn set_state(&self,value:Option<&StateArray>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_set_state(input:*const Reference,state:*const class_abi::StateArray,
            output:*mut bool)->*mut c_void;}
        let mut output=false;check(native_drawable_sdk_set_state(self.0.as_reference(),
            value.map_or(std::ptr::null(),|value|&value.0),&mut output))?;Ok(output)
    }
    /// Same actual ConstantState and resident original newDrawable dispatcher.
    pub fn constant_state(&self)->Result<Option<ConstantState>,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_constant_state(input:*const Reference,present:*mut bool,
            output:*mut class_abi::ConstantState)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_drawable_sdk_get_constant_state(self.0.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(ConstantState(output.assume_init()))}else{None})
        }
    }
    /// Original Drawable.getOpacity virtual.
    pub fn opacity(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_opacity(input:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_drawable_sdk_get_opacity(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original Drawable.getIntrinsicWidth virtual.
    pub fn intrinsic_width(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_intrinsic_width(input:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_drawable_sdk_get_intrinsic_width(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original NinePatchDrawable class check on this actual Drawable.
    pub fn is_nine_patch(&self) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_drawable_sdk_is_nine_patch(input: *const Reference, output: *mut bool) -> *mut c_void;
        }
        unsafe {
            let mut output = false;
            check(native_drawable_sdk_is_nine_patch(self.0.as_reference(), &mut output))?;
            Ok(output)
        }
    }
    /// Original Drawable.getIntrinsicHeight virtual.
    pub fn intrinsic_height(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_intrinsic_height(input:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_drawable_sdk_get_intrinsic_height(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original Drawable.getMinimumWidth virtual.
    pub fn minimum_width(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_minimum_width(input:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_drawable_sdk_get_minimum_width(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original Drawable.getMinimumHeight virtual.
    pub fn minimum_height(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_minimum_height(input:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_drawable_sdk_get_minimum_height(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original Drawable superclass constructor plus this actual declaring class.
    /// # Safety
    /// The SDK binds local fields to the current Looper. Shared fields permit
    /// concurrent ownership operations. The declaring image remains resident.
    pub(crate) unsafe fn new_declared(operations:&class_abi::ClassOperations,class_name:&[u16])
        ->Result<Self,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_new_declared(operations:*const class_abi::ClassOperations,
            class_name:*const u16,class_name_length:usize,
            output:*mut class_abi::DeclaredObject)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_drawable_sdk_new_declared(operations,class_name.as_ptr(),class_name.len(),output.as_mut_ptr()))?;
        let result=output.assume_init();Ok(Self(result.object.0,Some(DrawableWeak(result.inward))))
    }
    /// Constructor's exact same-allocation inward metadata for the implicit self edge.
    /// This never weakens an independently held Drawable reference.
    pub fn weak_binding(&self)->Result<DrawableWeak,CallbackFailure>{
        self.1.clone().ok_or_else(||CallbackFailure::new(MissingDeclaringBinding))
    }
    /// Original getBounds coordinates, copied at the actual caller's read point.
    pub fn bounds(&self)->Result<[i32;4],CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_bounds(value:*const Reference,output:*mut i32)->*mut c_void;}
        let mut value=[0;4];
        unsafe { check(native_drawable_sdk_get_bounds(self.0.as_reference(),value.as_mut_ptr())) }?;
        Ok(value)
    }
    /// Original invalidateSelf weak callback on that same Drawable.
    pub fn invalidate_self(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_sdk_invalidate_self(value:*const Reference)->*mut c_void;}
        unsafe { check(native_drawable_sdk_invalidate_self(self.0.as_reference())) }
    }
    /// Original getAlpha virtual.
    pub fn alpha(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_get_alpha(value:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_drawable_sdk_get_alpha(self.0.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original nonvirtual visible field read.
    pub fn is_visible(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_drawable_sdk_is_visible(value:*const Reference,output:*mut bool)->*mut c_void;}
        let mut value=false;
        unsafe { check(native_drawable_sdk_is_visible(self.0.as_reference(),&mut value)) }?;
        Ok(value)
    }
    /// Original setAlpha on this same Drawable subtype.
    /// # Safety
    /// Same graphics/main owner through field mutation, callbacks and return.
    pub unsafe fn set_alpha(&self,alpha:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_sdk_set_alpha(reference:*const Reference,alpha:i32)->*mut c_void;}
        check(native_drawable_sdk_set_alpha(self.0.as_reference(),alpha))
    }
    /// Original setDither on the original actual Drawable class.
    /// # Safety
    /// Original receiver, graphics serialization and weak callback lifetimes.
    pub unsafe fn set_dither(&self,dither:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_drawable_sdk_set_dither(reference:*const Reference,dither:bool)->*mut c_void;}
        check(native_drawable_sdk_set_dither(self.0.as_reference(),dither))
    }
    /// Adopts the same Drawable result issued by the original Framework owner.
    pub fn from_value(value: class_abi::DrawableValue) -> Self { Self(value.0, None) }

    /// Retains the original Drawable supplied by its owner for this callback.
    pub fn from_callback(value: &class_abi::DrawableValue) -> Self {
        Self::from_value(value.clone())
    }
    /// Retains this Drawable for an original API result.
    pub fn to_value(&self) -> class_abi::DrawableValue { class_abi::DrawableValue(self.0.clone()) }

    /// Borrow this same original API object; no private owner layout is exposed.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Actual class projection followed by ColorDrawable.getColor on that real subclass.
    pub fn color_drawable_color(&self) -> Result<Option<u32>, CallbackFailure> {
        unsafe {
            let mut present = false;
            let mut output = MaybeUninit::uninit();
            check(native_color_drawable_sdk_get_color(self.0.as_reference(), &mut present, output.as_mut_ptr()))?;
            Ok(if present { Some(output.assume_init()) } else { None })
        }
    }
    /// Original setBounds with weak callback ordering maintained by the resident owner.
    pub fn set_bounds(&self, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        unsafe { check(native_drawable_sdk_set_bounds(self.0.as_reference(), bounds[0], bounds[1], bounds[2], bounds[3])) }
    }
    /// Draws this Drawable on the active Canvas with the original class dispatch.
    pub fn draw(&self, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
        unsafe { check(native_drawable_sdk_draw(self.0.as_reference(), canvas.as_reference())) }
    }
}
#[derive(Debug)]
struct MissingDeclaringBinding;
impl std::fmt::Display for MissingDeclaringBinding{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Drawable was not issued by its original declaring superclass constructor")
    }
}
impl std::error::Error for MissingDeclaringBinding{}
/// Original ColorDrawable constructor, returning its ordinary Drawable allocation.
pub fn color_drawable(color: u32) -> Result<Drawable, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    unsafe { check(native_color_drawable_sdk_new(color, output.as_mut_ptr()))?;
        Ok(Drawable::from_value(output.assume_init())) }
}
unsafe fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}
