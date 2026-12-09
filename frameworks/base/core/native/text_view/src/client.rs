// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original TextView SDK. The declared class still uses the SAME
//! View allocation, constructor Context, Paint, Drawable fields and text layouts.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
#[path="drop_target_client.rs"]mod drop_target;
mod listener_abi;
mod listener_client;
pub use listener_client::{EditorAction, EditorActionListener, TextWatchAction, TextWatcher};
use native_view_client::{View, ViewResult, ViewObjectResult, ViewDeclaration, ConstructorContext};
use native_view_client::View as ListenerView;
pub use native_view_client::DrawableState;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void,mem::MaybeUninit};
#[path="text_string_abi.rs"]mod text_string_abi;
/// SAME immutable String API result, independently retained after TextView changes.
#[derive(Clone)]pub struct TextString(text_string_abi::TextString);
impl TextString{
    /// Borrow original UTF16 contents while this actual String reference is live.
    pub fn as_units(&self)->&[u16]{unsafe{if self.0.length==0{&[]}else{std::slice::from_raw_parts(self.0.data,self.0.length)}}}
}

extern "C"{
    fn native_text_view_sdk_new(context:*const ConstructorContext,attrs:*const XmlParserSdkView,style:i32,
        name:*const u16,length:usize,declaration:*const ViewDeclaration,
        output:*mut ViewObjectResult)->*mut c_void;
    fn native_text_view_sdk_super_on_measure(view:*const Reference,w:i32,h:i32)->*mut c_void;
    fn native_text_view_sdk_super_on_draw(view:*const Reference,canvas:*const Reference)->*mut c_void;
    fn native_text_view_sdk_super_create_drawable_state(view:*const Reference,extra:i32,
        present:*mut bool,output:*mut Reference)->*mut c_void;
    fn native_text_view_sdk_set_compound_drawables(view:*const Reference,left:*const Reference,top:*const Reference,
        right:*const Reference,bottom:*const Reference)->*mut c_void;
    fn native_text_view_sdk_set_compound_drawables_relative(view:*const Reference,start:*const Reference,top:*const Reference,
        end:*const Reference,bottom:*const Reference)->*mut c_void;
    fn native_text_view_sdk_set_compound_padding(view:*const Reference,value:i32)->*mut c_void;
    fn native_text_view_sdk_set_text_size(view:*const Reference,unit:i32,value:f32)->*mut c_void;
    fn native_text_view_sdk_set_text_appearance(view:*const Reference,resource:i32)->*mut c_void;
    fn native_text_view_sdk_set_plain_text(view:*const Reference,text:*const u16,length:usize,present:bool)->*mut c_void;
    fn native_text_view_sdk_super_set_text_color(view:*const Reference,color:u32)->*mut c_void;
    fn native_text_view_sdk_super_set_text_color_list(view:*const Reference,color:*const c_void)->*mut c_void;
    fn native_text_view_sdk_set_ellipsize(view:*const Reference,ordinal:i32,present:bool)->*mut c_void;
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}
}

/// Original nullable TruncateAt enum values, not a replacement text policy.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum Ellipsize{
    /// Original start truncation value.
    Start=0,
    /// Original middle truncation value.
    Middle=1,
    /// Original end truncation value.
    End=2,
    /// Original marquee value, retaining the TextView owner's policy.
    Marquee=3,
    /// Original small-end truncation value.
    EndSmall=4}
/// Original TextView class APIs; instance state is solely its real Frame owner.
pub struct TextView;
/// Original Chronometer constructor on the same concrete TextView allocation.
pub struct Chronometer;
impl Chronometer {
    /// Runs the original XML constructor for a typed Chronometer subclass.
    pub fn new_subclass(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>,
        name: &[u16], declaration: ViewDeclaration) -> Result<ViewResult, CallbackFailure> {
        extern "C" {
            fn native_chronometer_sdk_new(context: *const ConstructorContext,
                attributes: *const XmlParserSdkView, name: *const u16, length: usize,
                declaration: *const ViewDeclaration, output: *mut native_view_client::object_abi::Object)
                -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_chronometer_sdk_new(context, attrs.map_or(std::ptr::null(), std::ptr::from_ref),
                name.as_ptr(), name.len(), &declaration, output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
}
impl TextView{
    /// Runs TextView's inherited layout-direction callback.
    pub fn on_rtl_properties_changed_super(view:&View,direction:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_super_rtl(view:*const Reference,direction:i32)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_super_rtl(view.as_reference(),direction))
        }
    }
    /// Runs TextView's superclass window-attachment callback.
    pub fn on_attached_to_window(view:&View)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_super_attached(view:*const Reference)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_super_attached(view.as_reference()))
        }
    }
    /// Returns the original text or hint object retained by this TextView.
    pub fn original_text(view: &View, hint: bool) -> Result<Option<native_spannable_client::CharSequence>, CallbackFailure> {
        extern "C" { fn native_text_view_sdk_original_text(view: *const Reference, hint: bool,
            present: *mut bool, output: *mut Reference) -> *mut c_void; }
        unsafe {
            let mut present = false; let mut output = MaybeUninit::uninit();
            check(native_text_view_sdk_original_text(view.as_reference(), hint, &mut present, output.as_mut_ptr()))?;
            Ok(if present { Some(native_spannable_client::CharSequence::from_reference(output.assume_init())) } else { None })
        }
    }
    /// Assigns the original nullable TextView hint.
    pub fn set_hint(view: &View, hint: Option<&native_spannable_client::CharSequence>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_text_view_sdk_set_hint(view: *const Reference, hint: *const Reference) -> *mut c_void; }
        unsafe {
            check(native_text_view_sdk_set_hint(view.as_reference(), hint.map_or(std::ptr::null(), |value| value.as_reference())))
        }
    }
    /// Runs TextView's superclass layout with the supplied bounds.
    pub fn layout_super(view: &View, changed: bool, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        extern "C" { fn native_text_view_sdk_super_layout(view: *const Reference, changed: bool, l: i32, t: i32, r: i32, b: i32) -> *mut c_void; }
        unsafe {
            check(native_text_view_sdk_super_layout(view.as_reference(), changed, bounds[0], bounds[1], bounds[2], bounds[3]))
        }
    }
    /// Original same TextView constraints/transformation setter.
    pub fn set_single_line(view:&View,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_single_line(view:*const Reference,value:bool)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_set_single_line(view.as_reference(),value))
        }
    }
    /// Original maximum-lines setter, not an APP text-measure policy.
    pub fn set_max_lines(view:&View,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_max_lines(view:*const Reference,value:i32)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_set_max_lines(view.as_reference(),value))
        }
    }
    /// Original selected getText().toString(), not a cached APP title.
    pub fn text_string(view:&View)->Result<TextString,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_text_string(view:*const Reference,output:*mut text_string_abi::TextString)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();check(native_text_view_sdk_text_string(view.as_reference(),output.as_mut_ptr()))?;
            Ok(TextString(output.assume_init()))
        }
    }
    /// Original TextView setter, not merely the lower-level Paint mutation.
    pub fn set_letter_spacing(view:&View,value:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_letter_spacing(view:*const Reference,value:f32)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_set_letter_spacing(view.as_reference(),value))
        }
    }
    /// Explicit original TextView superclass visibility body.
    pub fn on_visibility_aggregated(view:&View,visible:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_super_visibility_aggregated(view:*const Reference,visible:bool)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_super_visibility_aggregated(view.as_reference(),visible))
        }
    }
    /// Same original padding fields at this actual measure call.
    pub fn compound_padding(view:&View)->Result<[i32;4],CallbackFailure>{
        extern "C"{fn native_text_view_sdk_compound_padding(view:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=[0;4];check(native_text_view_sdk_compound_padding(view.as_reference(),value.as_mut_ptr()))?;Ok(value)
        }
    }
    /// Same actual nullable Drawables field, default zero.
    pub fn compound_drawable_padding(view:&View)->Result<i32,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_compound_drawable_padding(view:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut value=0;check(native_text_view_sdk_compound_drawable_padding(view.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original final current text color, from the SAME TextView field.
    pub fn current_text_color(view:&View)->Result<u32,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_current_text_color(view:*const Reference,output:*mut u32)->*mut c_void;}
        unsafe {
            let mut output=0;check(native_text_view_sdk_current_text_color(view.as_reference(),&mut output))?;Ok(output)
        }
    }
    /// Original extended top padding, including lazy same Layout creation.
    pub fn extended_padding_top(view:&View)->Result<i32,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_extended_padding_top(view:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut output=0;check(native_text_view_sdk_extended_padding_top(view.as_reference(),&mut output))?;Ok(output)
        }
    }
    /// Original shadow setter on the same TextView/Paint/Editor, not only Paint.
    pub fn set_shadow_layer(view:&View,radius:f32,dx:f32,dy:f32,color:u32)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_shadow_layer(view:*const Reference,
            radius:f32,dx:f32,dy:f32,color:u32)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_set_shadow_layer(view.as_reference(),radius,dx,dy,color))
        }
    }
    /// SAME original TextPaint through its inherited Paint API. Mutable
    /// getters/setters do not operate on a copied font/style snapshot.
    pub fn paint(view:&View)->Result<native_graphics_paint_client::Paint,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_get_paint(view:*const Reference,
            output:*mut native_graphics_paint_client::PaintApiReference)->*mut c_void;}
        unsafe {
            let mut output=MaybeUninit::uninit();check(native_text_view_sdk_get_paint(view.as_reference(),output.as_mut_ptr()))?;
            Ok(native_graphics_paint_client::Paint::from_api_reference(output.assume_init()))
        }
    }
    /// Calls the original styled TextView constructor for a typed declaration.
    pub fn new_styled_subclass(
        context: &ConstructorContext, attrs: Option<&XmlParserSdkView>, style: i32,
        name: &[u16], declaration: ViewDeclaration,
    ) -> Result<ViewResult, CallbackFailure> {
        Self::new_styled_with_class(context, attrs, style, name, Some(&declaration))
    }

    /// Original three-argument TextView constructor for the base class.
    pub fn new_styled(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>, style: i32)
        -> Result<ViewResult, CallbackFailure> {
        let name: Vec<_> = "android.widget.TextView".encode_utf16().collect();
        Self::new_styled_with_class(context, attrs, style, &name, None)
    }

    fn new_styled_with_class(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>, style: i32,
        name: &[u16], declaration: Option<&ViewDeclaration>) -> Result<ViewResult, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_text_view_sdk_new(context, attrs.map_or(std::ptr::null(), std::ptr::from_ref),
                style, name.as_ptr(), name.len(), declaration.map_or(std::ptr::null(), std::ptr::from_ref),
                output.as_mut_ptr()))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }
    /// Explicit original TextView.onMeasure, not a new APP text renderer.
    pub fn on_measure(view:&View,w:i32,h:i32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_super_on_measure(view.as_reference(),w,h))
        }
    }
    /// The explicit original super.onDraw with the actual paired Canvas object.
    pub fn on_draw(view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_super_on_draw(view.as_reference(),canvas.as_reference()))
        }
    }
    /// Same original protected array, including pre-initializer super dispatch.
    pub fn on_create_drawable_state(view:&View,extra:i32)->Result<Option<DrawableState>,CallbackFailure>{
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_text_view_sdk_super_create_drawable_state(view.as_reference(),extra,&mut present,output.as_mut_ptr()))?;
            Ok(if present{Some(DrawableState::from_owner_reference(output.assume_init()))}else{None})
        }
    }
    /// Original LEFT/TOP/RIGHT/BOTTOM fields, retaining same Drawable objects.
    pub fn set_compound_drawables(view:&View,values:[Option<&native_drawable_client::Drawable>;4])
        ->Result<(),CallbackFailure>{
        unsafe {
            let [l,t,r,b]=values.map(|v|v.map_or(std::ptr::null(),|v|v.as_reference()));
            check(native_text_view_sdk_set_compound_drawables(view.as_reference(),l,t,r,b))
        }
    }
    /// Original relative START/TOP/END/BOTTOM setter, without forcing LTR.
    pub fn set_compound_drawables_relative(view:&View,values:[Option<&native_drawable_client::Drawable>;4])
        ->Result<(),CallbackFailure>{
        unsafe {
            let [s,t,e,b]=values.map(|v|v.map_or(std::ptr::null(),|v|v.as_reference()));
            check(native_text_view_sdk_set_compound_drawables_relative(view.as_reference(),s,t,e,b))
        }
    }
    /// Original resource IDs, including zero/null and same themed Drawable fields.
    pub fn set_compound_drawables_relative_with_intrinsic_bounds(view:&View,values:&[i32;4])
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_compound_relative_intrinsic(view:*const Reference,
            start:i32,top:i32,end:i32,bottom:i32)->*mut c_void;}
        unsafe {
            check(native_text_view_sdk_set_compound_relative_intrinsic(view.as_reference(),values[0],values[1],values[2],values[3]))
        }
    }
    /// Original padding property, invalidate then requestLayout.
    pub fn set_compound_drawable_padding(view:&View,value:i32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_set_compound_padding(view.as_reference(),value))
        }
    }
    /// Original setTextAppearance(int) on the View's own Context.
    pub fn set_text_appearance(view:&View,resource:i32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_set_text_appearance(view.as_reference(),resource))
        }
    }
    /// Original unit/size setter. BubbleTextView supplies PX (0), not a density guess.
    pub fn set_text_size(view:&View,unit:i32,value:f32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_set_text_size(view.as_reference(),unit,value))
        }
    }
    /// Selected original nullable plain UTF16 label, not arbitrary spanned text.
    pub fn set_text(view:&View,text:Option<&[u16]>)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_set_plain_text(view.as_reference(),text.map_or(std::ptr::null(),|v|v.as_ptr()),
                text.map_or(0,|v|v.len()),text.is_some()))
        }
    }
    /// Explicit TextView super.setTextColor(int), retaining original virtual call sites separately.
    pub fn set_text_color(view:&View,color:u32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_super_set_text_color(view.as_reference(),color))
        }
    }
    /// Explicit superclass ColorStateList overload on the same original object.
    pub fn set_text_colors(view:&View,color:Option<&native_color_state_list_client::ColorStateList>)
        ->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_super_set_text_color_list(view.as_reference(),color.map_or(std::ptr::null(),|v|v.as_native_handle())))
        }
    }
    /// Original nullable enum setter on the same text-layout owner.
    pub fn set_ellipsize(view:&View,method:Option<Ellipsize>)->Result<(),CallbackFailure>{
        unsafe {
            check(native_text_view_sdk_set_ellipsize(view.as_reference(),method.map_or(0,|v|v as i32),method.is_some()))
        }
    }
}
