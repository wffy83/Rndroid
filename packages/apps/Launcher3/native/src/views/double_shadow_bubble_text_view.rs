// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original workspace icon subclass on the SAME TextView/declaring allocation.
//! ShadowInfo is this object's six final style values, not another Paint/View.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{bubble_text_view::{BubbleCallbacks, BubbleFields, BubbleTextView, BUBBLE_BASE},
    launcher::Launcher};
use native_handler_runtime::CallbackFailure;
use native_text_view_client::TextView;
use native_view_client::{ConstructorContext, View, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::RefCell, rc::Weak};

pub struct DoubleShadowBubbleTextView{
    base:BubbleTextView,
    // Java leaves mShadowInfo null during the original super constructor.
    shadow:RefCell<Option<ShadowInfo>>,
}
static CLASS: ViewClass<DoubleShadowBubbleTextView> = ViewClass::new();

impl BubbleFields for DoubleShadowBubbleTextView {
    fn class() -> &'static ViewClass<Self> { &CLASS }
    fn bubble(&self) -> &BubbleTextView { &self.base }
}

struct ShadowCallbacks;
impl ViewOverrides<DoubleShadowBubbleTextView> for ShadowCallbacks {
    const CALLBACKS: ViewCallbacks<DoubleShadowBubbleTextView> = ViewCallbacks {
        on_draw: Some(|receiver, canvas| unsafe { receiver.fields().draw(receiver.view(), canvas) }),
        ..BubbleCallbacks::<DoubleShadowBubbleTextView>::CALLBACKS
    };
}

impl DoubleShadowBubbleTextView {
    pub(crate) const NAME: &'static str = "com.android.launcher3.views.DoubleShadowBubbleTextView";

    /// Original styled constructor, applying ShadowInfo after the same inherited body.
    pub fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        style: i32,
        activity: Weak<Launcher>,
    ) -> Result<ViewResult, CallbackFailure> {
        let fields = Self { base: BubbleTextView::new_base(&activity)?, shadow: RefCell::new(None) };
        let declaration = CLASS.declare::<ShadowCallbacks>(fields, Self::NAME)
            .with_interfaces(&BUBBLE_BASE, &BubbleCallbacks::<Self>::PROJECTION);
        let result = TextView::new_styled_subclass(context, attrs, style, &Self::NAME.to_utf16_vec(), declaration)?;
        {
            let view = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let fields = view.fields();
            fields.base.finish_construction(&result, context, attrs, style, activity)?;
            let shadow = ShadowInfo::new(context, attrs, style)?;
            *fields.shadow.borrow_mut() = Some(shadow);
            TextView::set_shadow_layer(view.view(), shadow.ambient_blur, 0.0, 0.0, shadow.ambient_color)?;
        }
        Ok(result)
    }
    unsafe fn draw(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        let shadow=self.shadow.borrow().as_ref().copied()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if shadow.skip_double_shadow(view)?{
            return unsafe { self.base.draw(view,canvas) };
        }
        let alpha=TextView::current_text_color(view)?>>24;
        TextView::paint(view)?.set_shadow_layer(shadow.ambient_blur,0.0,0.0,
            text_shadow_color(shadow.ambient_color,alpha))?;
        self.base.draw_without_dot(view,canvas)?;
        let _save=canvas.save()?;
        // Preserve Java's left/top/right/bottom operand order. In particular,
        // getExtendedPaddingTop may create the actual Layout before later reads.
        let left=view.scroll()?[0];
        let top=view.scroll()?[1].wrapping_add(TextView::extended_padding_top(view)?);
        let right=view.scroll()?[0].wrapping_add(view.geometry()?[0]);
        let bottom=view.scroll()?[1].wrapping_add(view.geometry()?[1]);
        let _nonempty=canvas.clip_rect(left,top,right,bottom)?;
        TextView::paint(view)?.set_shadow_layer(shadow.key_blur,shadow.key_x,shadow.key_y,
            text_shadow_color(shadow.key_color,alpha))?;
        self.base.draw_without_dot(view,canvas)?;
        // The original has no finally: a failed clip/draw does not restore or
        // draw the dot. Its completed Canvas/class source follows the real CF.
        canvas.restore()?;
        unsafe { self.base.draw_dot_if_necessary(view,canvas) }
    }
}
#[derive(Clone,Copy)]
struct ShadowInfo{
    ambient_blur:f32,ambient_color:u32,key_blur:f32,key_x:f32,key_y:f32,key_color:u32,
}
impl ShadowInfo{
    fn new(context:&ConstructorContext,
        attrs:Option<&native_system_resources_client::XmlParserSdkView>,style:i32)->Result<Self,CallbackFailure>{
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=attrs.map(|attrs|native_system_resources_client::XmlResourceParser::from_sdk_view(attrs.clone()))
            .transpose().map_err(|_|crate::boundary("DoubleShadowBubbleTextView has no original AttributeSet"))?;
        let mut array=match parser.as_mut(){
            Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&crate::r::SHADOWINFO,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&crate::r::SHADOWINFO,style as u32,0)?,
        };
        let value=Self{
            ambient_blur:array.get_dimension_pixel_size(crate::r::SHADOWINFO_AMBIENTSHADOWBLUR,0)? as f32,
            ambient_color:array.get_color(crate::r::SHADOWINFO_AMBIENTSHADOWCOLOR,0)? as u32,
            key_blur:array.get_dimension_pixel_size(crate::r::SHADOWINFO_KEYSHADOWBLUR,0)? as f32,
            key_x:array.get_dimension_pixel_size(crate::r::SHADOWINFO_KEYSHADOWOFFSETX,0)? as f32,
            key_y:array.get_dimension_pixel_size(crate::r::SHADOWINFO_KEYSHADOWOFFSETY,0)? as f32,
            key_color:array.get_color(crate::r::SHADOWINFO_KEYSHADOWCOLOR,0)? as u32,
        };
        array.recycle_classified()?;
        Ok(value)
    }
    fn skip_double_shadow(&self,view:&View)->Result<bool,CallbackFailure>{
        let text_alpha=TextView::current_text_color(view)?>>24;
        let key_alpha=self.key_color>>24;
        let ambient_alpha=self.ambient_color>>24;
        if text_alpha==0||(key_alpha==0&&ambient_alpha==0){
            TextView::paint(view)?.clear_shadow_layer()?;
            Ok(true)
        }else if ambient_alpha>0&&key_alpha==0{
            TextView::paint(view)?.set_shadow_layer(self.ambient_blur,0.0,0.0,
                text_shadow_color(self.ambient_color,text_alpha))?;
            Ok(true)
        }else if key_alpha>0&&ambient_alpha==0{
            TextView::paint(view)?.set_shadow_layer(self.key_blur,self.key_x,self.key_y,
                text_shadow_color(self.key_color,text_alpha))?;
            Ok(true)
        }else{Ok(false)}
    }
}
fn text_shadow_color(color:u32,text_alpha:u32)->u32{
    let alpha=native_java_math_sdk::round_float(((color>>24)*text_alpha) as f32/255.0).clamp(0,255);
    (color&0x00ff_ffff)|((alpha as u32)<<24)
}
