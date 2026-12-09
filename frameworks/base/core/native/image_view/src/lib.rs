// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ImageView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ImageView XML constructor, Drawable lifetime, and layout.
//! Drawable state/tint/callbacks are the original Framework/HWUI instances.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ConstructorResources,DrawableReference,View,ViewContext,ViewObject};
use crate::native_graphics_drawable::DrawableBorrow;
use crate::native_graphics_matrix_client as native_graphics_matrix;
use crate::native_toolbar::action_menu::ActionMenuPresenter;
use native_system_resources_client::{styleables as r,XmlResourceParser};
use std::{ffi::c_void,sync::{Arc,Mutex,Weak}};
mod layout;
#[cfg(target_os = "android")]
mod sdk;
type Result<T>=std::result::Result<T,CallbackFailure>;
#[derive(Clone,Copy)]
struct Compatibility{adjust_bounds:bool,_correct_stream_density:bool,visibility_dispatch:bool}
static COMPATIBILITY:once_cell::sync::OnceCell<Compatibility>=once_cell::sync::OnceCell::new();
struct Fields{
    // configureBounds and onDraw use this same original Matrix allocation.
    matrix:native_graphics_matrix::Matrix,scale_type:i32,have_frame:bool,use_draw_matrix:bool,
    adjust_bounds:bool,max_width:i32,max_height:i32,
    drawable:Option<DrawableReference>,drawable_width:i32,drawable_height:i32,
    level: Option<i32>,
    tint:Option<native_color_state_list_client::ColorStateList>,blend_mode:Option<i32>,
    has_tint:bool,has_mode:bool,alpha:i32,has_alpha:bool,
    crop_to_padding:bool,baseline:i32,baseline_align_bottom:bool,
    temp_src:native_graphics_matrix::RectF,temp_dst:native_graphics_matrix::RectF,
}
/// Original ImageView allocation with its inherited View and drawable fields.
pub struct ImageView{view:Arc<View>,fields:Mutex<Fields>,compatibility:Compatibility,kind:ImageViewKind}

enum ImageViewKind {
    Image,
    Button,
    OverflowMenuButton(Weak<ActionMenuPresenter>),
}

impl ImageViewKind {
    fn name(&self) -> &'static [u16] {
        match self {
            Self::Image => crate::native_view::declaration_name!("android.widget.ImageView"),
            Self::Button => crate::native_view::declaration_name!("android.widget.ImageButton"),
            Self::OverflowMenuButton(_) => crate::native_view::declaration_name!("android.widget.ActionMenuPresenter$OverflowMenuButton"),
        }
    }
}

struct ImageViewConstructor(Option<Arc<crate::native_view::ApplicationClass>>);

impl crate::native_view::ViewConstructorOverrides for ImageViewConstructor {
    fn application_class(&self) -> Option<Arc<crate::native_view::ApplicationClass>> {
        self.0.clone()
    }

    fn is_frame_layout(&self) -> bool { false }

    unsafe fn set_background(&self, view: &Arc<View>, background: Option<DrawableReference>)
        -> Result<()> {
        view.set_background_drawable(background)
    }

    unsafe fn set_foreground_gravity(&self, view: &Arc<View>, gravity: i32) -> Result<()> {
        view.set_foreground_gravity(gravity)
    }
}

impl ImageView{
    /// ImageView(Context), including a declared subclass calling that exact superconstructor.
    /// # Safety
    /// Call while the same caller's Context and declaring image are independently retained.
    pub unsafe fn new_context(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        name: &[u16], class: Option<Arc<crate::native_view::ApplicationClass>>) -> Result<Arc<Self>> {
        let view = View::new_context_with_class(Some(context.clone()), name, ids, class)?;
        Self::init_image_view(view, context.as_ref(), ImageViewKind::Image)
    }

    /// Original ImageView(Context,attrs) -> styled View -> init -> ImageView
    /// TypedArray suffix. GONE never suppresses this constructor.
    /// # Safety
    /// Same original XML/context/parser caller and complete component source.
    pub unsafe fn new_xml(context:Arc<dyn ViewContext>,ids:&ConstructorResources,
        parser:&mut XmlResourceParser,source_layout:u32)->Result<Arc<Self>>{
        Self::new_styled_with_class(context, &"android.widget.ImageView".to_utf16_vec(),
            ids, Some(parser), source_layout, None)
    }

    /// Original ImageButton XML constructor with imageButtonStyle and explicit focusability.
    /// # Safety
    /// Actual inflater Context, parser and hierarchy stay live on their original owner.
    pub unsafe fn new_image_button_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut XmlResourceParser, source_layout: u32) -> Result<Arc<Self>> {
        let image = Self::new_styled(context, &"android.widget.ImageButton".to_utf16_vec(),
            ids, Some(parser), source_layout, true, 0, None)?;
        image.view.set_focusable(1)?;
        Ok(image)
    }

    /// Original `new ImageButton(context, null, 0, defStyleRes)` used by Toolbar.
    /// # Safety
    /// Context and hierarchy stay live on their original owner.
    pub unsafe fn new_image_button_with_style(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        def_style_attr: u32, def_style_res: u32) -> Result<Arc<Self>> {
        Self::new_button(context, ids, [def_style_attr, def_style_res], ImageViewKind::Button)
    }

    pub(crate) unsafe fn new_overflow_menu_button(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        def_style_attr: u32, presenter: Weak<ActionMenuPresenter>) -> Result<Arc<Self>> {
        Self::new_button(context, ids, [def_style_attr, 0], ImageViewKind::OverflowMenuButton(presenter))
    }

    unsafe fn new_button(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        style: [u32; 2], kind: ImageViewKind) -> Result<Arc<Self>> {
        let methods = ImageViewConstructor(None);
        let view = View::new_styled_with_style_and_overrides(context.clone(), kind.name(), ids,
            None, 0, style, &methods)?;
        let image = Self::init_image_view(view, context.as_ref(), kind)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut values = theme.obtain_styled_attributes_null_classified(&r::IMAGEVIEW, style[0], style[1])?;
        image.view.save_attribute_data_for_styleable()?;
        image.read_xml_attributes(&mut values)?;
        values.recycle_classified()?;
        image.view.set_focusable(1)?;
        Ok(image)
    }

    /// Original two-argument superclass constructor shared by inflated ImageViews and APP
    /// subclasses. The declared class is published before its superclass attribute reads.
    /// # Safety
    /// The caller retains the actual APP class and constructor source through return.
    pub unsafe fn new_styled_with_class(context: Arc<dyn ViewContext>, name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut XmlResourceParser>,
        source_layout: u32, class: Option<Arc<crate::native_view::ApplicationClass>>) -> Result<Arc<Self>> {
        Self::new_styled(context, name, ids, parser, source_layout, false, 0, class)
    }

    unsafe fn new_styled(context: Arc<dyn ViewContext>, name: &[u16],
        ids: &ConstructorResources, mut parser: Option<&mut XmlResourceParser>, source_layout: u32,
        image_button: bool, def_style_res: u32, class: Option<Arc<crate::native_view::ApplicationClass>>) -> Result<Arc<Self>> {
        const IMAGE_BUTTON_STYLE: u32 = 0x0101_0072;
        let style = if image_button { IMAGE_BUTTON_STYLE } else { 0 };
        let methods = ImageViewConstructor(class);
        let view = View::new_styled_with_style_and_overrides(context.clone(), name, ids,
            parser.as_deref_mut(), source_layout, [style, def_style_res], &methods)?;
        let kind = if image_button { ImageViewKind::Button } else { ImageViewKind::Image };
        let image = Self::init_image_view(view, context.as_ref(), kind)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut values = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::IMAGEVIEW, style, def_style_res)?,
            None => theme.obtain_styled_attributes_null_classified(&r::IMAGEVIEW, style, def_style_res)?,
        };
        image.view.save_attribute_data_for_styleable()?;
        image.read_xml_attributes(&mut values)?;
        values.recycle_classified()?;
        Ok(image)
    }

    fn init_image_view(view: Arc<View>, context: &dyn ViewContext, kind: ImageViewKind) -> Result<Arc<Self>> {
        // These are original field initializers, not draw-time temporary state.
        let temp_src=native_graphics_matrix::RectF::default();
        let temp_dst=native_graphics_matrix::RectF::default();
        let matrix=native_graphics_matrix::Matrix::new();
        let compatibility=*COMPATIBILITY.get_or_try_init(||{
            let target=context.application_target_sdk()?;
            Ok::<_,CallbackFailure>(Compatibility{adjust_bounds:target<=17,
                _correct_stream_density:target>23,visibility_dispatch:target<24})
        })?;
        if view.important_for_autofill()==0{view.set_important_for_autofill(2);}
        if view.important_for_content_capture()==0{view.set_important_for_content_capture(1);}
        let image=Arc::new(Self{view,compatibility,kind,fields:Mutex::new(Fields{
            matrix,scale_type:3,have_frame:false,use_draw_matrix:false,adjust_bounds:false,max_width:i32::MAX,max_height:i32::MAX,
            drawable:None,drawable_width:0,drawable_height:0,level:None,tint:None,blend_mode:None,
            has_tint:false,has_mode:false,alpha:255,has_alpha:false,crop_to_padding:false,
            baseline:-1,baseline_align_bottom:false,temp_src:temp_src,temp_dst:temp_dst})});
        let allocation:Arc<dyn ViewObject>=image.clone();image.view.bind_allocation(&allocation);
        Ok(image)
    }

    unsafe fn read_xml_attributes(self: &Arc<Self>, values: &mut native_system_resources_client::ThemedTypedArray)
        -> Result<()> {
        let image = self;
        if let Some(drawable)=crate::native_system_resources::styled_drawable(&values, r::IMAGEVIEW_SRC)?{
            image.set_image_drawable(Some(Arc::new(Mutex::new(drawable))))?;
        }
        let value=values.get_boolean_classified(r::IMAGEVIEW_BASELINEALIGNBOTTOM,false)?;
        image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).baseline_align_bottom=value;
        let value=values.get_dimension_pixel_size(r::IMAGEVIEW_BASELINE,-1)?;
        image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).baseline=value;
        let adjust=values.get_boolean_classified(r::IMAGEVIEW_ADJUSTVIEWBOUNDS,false)?;
        image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).adjust_bounds=adjust;
        if adjust{image.set_scale_type(3)?;}
        let value=values.get_dimension_pixel_size(r::IMAGEVIEW_MAXWIDTH,i32::MAX)?;
        image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max_width=value;
        let value=values.get_dimension_pixel_size(r::IMAGEVIEW_MAXHEIGHT,i32::MAX)?;
        image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max_height=value;
        let index=values.get_int(r::IMAGEVIEW_SCALETYPE,-1)?;
        if index>=0{
            if index>=8{return Err(native_throwable_sdk::array_index_out_of_bounds(index));}
            image.set_scale_type(index)?;
        }
        if values.peek_value_is_some(r::IMAGEVIEW_TINT)?{
            let tint=values.get_color_state_list(r::IMAGEVIEW_TINT)?;
            let old={let mut fields=image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let old=std::mem::replace(&mut fields.tint,tint);fields.has_tint=true;
                fields.blend_mode=Some(9);fields.has_mode=true;old};drop(old);
        }
        if values.peek_value_is_some(r::IMAGEVIEW_TINTMODE)?{
            let value=values.get_int(r::IMAGEVIEW_TINTMODE,-1)?;
            let mut fields=image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.blend_mode=crate::native_graphics_drawable::parse_blend_mode(value,fields.blend_mode);
            fields.has_mode=true;
        }
        image.apply_tint()?;
        let alpha=values.get_int(r::IMAGEVIEW_DRAWABLEALPHA,255)?;
        if alpha!=255{
            {let mut fields=image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.alpha=alpha&255;fields.has_alpha=true;}
            image.apply_alpha()?;image.view.invalidate()?;
        }
        let crop=values.get_boolean_classified(r::IMAGEVIEW_CROPTOPADDING,false)?;
        image.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).crop_to_padding=crop;
        Ok(())
    }
    fn drawable(&self)->Option<DrawableReference>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawable.clone()
    }
    unsafe fn set_scale_type(&self,value:i32)->Result<()>{
        let changed={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.scale_type==value{false}else{fields.scale_type=value;true}};
        if changed{self.view.request_layout()?;self.view.invalidate()?;}Ok(())
    }
    unsafe fn set_image_drawable(&self,drawable:Option<DrawableReference>)->Result<()>{
        let old=self.drawable();
        // Separate SDK projections can retain the same original Drawable allocation.
        if match(&old,&drawable){(None,None)=>true,(Some(a),Some(b))=>raw(a)==raw(b),_=>false}{return Ok(());}
        let (old_width,old_height)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.drawable_width,fields.drawable_height)};
        if let Some(old)=&old{
            with_drawable(old,|old|{old.set_callback(None);Ok(())})?;
            self.view.unschedule_drawable_all(old)?;
            if !self.compatibility.visibility_dispatch&&self.view.is_attached_to_window(){
                with_drawable(old,|old|old.set_visible(false,false))?;
            }
        }
        let retired={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.drawable,drawable.clone())};drop(retired);
        if let Some(drawable)=&drawable{
            let callback:Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback>=self.view.clone();
            with_drawable(drawable,|d|{d.set_callback(Some(callback));Ok(())})?;
            let direction=self.view.layout_direction()?;
            with_drawable(drawable,|d|d.set_layout_direction(direction==1))?;
            if with_drawable(drawable,|d|d.is_stateful())?{
                let state=self.view.drawable_state()?;with_drawable(drawable,|d|d.set_state(state))?;
            }
            let visible=if self.compatibility.visibility_dispatch{self.view.visibility()==0}else{
                self.view.is_attached_to_window()&&self.view.window_visibility()?==0&&self.view.is_shown()?};
            with_drawable(drawable,|d|d.set_visible(visible,true))?;
            let level = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).level;
            if let Some(level) = level {
                with_drawable(drawable, |d| d.set_level(level))?;
            }
            let width=with_drawable(drawable,|d|d.intrinsic_width())?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawable_width=width;
            let height=with_drawable(drawable,|d|d.intrinsic_height())?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drawable_height=height;
            self.apply_tint()?;self.apply_alpha()?;
            self.configure_bounds()?;
        }else{let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.drawable_width= -1;fields.drawable_height= -1;}
        let changed={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            old_width!=fields.drawable_width||old_height!=fields.drawable_height};
        if changed{self.view.request_layout()?;}self.view.invalidate()
    }

    unsafe fn set_image_level(&self, level: i32) -> Result<()> {
        let drawable = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.level = Some(level);
            fields.drawable.clone()
        };
        let Some(drawable) = drawable else { return Ok(()); };
        with_drawable(&drawable, |d| d.set_level(level))?;
        let width = with_drawable(&drawable, |d| d.intrinsic_width())?;
        let height = with_drawable(&drawable, |d| d.intrinsic_height())?;
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let width = if width < 0 { fields.drawable_width } else { width };
            let height = if height < 0 { fields.drawable_height } else { height };
            let changed = fields.drawable_width != width || fields.drawable_height != height;
            fields.drawable_width = width;
            fields.drawable_height = height;
            changed
        };
        if changed { self.view.request_layout()?; }
        Ok(())
    }
    unsafe fn apply_tint(&self)->Result<()>{
        let apply={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.drawable.is_some()&&(fields.has_tint||fields.has_mode)};
        if !apply{return Ok(());}
        let drawable=self.drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        with_drawable(&drawable,|d|d.mutate().map(|_|()))?;
        // All admitted concrete Drawable mutate implementations preserve this
        // allocation. The original field assignment still precedes tint calls.
        let retired={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.drawable.replace(drawable)};drop(retired);
        let has=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_tint;
        if has{let drawable=self.drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let list=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tint.clone();
            with_drawable(&drawable,|d|d.set_tint_list(list))?;}
        let has=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_mode;
        if has{let drawable=self.drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mode=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blend_mode;
            with_drawable(&drawable,|d|d.set_tint_blend_mode(mode))?;}
        let drawable=self.drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if with_drawable(&drawable,|d|d.is_stateful())?{
            let state=self.view.drawable_state()?;with_drawable(&drawable,|d|d.set_state(state))?;
        }Ok(())
    }
    unsafe fn apply_alpha(&self)->Result<()>{
        let (drawable,has,alpha)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.drawable.clone(),fields.has_alpha,fields.alpha)};
        if let Some(drawable)=drawable{if has{with_drawable(&drawable,|d|d.mutate().map(|_|()))?;
            with_drawable(&drawable,|d|d.set_alpha(alpha))?;}}Ok(())
    }
}

impl crate::native_view::ImageViewSuperclass for ImageView {
    fn image_drawable(&self) -> Option<DrawableReference> { self.drawable() }
    unsafe fn set_image_drawable_super(&self, drawable: Option<DrawableReference>) -> Result<()> {
        self.set_image_drawable(drawable)
    }
    unsafe fn set_image_level_super(&self, level: i32) -> Result<()> { self.set_image_level(level) }
    unsafe fn set_image_tint_list_super(&self, tint: Option<native_color_state_list_client::ColorStateList>)
        -> Result<()> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.has_tint = true;
            std::mem::replace(&mut fields.tint, tint)
        };
        drop(retired);
        self.apply_tint()
    }
    unsafe fn set_image_scale_type_super(&self, scale_type: i32) -> Result<()> { self.set_scale_type(scale_type) }
    unsafe fn draw_image_super(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>) -> Result<()> {
        self.draw_image(canvas)
    }
}

impl ViewObject for ImageView{
    #[allow(private_interfaces, reason = "Framework owns the node passed to this override")]
    unsafe fn initialize_accessibility_node(
        &self, node: &mut crate::native_accessibility_node_info::AccessibilityNode,
    ) -> Result<()> {
        unsafe { self.view.initialize_accessibility_node_super(self, node)?; }
        if matches!(self.kind, ImageViewKind::OverflowMenuButton(_)) {
            node.set_property(crate::native_accessibility_node_info::AccessibilityNode::OPENS_POPUP, true);
        }
        Ok(())
    }
    fn accessibility_class_name(&self) -> &'static [u16] {
        match self.kind {
            ImageViewKind::Image =>
                crate::native_view::declaration_name!("android.widget.ImageView"),
            ImageViewKind::Button | ImageViewKind::OverflowMenuButton(_) =>
                crate::native_view::declaration_name!("android.widget.ImageButton"),
        }
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(self.kind.name())
    }
    fn inherited_view(&self)->Arc<View>{self.view.clone()}
    // ImageView extends View, not ViewGroup. Its own parent-issued LayoutParams
    // still remain in the same inherited View fields.
    fn inherited_group(&self)->Option<Arc<crate::native_view::ViewGroup>>{None}
    fn group_layout(&self)->Option<&dyn crate::native_view::ViewGroupLayout>{None}
    fn image_view_superclass(&self) -> Option<&dyn crate::native_view::ImageViewSuperclass> { Some(self) }
    fn on_finish_inflate(&self)->Result<()>{self.view.on_finish_inflate()}
    unsafe fn perform_click(&self) -> Result<bool> {
        if unsafe { self.view.perform_click_super(self)? } {
            return Ok(true);
        }
        let ImageViewKind::OverflowMenuButton(presenter) = &self.kind else { return Ok(false); };
        unsafe { self.view.play_sound_effect(0)?; }
        if let Some(presenter) = presenter.upgrade() {
            unsafe { presenter.show_overflow_menu()?; }
        }
        Ok(true)
    }

    fn on_set_alpha(&self,alpha:i32)->Result<bool>{
        if !matches!(self.kind, ImageViewKind::Image) { return Ok(false); }
        // API34 ImageView has no onSetAlpha override; mViewAlphaScale is final
        // 256. View alpha follows the same View implementation, independently
        // of ImageView's original mAlpha/applyAlpha drawable path above.
        self.view.on_set_alpha(alpha)
    }
    fn resolve_layout_params(&self)->Result<()>{self.view.resolve_layout_params_super()}
    fn has_transient_state(&self)->bool{self.view.has_transient_state()}
    fn get_baseline(&self)->Result<i32>{
        let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.baseline_align_bottom{drop(fields);Ok(self.view.bounds()[3]-self.view.bounds()[1])}else{Ok(fields.baseline)}
    }
    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        self.measure_image(width, height)
    }
    unsafe fn set_frame(&self, left: i32, top: i32, right: i32, bottom: i32) -> Result<bool> {
        let changed = self.view.set_frame_super(self, left, top, right, bottom)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).have_frame = true;
        self.configure_bounds()?;
        if matches!(self.kind, ImageViewKind::OverflowMenuButton(_)) && self.drawable().is_some() {
            if let Some(background) = self.view.background() {
                let width = self.view.width();
                let height = self.view.height();
                let half_edge = width.max(height) / 2;
                let [left, top, right, bottom] = self.view.padding();
                let center_x = width.wrapping_add(left).wrapping_sub(right) / 2;
                let center_y = height.wrapping_add(top).wrapping_sub(bottom) / 2;
                let bounds = crate::native_rect::Rect {
                    left: center_x.wrapping_sub(half_edge),
                    top: center_y.wrapping_sub(half_edge),
                    right: center_x.wrapping_add(half_edge),
                    bottom: center_y.wrapping_add(half_edge),
                };
                with_drawable(&background, |drawable| drawable.set_hotspot_bounds(bounds))?;
            }
        }
        Ok(changed)
    }
    unsafe fn on_draw(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>) -> Result<()> {
        if let Some(result) = self.view.application_class().and_then(|class| class.on_draw(&self.view, canvas)) {
            return result;
        }
        self.draw_image(canvas)
    }
    unsafe fn verify_drawable(&self,who:*const c_void)->Result<bool>{
        if let Some(result)=self.view.application_class().and_then(|class|class.verify_drawable(&self.view,who)){return result;}
        Ok(self.drawable().as_ref().map_or(false,|drawable|raw(drawable)==who)||self.view.verify_drawable(who))
    }
    unsafe fn invalidate_drawable(&self,who:*const c_void)->Result<()>{
        if self.drawable().as_ref().map_or(false,|drawable|raw(drawable)==who){
            self.view.invalidate_verified_drawable(who)
        }else{self.view.invalidate_drawable_super(who)}
    }
    unsafe fn drawable_state_changed(&self,source:Option<&crate::native_view::ViewReadLoan<'_>>)->Result<()>{
        self.view.drawable_state_changed_super(self,source)?;
        if let Some(drawable)=self.drawable(){if with_drawable(&drawable,|d|d.is_stateful())?{
            let state=self.view.drawable_state_in_source(source)?;
            if with_drawable(&drawable,|d|d.set_state(state))?{self.invalidate_drawable(raw(&drawable))?;}
        }}Ok(())
    }
    unsafe fn on_visibility_aggregated(&self,visible:bool)->Result<()>{
        self.view.on_visibility_aggregated_super(self,visible)?;
        if !self.compatibility.visibility_dispatch{if let Some(drawable)=self.drawable(){
            with_drawable(&drawable,|d|d.set_visible(visible,false))?;}}
        Ok(())
    }
    unsafe fn jump_drawables_to_current_state(&self,source:Option<&crate::native_view::ViewReadLoan<'_>>)->Result<()>{
        <View as ViewObject>::jump_drawables_to_current_state(self.view.as_ref(),source)?;
        // Original ImageView override: read the current mDrawable only after
        // super returns; retain the same drawable through its jump/CF release.
        if let Some(drawable)=self.drawable(){
            with_drawable(&drawable,|d|d.jump_to_current_state())?;
        }
        Ok(())
    }
    unsafe fn on_attached_to_window_in_read(&self,read:&crate::native_view::ViewReadLoan<'_>)->Result<()>{
        self.view.on_attached_to_window_super(self,read)?;
        if self.compatibility.visibility_dispatch{if let Some(drawable)=self.drawable(){
            with_drawable(&drawable,|d|d.set_visible(self.view.visibility()==0,false))?;}}
        Ok(())
    }
    unsafe fn on_detached_from_window(&self)->Result<()>{
        // Original View.onDetachedFromWindow public super is empty.
        if self.compatibility.visibility_dispatch{if let Some(drawable)=self.drawable(){
            with_drawable(&drawable,|d|d.set_visible(false,false))?;}}
        Ok(())
    }
}
fn raw(drawable:&DrawableReference)->*const c_void{
    drawable.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle()
}
fn with_drawable<T>(drawable:&DrawableReference,body:impl FnOnce(&DrawableBorrow<'_>)->Result<T>)->Result<T>{
    unsafe{body(&crate::native_graphics_drawable::borrow_instance(raw(drawable)))}
}
