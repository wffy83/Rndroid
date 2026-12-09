// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Canvas.java
// Copyright (C) 2006 The Android Open Source Project

//! Native text arguments for Canvas's existing CharSequence/GraphicsOperations/
//! PrecomputedText branches. This folds Java carriers, not their observable
//! dispatch, real paragraph/native allocation or failure order.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{BaseCanvas,CanvasMeasuredText};
use crate::native_graphics_paint::Paint;
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_temporary_buffer::{self as temporary, CharacterArray};

/// SAME original PrecomputedText receiver. Each original getter is evaluated at
/// its original branch point; the exposed paragraph-info array may change.
/// Canvas does not own the class, a replacement layout or a cached paragraph.
pub trait CanvasPrecomputedText {
    /// Original findParaIndex(start), including its actual range/errors.
    fn find_paragraph(&self, start: i32) -> Result<i32, CallbackFailure>;
    /// Original getParagraphEnd, evaluated before the same-paragraph test.
    fn paragraph_end(&self, paragraph: i32) -> Result<i32, CallbackFailure>;
    /// Original getParagraphStart, evaluated only in the accepted branch.
    fn paragraph_start(&self, paragraph: i32) -> Result<i32, CallbackFailure>;
    /// Original getMeasuredParagraph(...).getMeasuredText(), evaluated only
    /// after paragraphStart. Retains SAME actual MT even if public paragraph
    /// array replaces its old entry during Paint/native prelude. Null remains
    /// null until the measured Canvas overload's original getChars dereference.
    fn measured_text(&self, paragraph: i32)
        -> Result<Option<std::sync::Arc<dyn CanvasMeasuredText>>, CallbackFailure>;
}
/// Actual synchronous TextUtils.getChars into the SAME bounded mutable char[].
/// No element guard crosses virtual source code; a retained array alias remains
/// the same allocation after the original TemporaryBuffer recycle.
pub type CopyChars<'a>=dyn Fn(i32,i32,&CharacterArray)->Result<(),CallbackFailure>+'a;
/// Original GraphicsOperations.getTextRunAdvances start/end argument family.
pub struct GraphicsRunAdvances<'a> {
    /// Original run start/end in the same CharSequence.
    pub run: [i32; 2],
    /// Original shaping context start/end.
    pub context: [i32; 2],
    /// Original single-run direction.
    pub rtl: bool,
    /// Original nullable output array.
    pub advances: Option<&'a mut [f32]>,
    /// Original output offset.
    pub advances_index: i32,
}
/// Original GraphicsOperations cursor family, with start/end context.
pub struct GraphicsRunCursor {
    /// Original context start/end in the same CharSequence.
    pub context: [i32; 2],
    /// Original single-run direction.
    pub rtl: bool,
    /// Original absolute offset.
    pub offset: i32,
    /// Original cursor option.
    pub option: i32,
}
/// Original GraphicsOperations drawing callbacks, invoked on the same Canvas.
/// This is an existing parameter interface, not a renderer/object registry.
pub trait CanvasGraphicsOperations{
    /// Same original receiver's Paint cursor facet, split only to avoid a
    /// Paint-to-Canvas crate cycle; no new object/allocation is returned.
    fn paint_cursor(&self) -> &dyn crate::native_graphics_paint::PaintGraphicsCursor;
    /// Original virtual GraphicsOperations.drawText; same Paint is forwarded.
    /// # Safety
    /// Actual text/Canvas/Paint/source survive the complete virtual callback.
    unsafe fn draw_text(&self,canvas:&dyn BaseCanvas,range:[i32;2],position:[f32;2],
        paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
        self.draw_text_with_owner_paint(canvas,range,position,
            paint.map_or(std::ptr::null_mut(),|paint|paint.as_native_handle()))
    }
    /// SAME original virtual drawText receiver/Paint, expressed as the existing
    /// API owner handle so Layout's reentrant TextPaint guard is not held.
    /// # Safety
    /// Actual nullable Paint API handle, text and whole sources survive callback
    /// and CF readout. The original UI owner serializes Paint operations.
    unsafe fn draw_text_with_owner_paint(&self,canvas:&dyn BaseCanvas,range:[i32;2],
        position:[f32;2],paint:*const std::ffi::c_void)->Result<(),CallbackFailure>;
    /// Original virtual GraphicsOperations.drawTextRun.
    /// # Safety
    /// Same actual text/Canvas/Paint and source are retained through return.
    unsafe fn draw_text_run(&self,canvas:&dyn BaseCanvas,range:[i32;2],context:[i32;2],
        position:[f32;2],rtl:bool,paint:Option<&mut Paint>)->Result<(),CallbackFailure>;
    /// Original same-receiver GraphicsOperations.measureText.
    /// # Safety
    /// Same real text/Paint/source survive the complete synchronous callback.
    unsafe fn measure_text(&self,range:[i32;2],paint:Option<&mut Paint>)->Result<f32,CallbackFailure>;
    /// Original same-receiver GraphicsOperations.getTextWidths.
    /// # Safety
    /// Same real text/Paint/output/source survive the synchronous callback.
    unsafe fn text_widths(&self,range:[i32;2],widths:Option<&mut[f32]>,paint:Option<&mut Paint>)
        ->Result<i32,CallbackFailure>;
    /// Original getTextRunAdvances on the same mutable text allocation.
    /// # Safety
    /// Same real text/Paint and bounded original arrays remain live.
    unsafe fn text_run_advances(&self,request:GraphicsRunAdvances<'_>,paint:Option<&mut Paint>)
        ->Result<f32,CallbackFailure>;
    /// Original getTextRunCursor on the same mutable text allocation.
    /// # Safety
    /// Same real text/Paint/source survive through native measurement and return.
    unsafe fn text_run_cursor(&self,request:GraphicsRunCursor,paint:Option<&mut Paint>)
        ->Result<i32,CallbackFailure>;
}
/// Native parameter folding of original String/Spanned/StringBuilder/graphics
/// and precomputed branches. Real producers supply the bounded data/callbacks;
/// no Java inheritance, reflection, independent owner or fake MeasuredText exists.
pub enum CanvasText<'a>{
    /// Original String, SpannedString or SpannableString.toString UTF16 value.
    Utf16(&'a[u16]),
    /// Actual GraphicsOperations receiver and its same text length.
    Graphics{
        /// Actual receiver's text length for this call.
        length:i32,
        /// SAME retained receiver's original virtual drawing operations.
        operations:&'a dyn CanvasGraphicsOperations,
    },
    /// Actual other CharSequence and TextUtils.getChars, not a guessed snapshot.
    Copy{
        /// Actual source text length for this call.
        length:i32,
        /// SAME source's bounded original TextUtils.getChars operation.
        copy:&'a CopyChars<'a>,
    },
    /// Actual PrecomputedText paragraph lookup and fallback getChars.
    Precomputed{
        /// Actual PrecomputedText length for this call.
        length:i32,
        /// SAME text's original fallback getChars operation.
        copy:&'a CopyChars<'a>,
        /// SAME actual original class; getters are not eagerly bundled.
        text:&'a dyn CanvasPrecomputedText,
    },
}
impl CanvasText<'_>{
    /// Same original text length at this call.
    pub fn len(&self)->i32{match self{
        Self::Utf16(text)=>text.len() as i32,
        Self::Graphics{length,..}|Self::Copy{length,..}|Self::Precomputed{length,..}=>*length,
    }}
    /// Same original empty predicate, not absence/readiness.
    pub fn is_empty(&self)->bool{self.len()==0}
}
fn index_failure()->CallbackFailure{native_throwable_sdk::index_out_of_bounds_failure()}
/// Original CharSequence drawText: bounds → software Shader check → actual
/// String/GraphicsOperations/temporary getChars branch → Paint/native draw.
/// Uses the SAME original TemporaryBuffer as Paint, not a per-call snapshot pool.
/// # Safety
/// Same original text/Canvas/Paint/code roots survive callbacks and return.
/// Copy and paragraph callbacks observe their same real text allocation.
pub unsafe fn draw_text_argument(canvas:&dyn BaseCanvas,text:Option<&CanvasText<'_>>,
    range:[i32;2],position:[f32;2],paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
    draw_text_argument_with_owner_paint(canvas,text,range,position,
        paint.map_or(std::ptr::null_mut(),|paint|paint.as_native_handle()))
}
unsafe fn check_owner_paint_software(canvas:&dyn BaseCanvas,paint:*const std::ffi::c_void)
    ->Result<(),CallbackFailure>{
    if !canvas.hardware_accelerated()&&!paint.is_null(){
        if let Some(shader)=crate::native_graphics_paint::shader(paint){
            shader.check_software(&mut||canvas.on_hardware_feature_in_software())?;
        }
    }
    Ok(())
}
/// Original CharSequence drawText using the SAME Paint API owner handle, not
/// a second SDK object/HWUI peer. All original dispatch/copy code lives here.
/// # Safety
/// Actual nullable Paint/text and whole sources survive synchronous callbacks,
/// native draw/CF readout. No field guard/exclusive SDK borrow crosses callbacks.
pub unsafe fn draw_text_argument_with_owner_paint(canvas:&dyn BaseCanvas,text:Option<&CanvasText<'_>>,
    range:[i32;2],position:[f32;2],paint:*const std::ffi::c_void)->Result<(),CallbackFailure>{
    let text=text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let [start,end]=range;
    if (start|end|end.wrapping_sub(start)|text.len().wrapping_sub(end))<0{return Err(index_failure());}
    check_owner_paint_software(canvas,paint)?;
    match text{
        CanvasText::Graphics{operations,..}=>operations.draw_text_with_owner_paint(canvas,range,position,paint),
        CanvasText::Utf16(text)=>draw_raw_with_owner_paint(canvas,text,[start,end.wrapping_sub(start),start,
            end.wrapping_sub(start)],position,None,paint,None),
        CanvasText::Copy{copy,..}|CanvasText::Precomputed{copy,..}=>{
            let count=end.wrapping_sub(start);
            let buffer=temporary::obtain(count)?;
            copy(start,end,&buffer)?;
            draw_temporary_with_owner_paint(canvas,&buffer,[0,count,0,count],position,None,paint)?;
            temporary::recycle(buffer);
            Ok(())
        }
    }
}
/// Original CharSequence drawTextRun: null checks and full bounds precede
/// software check; GraphicsOperations is virtual, actual same-paragraph
/// PrecomputedText takes its real MeasuredText, otherwise copies only context.
/// # Safety
/// The caller retains actual same objects/native paragraph/source through return.
pub unsafe fn draw_text_run_argument(canvas:&dyn BaseCanvas,text:Option<&CanvasText<'_>>,
    range:[i32;2],context:[i32;2],position:[f32;2],rtl:bool,mut paint:Option<&mut Paint>)
    ->Result<(),CallbackFailure>{
    let text=text.ok_or_else(||native_throwable_sdk::null_pointer_message(
        Some(&"text is null".to_utf16_vec())))?;
    if paint.is_none(){return Err(native_throwable_sdk::null_pointer_message(
        Some(&"paint is null".to_utf16_vec())))}
    let [start,end]=range; let [context_start,context_end]=context;
    if (start|end|context_start|context_end|start.wrapping_sub(context_start)
        |end.wrapping_sub(start)|context_end.wrapping_sub(end)|text.len().wrapping_sub(context_end))<0{
        return Err(index_failure());}
    canvas.check_paint_software(&mut paint)?;
    match text{
        CanvasText::Graphics{operations,..}=>operations.draw_text_run(canvas,range,context,position,rtl,paint),
        CanvasText::Utf16(text)=>draw_raw(canvas,text,[start,end-start,context_start,context_end-context_start],
            position,Some(rtl),paint,None),
        CanvasText::Precomputed{text,copy,..}=>{
            let paragraph=text.find_paragraph(start)?;
            if end<=text.paragraph_end(paragraph)?{
                let paragraph_start=text.paragraph_start(paragraph)?;
                let measured=text.measured_text(paragraph)?;
                // Original measured overload does not add another SW Shader check.
                canvas.draw_measured_text_run(measured.as_deref(),
                    [start-paragraph_start,end-paragraph_start],
                    [context_start-paragraph_start,context_end-paragraph_start],position,rtl,paint)
            }else{ copy_run(canvas,*copy,range,context,position,rtl,paint) }
        }
        CanvasText::Copy{copy,..}=>copy_run(canvas,*copy,range,context,position,rtl,paint),
    }
}
unsafe fn copy_run(canvas:&dyn BaseCanvas,copy:&CopyChars<'_>,range:[i32;2],context:[i32;2],
    position:[f32;2],rtl:bool,paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
    let count=context[1]-context[0];let buffer=temporary::obtain(count)?;
    copy(context[0],context[1],&buffer)?;
    draw_temporary(canvas,&buffer,[range[0]-context[0],range[1]-range[0],0,count],position,Some(rtl),paint)?;
    temporary::recycle(buffer);
    Ok(())
}
unsafe fn draw_temporary(canvas:&dyn BaseCanvas,array:&CharacterArray,ranges:[i32;4],
    position:[f32;2],rtl:Option<bool>,paint:Option<&mut Paint>)->Result<(),CallbackFailure>{
    draw_temporary_with_owner_paint(canvas,array,ranges,position,rtl,
        paint.map_or(std::ptr::null_mut(),|paint|paint.as_native_handle()))
}
unsafe fn draw_temporary_with_owner_paint(canvas:&dyn BaseCanvas,array:&CharacterArray,ranges:[i32;4],
    position:[f32;2],rtl:Option<bool>,paint:*const std::ffi::c_void)->Result<(),CallbackFailure>{
    let [start,count,context_start,context_count]=ranges;
    if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    let bidi=rtl.map_or_else(||crate::native_graphics_paint::bidi_flags(paint),
        |rtl|if rtl{5}else{4});
    let elements=array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let paint=crate::native_graphics_paint::borrow_native(paint)?;
    canvas.with_paint_pixels(&paint, &mut || {
        native_graphics_canvas_draw_text_run(canvas.native_canvas(),elements.as_ptr(),elements.len() as i32,
            start,count,context_start,context_count,position[0],position[1],bidi,paint.as_ptr(),std::ptr::null_mut());
    })?;
    drop(elements);
    Ok(())
}
unsafe fn draw_raw(canvas:&dyn BaseCanvas,text:&[u16],ranges:[i32;4],
    position:[f32;2],rtl:Option<bool>,paint:Option<&mut Paint>,measured:Option<&dyn CanvasMeasuredText>)
    ->Result<(),CallbackFailure>{
    draw_raw_with_owner_paint(canvas,text,ranges,position,rtl,
        paint.map_or(std::ptr::null_mut(),|paint|paint.as_native_handle()),measured)
}
unsafe fn draw_raw_with_owner_paint(canvas:&dyn BaseCanvas,text:&[u16],ranges:[i32;4],
    position:[f32;2],rtl:Option<bool>,paint:*const std::ffi::c_void,measured:Option<&dyn CanvasMeasuredText>)
    ->Result<(),CallbackFailure>{
    let [start,count,context_start,context_count]=ranges;
    if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    let bidi=rtl.map_or_else(||crate::native_graphics_paint::bidi_flags(paint),
        |rtl|if rtl{5}else{4});
    let paint=crate::native_graphics_paint::borrow_native(paint)?;
    canvas.with_paint_pixels(&paint, &mut || {
        native_graphics_canvas_draw_text_run(canvas.native_canvas(),text.as_ptr(),text.len() as i32,start,count,
            context_start,context_count,position[0],position[1],bidi,paint.as_ptr(),
            measured.map_or(std::ptr::null_mut(),|text|text.native_measured_text()));
    })?;
    Ok(())
}
extern "C"{
    // ABI-INTEROP: CanvasJNI::drawTextRunChars
    fn native_graphics_canvas_draw_text_run(canvas:*mut std::ffi::c_void,text:*const u16,length:i32,
        index:i32,count:i32,context_index:i32,context_count:i32,x:f32,y:f32,bidi:i32,
        paint:*const std::ffi::c_void,measured:*mut std::ffi::c_void);
}

/// Same original mutable char[] drawing family. The array REFERENCE/length is
/// evaluated before the original Paint/SW checks. Borrow elements before Paint
/// for native instance preparation and draw, as in the text measurement paths.
/// # Safety
/// Same Canvas/Paint/source survive serial draw; borrow supplies the SAME fixed
/// original array exactly once, cannot resize it, and releases elements before
/// return. ranges is original [index,count,contextIndex,contextCount].
pub unsafe fn draw_array_with(canvas:&dyn BaseCanvas,length:i32,ranges:[i32;4],
    position:[f32;2],rtl:Option<bool>,paint:Option<&mut Paint>,
    borrow:&mut dyn FnMut(&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>)
    ->Result<(),CallbackFailure>{
    draw_array_with_owner_paint(canvas,length,ranges,position,rtl,
        paint.map_or(std::ptr::null_mut(),|paint|paint.as_native_handle()),borrow)
}
/// Original same char[] drawing and Paint owner, without a guard/exclusive SDK
/// borrow across virtual Shader/draw. SDK and Builder share this one body.
/// # Safety
/// Same original API owner handle (nullable), array/Canvas and whole sources
/// survive; borrow supplies SAME fixed array exactly once for mature native draw.
pub unsafe fn draw_array_with_owner_paint(canvas:&dyn BaseCanvas,length:i32,ranges:[i32;4],
    position:[f32;2],rtl:Option<bool>,paint:*const std::ffi::c_void,
    borrow:&mut dyn FnMut(&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>)
    ->Result<(),CallbackFailure>{
    let [index,count,context_index,context_count]=ranges;
    if rtl.is_some(){
        if paint.is_null(){return Err(native_throwable_sdk::null_pointer_message(Some(
            &"paint is null".to_utf16_vec()))) }
        if (index|count|context_index|context_count|index.wrapping_sub(context_index)
            |context_index.wrapping_add(context_count).wrapping_sub(index.wrapping_add(count))
            |length.wrapping_sub(context_index.wrapping_add(context_count)))<0 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure());
        }
    }else if (index|count|index.wrapping_add(count)|length.wrapping_sub(index).wrapping_sub(count))<0 {
        return Err(native_throwable_sdk::index_out_of_bounds_failure());
    }
    check_owner_paint_software(canvas,paint)?;
    if paint.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    let bidi=rtl.map_or_else(||crate::native_graphics_paint::bidi_flags(paint),|rtl|if rtl{5}else{4});
    borrow(&mut|text|{
        // The primitive-array carrier cannot change its fixed length. This is
        // a native allocation contract, not a new Android range exception.
        let paint=crate::native_graphics_paint::borrow_native(paint)?;
        canvas.with_paint_pixels(&paint, &mut || {
            native_graphics_canvas_draw_text_run(canvas.native_canvas(),text.as_ptr(),text.len() as i32,
                index,count,context_index,context_count,position[0],position[1],bidi,paint.as_ptr(),std::ptr::null_mut());
        })?;
        Ok(())
    })?;
    Ok(())
}
