// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView's original SDK constructor and selected explicit superclass APIs.
//! The receiver retains its SAME complete View allocation and Context/image.
#[cfg(native_framework_libcore)]
use crate::native_spannable;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
#[path="drop_target_sdk.rs"]mod drop_target;
use crate::native_view::{ViewReference,TextViewSuperclass};
use std::{ffi::c_void,ptr::NonNull};

unsafe fn receiver(value:*const Reference)->Result<ViewReference,CallbackFailure>{
    value.as_ref().map(|value| ViewReference::acquire_from_reference(value)).transpose()?.flatten()
        .ok_or_else(||super::unpaired("TextView API receiver has no original View capability"))
}
unsafe fn with<T>(value:*const Reference,body:impl FnOnce(&dyn TextViewSuperclass)->Result<T,CallbackFailure>)
    ->Result<T,CallbackFailure>{
    let view=receiver(value)?;
    let allocation=view.allocation()?;
    body(allocation.text_view_superclass().ok_or_else(||
        super::unpaired("TextView API receiver is not its original TextView allocation"))?)
}
unsafe fn with_text_read<T>(value:*const Reference,
    body:impl FnOnce(&dyn TextViewSuperclass,&crate::native_view::ViewReadLoan<'_>)->Result<T,CallbackFailure>)
    ->Result<T,CallbackFailure>{
    let view=receiver(value)?;
    view.with_read(|read|{
        let allocation=view.allocation()?;
        body(allocation.text_view_superclass().ok_or_else(||
            super::unpaired("TextView API receiver is not its original TextView allocation"))?,read)
    })
}
fn completion(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original TextView super.onAttachedToWindow, including Editor/VTO state.
/// # Safety
/// SAME actual TextView hierarchy/source on its original MAIN owner.
// API: M:android.view.View#onAttachedToWindow()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_attached(view:*const Reference)->*mut c_void{
    completion((|| {
        let full = receiver(view)?;
        full.with_read(|read| full.allocation()?.text_view_superclass().ok_or_else(||
            super::unpaired("TextView API receiver is not its original TextView allocation"))?.attached_text_super(read))
    })())
}
/// # Safety
/// Same actual TextView, Context/code and serialized original callback owner.
// API: M:android.view.View#onRtlPropertiesChanged(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_rtl(view:*const Reference,direction:i32)->*mut c_void{
    completion((|| {
        let view = receiver(view)?;
        let result = (|| match view.view().initial_text_view_rtl(direction) {
            Some(result) => result,
            None => view.allocation()?.text_view_superclass().ok_or_else(||
                super::unpaired("TextView API receiver is not its original TextView allocation"))?.rtl_text_super(direction),
        })();
        result
    })())
}
/// Original nullable listener, lazy List allocation and live field update.
/// # Safety
/// The actual TextView and same declared listener/captures are live on its Looper.
// API: M:android.widget.TextView#addTextChangedListener(android.text.TextWatcher), M:android.widget.TextView#removeTextChangedListener(android.text.TextWatcher)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_change_text_watcher(view: *const Reference,
    value: *const super::listener_abi::TextWatcherInput, add: bool) -> *mut c_void {
    completion(with(view, |owner| owner.change_text_watcher_super(value.as_ref(), add)))
}
/// Original TextView line-mode setter on its actual allocation.
/// # Safety
/// Complete same TextView and original serialized hierarchy owner.
// API: M:android.widget.TextView#setSingleLine(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_single_line(view:*const Reference,value:bool)->*mut c_void{
    completion(with_text_read(view,|owner,read|owner.set_text_single_line(value,read)))
}
/// Original maximum lines constraint and unconditional relayout/invalidation.
/// # Safety
/// Complete same TextView and original hierarchy owner.
// API: M:android.widget.TextView#setMaxLines(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_max_lines(view:*const Reference,value:i32)->*mut c_void{
    completion(with(view,|owner|owner.set_text_max_lines(value)))
}
pub(super) fn text_argument(text:native_spannable::TextLease)->Reference{
    crate::native_spannable::sdk::reference(text)
}
/// Original nullable getHint and same mutable getText result, not a String copy.
/// # Safety
/// Same complete original TextView and writable canonical API result.
// API: M:android.widget.TextView#getHint(), M:android.widget.TextView#getText()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_original_text(view: *const Reference, hint: bool,
    present: *mut bool, output: *mut Reference) -> *mut c_void {
    completion(with_text_read(view, |owner,read| { let text = owner.original_text_super(hint,read)?;
        present.write(text.is_some());
        if let Some(text) = text { output.write(crate::native_spannable::sdk::reference(text)); }
        Ok(()) }))
}
/// # Safety
/// Same original MAIN TextView and nullable canonical CharSequence argument.
// API: M:android.widget.TextView#setHint(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_hint(view: *const Reference, hint: *const Reference) -> *mut c_void {
    completion(with_text_read(view, |owner,read| owner.set_text_hint_super(hint.as_ref()
        .map(|value| crate::native_spannable::sdk::acquire(value)).transpose()?,read)))
}
/// # Safety
/// Same actual TextView/Editor and declared callback/captures on the View's Looper.
// API: M:android.widget.TextView#setOnEditorActionListener(android.widget.TextView.OnEditorActionListener)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_editor_action(view: *const Reference,
    listener: *const super::listener_abi::EditorActionInput) -> *mut c_void {
    completion(with_text_read(view, |owner,read| owner.set_editor_action_super(listener.as_ref(),read)))
}
/// Same original superclass onLayout, including its deferred scroll/auto-size.
/// # Safety
/// Same complete TextView/Editor/Context and actual serialized hierarchy.
// API: M:android.view.View#onLayout(boolean,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_layout(view: *const Reference, changed: bool,
    left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void {
    completion((|| {
        let full = receiver(view)?;
        full.with_read(|read| full.allocation()?.text_view_superclass().ok_or_else(||
            super::unpaired("TextView API receiver is not its original TextView allocation"))?
            .layout_text_super(changed,[left,top,right,bottom],read))
    })())
}
// API: M:android.widget.TextView#getText(), M:java.lang.Object#toString()
unsafe extern "C" fn retain_text_string(data:*const c_void){
    std::sync::Arc::increment_strong_count(data.cast::<Vec<u16>>());
}
// API: M:android.widget.TextView#getText(), M:java.lang.Object#toString()
unsafe extern "C" fn release_text_string(data:*const c_void){drop(std::sync::Arc::from_raw(data.cast::<Vec<u16>>()));}
/// Original selected getText().toString() calls, retaining the same returned
/// immutable String. No APP last-label/cache or copied text layout is queried.
/// # Safety
/// Same original MAIN TextView; caller borrows String data only while source lives.
// API: M:android.widget.TextView#getText(), M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_text_string(view:*const Reference,
    output:*mut super::text_string_abi::TextString)->*mut c_void{
    completion(with(view,|owner|{
        let text=owner.text_string_super()?;
        output.write(super::text_string_abi::TextString{data:text.as_ptr(),length:text.len(),
            source:unsafe { Reference::from_raw_parts(std::sync::Arc::into_raw(text).cast(),retain_text_string,release_text_string) }});
        Ok(())
    }))
}
/// Original same TextView setLetterSpacing, including its relayout difference.
/// # Safety
/// Same original MAIN TextView/Paint/Context through callbacks and failure return.
// API: M:android.widget.TextView#setLetterSpacing(float)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_letter_spacing(view:*const Reference,value:f32)->*mut c_void{
    completion(with(view,|owner|owner.set_text_letter_spacing(value)))
}
/// Original TextView superclass visibility body, including its marquee gate.
/// # Safety
/// Same actual TextView/Main source; no redispatch to its APP declaring class.
// API: M:android.view.View#onVisibilityAggregated(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_visibility_aggregated(view:*const Reference,visible:bool)->*mut c_void{
    completion(with(view,|owner|owner.visibility_text_super(visible)))
}
/// Original compound padding including the concrete widget's drawable insets.
/// # Safety
/// Original main TextView receiver and four writable ints.
// API: M:android.widget.TextView#getCompoundPaddingLeft(), M:android.widget.TextView#getCompoundPaddingTop(), M:android.widget.TextView#getCompoundPaddingRight(), M:android.widget.TextView#getCompoundPaddingBottom()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_compound_padding(view:*const Reference,output:*mut i32)->*mut c_void{
    completion(with(view, |owner| {
        let padding = owner.text_view_owner().compound_padding()?;
        std::ptr::copy_nonoverlapping(padding.as_ptr(), output, padding.len());
        Ok(())
    }))
}
/// Original getCompoundDrawablePadding with nullable Drawables default zero.
/// # Safety
/// Same original main TextView and writable result.
// API: M:android.widget.TextView#getCompoundDrawablePadding()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_compound_drawable_padding(view:*const Reference,output:*mut i32)->*mut c_void{
    completion(with(view,|owner|{output.write(owner.text_compound_drawable_padding());Ok(())}))
}

pub(super) fn text_paint_reference(paint:std::sync::Arc<std::sync::Mutex<crate::native_text_paint::TextPaint>>)
    ->(*mut c_void,Reference){
    let handle=paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
    (handle,crate::native_text_paint::sdk::reference(paint))
}
/// Original final TextPaint is independently retainable after TextView release.
/// # Safety
/// Same serialized receiver and writable uninitialized paired API result.
// API: M:android.widget.TextView#getPaint()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_get_paint(view:*const Reference,
    output:*mut crate::native_graphics_paint::PaintApiReference)->*mut c_void{
    completion(with(view,|owner|{
        let(handle,source)=owner.text_paint_super();
        output.write(crate::native_graphics_paint::PaintApiReference{handle,source});
        Ok(())
    }))
}

/// The selected three-argument super constructor, not an empty native View.
/// # Safety
/// Actual Context/parser/class/code and writable output belong to the same
/// serialized constructor; original source remains live.
// API: C:android.widget.TextView#<init>(android.content.Context,android.util.AttributeSet,int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_new(
    context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,style:i32,
    name:*const u16,length:usize,operations:*const crate::native_view::class_abi::ClassOperations,
    output:*mut crate::native_view::object_abi::Object)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class=crate::native_view::constructor_class(operations, &*arguments.context)?;
        let mut parser=crate::native_view::constructor_attributes(attributes)?;
        let source=parser.as_ref().map_or(0,|parser|parser.source_resource_id());
        let name=if length==0{&[]}else{std::slice::from_raw_parts(name,length)};
        let (_widget,source)=super::TextView::new_styled_with_class(arguments.context,
            &crate::native_view::ConstructorResources::framework(),parser.as_mut(),source,
            [style as u32,0],name,class)?;
        Ok::<_,CallbackFailure>(crate::native_view::object_owner::result(source))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(cause)=>cause.into_owned_handle()}
}
/// Real explicit TextView super.onMeasure with no APP redispatch.
/// # Safety
/// Same full main View/source until callback or failure release return.
// API: M:android.view.View#onMeasure(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_on_measure(view:*const Reference,w:i32,h:i32)->*mut c_void{
    completion((|| {
        let full = receiver(view)?;
        full.with_read(|read| full.allocation()?.text_view_superclass().ok_or_else(||
            super::unpaired("TextView API receiver is not its original TextView allocation"))?.measure_text_super(w,h,read))
    })())
}
/// Same raster/RecordingCanvas argument, never a retained raw SkCanvas pointer.
/// # Safety
/// Same actual Canvas and TextView on their original drawing owner.
// API: M:android.view.View#onDraw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_on_draw(view:*const Reference,canvas:*const Reference)->*mut c_void{
    completion((|| {
        let full = receiver(view)?;
        full.with_read(|read| {
            let allocation = full.allocation()?;
            let owner = allocation.text_view_superclass().ok_or_else(||
                super::unpaired("TextView API receiver is not its original TextView allocation"))?;
            let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
                canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
            owner.draw_text_super(&canvas.borrowed(), read)
        })
    })())
}
/// Original protected super array creator, including the pre-TextView-field
/// initializer call during View construction. Null remains null.
/// # Safety
/// Same complete constructing/main receiver and independent image/source.
// API: M:android.view.View#onCreateDrawableState(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_create_drawable_state(view:*const Reference,extra:i32,
    present:*mut bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        let view=receiver(view)?;
        // The constructor's legal initial-super path precedes allocation
        // lookup. Keep this same completed receiver for every early failure.
        let result=(||match view.view().initial_text_view_state(extra){
            Some(result)=>result,
            None=>view.allocation()?.text_view_superclass().ok_or_else(||
                super::unpaired("TextView state creator has no original superclass"))?.create_text_state_super(extra),
        })()?;
        present.write(result.is_some());
        if let Some(state)=result{output.write(crate::native_view::drawable_state_reference(state));}
        Ok(())
    })();completion(result)
}

unsafe fn compound(view:*const Reference,left:*const Reference,top:*const Reference,
    right:*const Reference,bottom:*const Reference,relative:bool)->*mut c_void{
    completion(with(view,|owner|{
        let mut values=std::array::from_fn(|_|None);
        for(index,value)in[left,top,right,bottom].into_iter().enumerate(){
            if let Some(value)=value.as_ref(){values[index]=Some(crate::native_graphics_drawable::sdk::acquire(value)?);}
        }
        owner.set_text_compound_super(values,relative)
    }))
}
/// Original absolute compound Drawable arguments, retained by identity.
/// # Safety
/// Same main receiver and canonical nullable Drawable arguments until return.
// API: M:android.widget.TextView#setCompoundDrawables(android.graphics.drawable.Drawable,android.graphics.drawable.Drawable,android.graphics.drawable.Drawable,android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_compound_drawables(view:*const Reference,left:*const Reference,
    top:*const Reference,right:*const Reference,bottom:*const Reference)->*mut c_void{
    compound(view,left,top,right,bottom,false)
}
/// Distinct original relative setter, not an absolute/LTR approximation.
/// # Safety
/// Same main receiver and original nullable START/TOP/END/BOTTOM objects.
// API: M:android.widget.TextView#setCompoundDrawablesRelative(android.graphics.drawable.Drawable,android.graphics.drawable.Drawable,android.graphics.drawable.Drawable,android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_compound_drawables_relative(view:*const Reference,start:*const Reference,
    top:*const Reference,end:*const Reference,bottom:*const Reference)->*mut c_void{
    compound(view,start,top,end,bottom,true)
}
/// Original resource overload: four Context.getDrawable evaluations precede
/// per-Drawable intrinsic bounds, then the SAME relative setter/field sources.
/// # Safety
/// Complete original TextView, Context/Theme and selected Drawable leases live.
// API: M:android.widget.TextView#setCompoundDrawablesRelativeWithIntrinsicBounds(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_compound_relative_intrinsic(view:*const Reference,
    start:i32,top:i32,end:i32,bottom:i32)->*mut c_void{
    let result=(||{let receiver=receiver(view)?;
        let allocation=receiver.allocation()?;
        let owner=allocation.text_view_superclass().ok_or_else(||super::unpaired("TextView intrinsic Drawable receiver"))?;
        let context=receiver.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut values=std::array::from_fn(|_|None);
        for(index,id)in[start,top,end,bottom].into_iter().enumerate(){
            if id!=0{
                let resources=context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let theme=context.view_theme()?;
                let drawable=crate::native_system_resources::reference_drawable_for_density(resources.borrowed_handle(),id as u32,0,
                    theme.as_ref().map_or(std::ptr::null(),|theme|theme.borrowed_handle()))
                    .map_err(|error|error.into_callback_failure())?;
                values[index]=drawable.map(|drawable|std::sync::Arc::new(std::sync::Mutex::new(drawable)));
            }
        }
        for drawable in [0,2,1,3].into_iter().filter_map(|index|values[index].as_ref()){
            let handle=drawable.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
            let same=crate::native_graphics_drawable::borrow_instance(handle);
            let width=same.intrinsic_width()?;let height=same.intrinsic_height()?;
            same.set_bounds(crate::native_graphics_drawable::Rect{left:0,top:0,right:width,bottom:height})?;
        }
        owner.set_text_compound_super(values,true)
    })();completion(result)
}
/// Original compound padding setter on the same TextView fields.
/// # Safety
/// Same original main hierarchy and complete receiver/source.
// API: M:android.widget.TextView#setCompoundDrawablePadding(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_compound_padding(view:*const Reference,value:i32)->*mut c_void{
    completion(with(view,|owner|owner.set_text_compound_padding(value)))
}
/// Original selected unit/size setter, including real metrics access for PX.
/// # Safety
/// Same original main hierarchy/Paint/Context through synchronous calls.
// API: M:android.widget.TextView#setTextSize(int,float)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_text_size(view:*const Reference,unit:i32,value:f32)->*mut c_void{
    completion(with(view,|owner|owner.set_text_size_super(unit,value)))
}
/// Original resource-only setTextAppearance on this View's own Context.
/// # Safety
/// Same original main hierarchy/Context through the synchronous style read and apply.
// API: M:android.widget.TextView#setTextAppearance(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_text_appearance(view:*const Reference,resource:i32)->*mut c_void{
    completion(with_text_read(view,|owner,read|owner.set_text_appearance_super(resource,read)))
}
/// Original plain UTF16 String consumer of setText(CharSequence). It does not
/// advertise arbitrary Editable/Spanned input or strip those kinds to String.
/// # Safety
/// Input borrows this original immutable String value synchronously; receiver/source are retained.
// API: M:android.widget.TextView#setText(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_plain_text(view:*const Reference,text:*const u16,length:usize,
    present:bool)->*mut c_void{
    completion(with_text_read(view,|owner,read|{
        let text=if !present{None}else if length==0{Some(&[][..])}
            else{Some(std::slice::from_raw_parts(text,length))};
        owner.set_text_plain(text,read)
    }))
}
/// Explicit TextView super.setTextColor(int), distinct from APP virtual dispatch.
/// # Safety
/// Same full TextView/main owner and original source through return.
// API: M:android.widget.TextView#setTextColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_set_text_color(view:*const Reference,color:u32)->*mut c_void{
    completion(with_text_read(view,|owner,read|owner.set_text_color_super(Some(
        native_color_state_list_client::ColorStateList::value_of(color)),read)))
}
/// Explicit original ColorStateList superclass overload and its real null check.
/// # Safety
/// color is this original ColorStateList owner's nullable borrowed handle.
// API: M:android.widget.TextView#setTextColor(android.content.res.ColorStateList)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_set_text_color_list(view:*const Reference,color:*const c_void)->*mut c_void{
    completion(with_text_read(view,|owner,read|owner.set_text_color_super(NonNull::new(color.cast_mut()).map(|color|
        native_color_state_list_client::ColorStateList::from_borrowed_handle(color)),read)))
}
/// Original nullable enum setter; an invalid transport ordinal is not Java null.
/// # Safety
/// Same serialized TextView/layout and actual enum ordinal from the paired SDK.
// API: M:android.widget.TextView#setEllipsize(android.text.TextUtils.TruncateAt)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_ellipsize(view:*const Reference,ordinal:i32,present:bool)->*mut c_void{
    completion(with(view,|owner|{
        use crate::native_spannable::TruncateAt;
        let value=if !present{None}else{Some(match ordinal{0=>TruncateAt::Start,1=>TruncateAt::Middle,
            2=>TruncateAt::End,3=>TruncateAt::Marquee,4=>TruncateAt::EndSmall,
            _=>return Err(super::unpaired("TextView ellipsize is not an original enum value")),})};
        owner.set_text_ellipsize(value)
    }))
}

/// Original final TextView.getCurrentTextColor on the same retained receiver.
/// # Safety
/// Original MAIN receiver/source; output is a valid exclusive scalar slot.
// API: M:android.widget.TextView#getCurrentTextColor()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_current_text_color(view:*const Reference,output:*mut u32)->*mut c_void{
    completion(with(view,|owner|{output.write(owner.current_text_color_super());Ok(())}))
}
/// Original same TextView's extended padding and lazy Layout branch.
/// # Safety
/// Same MAIN receiver/Context/text sources and valid exclusive output to RETURN.
// API: M:android.widget.TextView#getExtendedPaddingTop()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_extended_padding_top(view:*const Reference,output:*mut i32)->*mut c_void{
    completion((|| {
        let full = receiver(view)?;
        full.with_read(|read| {
            let allocation = full.allocation()?;
            let owner = allocation.text_view_superclass().ok_or_else(||
                super::unpaired("TextView API receiver is not its original TextView allocation"))?;
            output.write(owner.extended_padding_top_super(read)?); Ok(())
        })
    })())
}
/// Original Paint prefix, shadow fields, Editor invalidation and View invalidate.
/// # Safety
/// Same complete serialized TextView/Paint/Editor receiver through failure RETURN.
// API: M:android.widget.TextView#setShadowLayer(float,float,float,int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_shadow_layer(view:*const Reference,
    radius:f32,dx:f32,dy:f32,color:u32)->*mut c_void{
    completion(with(view,|owner|owner.set_text_shadow_layer(radius,dx,dy,color)))
}
