// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original scrollbar owns its popup and listener; its RV/self bindings are
//! reverse weak edges. Every actual callback accepts that same View.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{views::declared_view::DeclaredClass,
    all_apps::all_apps_recycler_view};
use native_handler_runtime::CallbackFailure;
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{ConstructorContext,View,ViewCallback,ViewCallbacks,ViewClass,ViewOverrides,ViewResult,ViewMember,ViewWeak};
use native_graphics_paint_client::Paint;
use native_androidx_recyclerview::scroll_listener::{Listener,OnScrollListener};
use native_system_resources_client::{XmlParserSdkView,XmlResourceParser};
use std::{cell::{Cell,RefCell},rc::Rc};

pub struct RecyclerViewFastScroller{
    view:RefCell<Option<ViewWeak<Self>>>,
    popup:RefCell<Option<ViewMember>>,rv:RefCell<Option<ViewWeak>>,listener:RefCell<Option<Rc<Listener>>>,
    track_paint:RefCell<Option<Paint>>,thumb_paint:RefCell<Option<Rc<RefCell<Paint>>>>,
    min_width:Cell<i32>,max_width:Cell<i32>,thumb_padding:Cell<i32>,thumb_height:Cell<i32>,
    width:Cell<i32>,dy:Cell<i32>,delta_threshold:Cell<f32>,left_offset_touch:Cell<f32>,
    config:RefCell<Option<native_view_configuration_client::ViewConfiguration>>,
    thumb_offset_y:Cell<i32>,is_dragging:Cell<bool>,is_thumb_detached:Cell<bool>,can_thumb_detach:Cell<bool>,
    touch_offset_y: Cell<i32>, last_touch_y: Cell<i32>, ignore_drag_gesture: Cell<bool>,
    popup_visible:Cell<bool>,popup_section_name:RefCell<Option<Vec<u16>>>,system_gesture_insets:Cell<Option<[i32;4]>>,
    thumb_bounds:Cell<[f32;4]>,thumb_draw_offset:Cell<[i32;2]>,
}
pub(crate) static CLASS: ViewClass<RecyclerViewFastScroller> = ViewClass::new();
impl DeclaredClass for RecyclerViewFastScroller{const NAME:&'static str="com.android.launcher3.views.RecyclerViewFastScroller";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl RecyclerViewFastScroller{
    pub fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32)->Result<ViewResult,CallbackFailure>{
        if style!=0{return Err(crate::boundary("selected nonzero FastScroller style requires View's three-argument SDK constructor"));}
        let fields=Self{view:RefCell::new(None),popup:RefCell::new(None),rv:RefCell::new(None),listener:RefCell::new(None),
            track_paint:RefCell::new(None),thumb_paint:RefCell::new(None),min_width:Cell::new(0),max_width:Cell::new(0),thumb_padding:Cell::new(0),thumb_height:Cell::new(0),
            width:Cell::new(0),dy:Cell::new(0),delta_threshold:Cell::new(0.0),left_offset_touch:Cell::new(0.0),config:RefCell::new(None),thumb_offset_y:Cell::new(0),
            is_dragging:Cell::new(false),is_thumb_detached:Cell::new(false),can_thumb_detach:Cell::new(false),popup_visible:Cell::new(false),popup_section_name:RefCell::new(None),
            touch_offset_y: Cell::new(0), last_touch_y: Cell::new(0), ignore_drag_gesture: Cell::new(false),
            system_gesture_insets:Cell::new(None),thumb_bounds:Cell::new([0.0;4]),thumb_draw_offset:Cell::new([0;2])};
        // View(Context,attrs) itself delegates to View(Context,attrs,0): the
        // actual XML/three-arg-zero path keeps that same constructor body.
        let declaration = CLASS.declare::<ScrollerCallbacks>(fields, Self::NAME).with_overlapping_rendering(false);
        let original = View::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let original = CLASS.own(original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = original.fields();
        *this.view.borrow_mut() = Some(original.downgrade()?);
        let mut track=Paint::new(0)?;
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        track.set_color(crate::graphics::graphics_utils::attr_color(&theme,crate::r::ATTR_TEXTCOLORPRIMARY)? as u32);
        track.set_alpha(30)?;*this.track_paint.borrow_mut()=Some(track);
        let mut thumb=Paint::new(0)?;thumb.set_anti_alias(true);
        thumb.set_color(crate::graphics::graphics_utils::attr_color(&theme,crate::r::ATTR_COLORACCENT)? as u32);thumb.set_fill_style();
        *this.thumb_paint.borrow_mut()=Some(Rc::new(RefCell::new(thumb)));
        let resources=original.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let minimum=resources.dimension(crate::r::DIMEN_FASTSCROLL_TRACK_MIN_WIDTH).map_err(|error|error.into_callback_failure())?;
        this.min_width.set(minimum);this.width.set(minimum);
        this.max_width.set(resources.dimension(crate::r::DIMEN_FASTSCROLL_TRACK_MAX_WIDTH).map_err(|error|error.into_callback_failure())?);
        this.thumb_padding.set(resources.dimension(crate::r::DIMEN_FASTSCROLL_THUMB_PADDING).map_err(|error|error.into_callback_failure())?);
        this.thumb_height.set(resources.dimension(crate::r::DIMEN_FASTSCROLL_THUMB_HEIGHT).map_err(|error|error.into_callback_failure())?);
        *this.config.borrow_mut()=Some(native_view_configuration_client::ViewConfiguration::get(context)?);
        this.delta_threshold.set(resources.display_metrics()?.density()*4.0);
        this.left_offset_touch.set(resources.display_metrics()?.density()*5.0);
        let mut parser=attrs.map(|value|XmlResourceParser::from_sdk_view(value.clone())
            .map_err(|_|crate::boundary("same scrollbar XML parser issuer required"))).transpose()?;
        let mut array=match parser.as_mut(){Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&crate::r::RECYCLERVIEWFASTSCROLLER,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&crate::r::RECYCLERVIEWFASTSCROLLER,style as u32,0)?};
        this.can_thumb_detach.set(array.get_boolean_classified(crate::r::RECYCLERVIEWFASTSCROLLER_CANTHUMBDETACH,false)?);array.recycle_classified()?;
        Ok(original.into_result())
    }
    /// Select only the actual receiver, after releasing its field borrow.
    fn with_view_field<R>(&self,popup:bool,
        call:impl FnOnce(&ViewResult)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        let target=if popup{
            let member=self.popup.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            member.rooted()?
        }else{
            let weak=self.rv.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            weak.rooted()?
        };
        call(&target)
    }
    /// A real scroll callback already holds an independent RV. Re-read mRv;
    /// reuse that exact Full or independently accept a reentrant replacement.
    fn callback_rv(&self,accepted:&ViewResult)->Result<ViewResult,CallbackFailure>{
        let current=self.rv.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if current.identity()==accepted.member().identity(){
            current.result_in_source(accepted.view())
        }else{current.rooted()}
    }
    pub unsafe fn set_popup_view(&self,popup:Option<&ViewResult>,source:&View)->Result<(),CallbackFailure>{
        // Java checkcast is at the caller. Assignment precedes new Drawable and
        // dereferencing mPopupView, including the original null failure prefix.
        let old=self.popup.replace(popup.map(|view|view.member().clone()));drop(old);
        // Assignment has no Java callback; its immediately following receiver
        // read is this same accepted input. Evaluate arguments before the NPE.
        let receiver=popup;
        let paint=self.thumb_paint.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources=source.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rtl=crate::utilities::Utilities::is_rtl(&resources)?;
        let drawable=crate::graphics::fast_scroll_thumb_drawable::new(paint,rtl)?;
        let popup=receiver.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        popup.view().set_background(Some(&drawable))
    }
    pub fn set_recycler_view(&self,rv:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let old_rv=self.rv.borrow().clone();let old_listener=self.listener.borrow().clone();
        if let (Some(old),Some(listener))=(old_rv,old_listener){
            let original=old.rooted()?;
            all_apps_recycler_view::with_base(&original, |base| {
                base.recycler()?.remove_on_scroll_listener(&listener);
                Ok(())
            })?;
        }
        let old=self.rv.replace(rv.map(|view|view.weak_binding()).transpose()?);drop(old);
        // The Java receiver is read after mRv assignment, before evaluating
        // the new listener argument. Retain the caller's original Full result.
        let receiver=rv;
        let weak=self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let listener=Listener::new(Rc::new(ScrollListener{scrollbar:weak}));
        // Java assigns mOnScrollListener while evaluating the argument, before
        // addOnScrollListener's null-receiver check and invocation.
        let old=self.listener.replace(Some(listener.clone()));drop(old);
        let rv=receiver.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        all_apps_recycler_view::with_base(rv, |base| base.recycler()?.add_on_scroll_listener(&listener))?;
        Ok(())
    }
    pub fn reattach_thumb_to_scroll(&self){self.is_thumb_detached.set(false);}
    pub(crate) fn end_fast_scrolling(&self) -> Result<(), CallbackFailure> {
        self.with_view_field(false, |recycler| all_apps_recycler_view::with_base(recycler,
            |fields| fields.on_fast_scroll_completed()))?;
        self.touch_offset_y.set(0);
        self.last_touch_y.set(0);
        self.ignore_drag_gesture.set(false);
        if self.is_dragging.replace(false) {
            return Err(crate::boundary("All Apps fast scroll popup and thumb animation"));
        }
        Ok(())
    }
    pub fn thumb_offset_y(&self)->i32{self.thumb_offset_y.get()}
    pub fn thumb_height(&self)->i32{self.thumb_height.get()}
    pub fn is_dragging_thumb(&self)->bool{self.is_dragging.get()}
    pub fn is_thumb_detached(&self)->bool{self.is_thumb_detached.get()}
    pub fn set_thumb_offset_y(&self,y:i32,source:&View)->Result<(),CallbackFailure>{
        if self.thumb_offset_y.get()==y{return Ok(());}self.update_popup_y(y,source)?;self.thumb_offset_y.set(y);source.invalidate()
    }
    fn update_popup_y(&self,y:i32,source:&View)->Result<(),CallbackFailure>{
        let height=self.with_view_field(true,|popup|Ok(popup.view().geometry()?[1]))?;
        let top=self.with_view_field(false,|rv|all_apps_recycler_view::with_base(rv,|base|base.scroll_bar_top(rv.view())))?;
        let radius=self.width.get().wrapping_add(self.thumb_padding.get()).wrapping_add(self.thumb_padding.get()) as f32;
        let proposed=top.wrapping_add(y)as f32+radius/2.0-height as f32/2.0;
        let self_top=source.bounds()?[1];
        let maximum=self_top.wrapping_add(self.with_view_field(false,|rv|all_apps_recycler_view::with_base(rv,|base|base.scroll_bar_top(rv.view())))?)
            .wrapping_add(self.with_view_field(false,|rv|all_apps_recycler_view::with_base(rv,|base|base.scrollbar_track_height(rv.view())))?).wrapping_sub(height)as f32;
        // Utilities.boundToRange uses Math.max(min, Math.min(value,max)).
        let top=native_java_math_sdk::max_float(0.0,native_java_math_sdk::min_float(proposed,maximum));
        self.with_view_field(true,|popup|popup.view().set_translation_y(top))
    }
    unsafe fn on_draw(&self,canvas:&native_canvas_sdk::Canvas,source:&View)->Result<(),CallbackFailure>{
        if self.thumb_offset_y.get()<0||self.rv.borrow().is_none(){return Ok(());}
        let saved=canvas.save()?;let width=source.geometry()?[0];
        let top=self.with_view_field(false,|rv|all_apps_recycler_view::with_base(rv,|base|base.scroll_bar_top(rv.view())))?;
        canvas.translate(width.wrapping_div(2)as f32,top as f32)?;
        // The second getWidth/mRv.getScrollBarTop is a separate original read,
        // after translate; callbacks must not pin it to the earlier RV/value.
        let width=source.geometry()?[0];
        let top=self.with_view_field(false,|rv|all_apps_recycler_view::with_base(rv,|base|base.scroll_bar_top(rv.view())))?;
        self.thumb_draw_offset.set([width.wrapping_div(2),top]);
        let mut half_width=self.width.get().wrapping_div(2)as f32;
        let track_height=self.with_view_field(false,|rv|all_apps_recycler_view::with_base(rv,|base|base.scrollbar_track_height(rv.view())))?;
        canvas.draw_round_rect(Some([-half_width,0.0,half_width,track_height as f32]),self.width.get()as f32,self.width.get()as f32,self.track_paint.borrow().as_ref())?;
        canvas.translate(0.0,self.thumb_offset_y.get()as f32)?;
        let mut offset=self.thumb_draw_offset.get();offset[1]=offset[1].wrapping_add(self.thumb_offset_y.get());self.thumb_draw_offset.set(offset);
        half_width+=self.thumb_padding.get()as f32;let radius=self.width.get().wrapping_add(self.thumb_padding.get()).wrapping_add(self.thumb_padding.get())as f32;
        let bounds=[-half_width,0.0,half_width,self.thumb_height.get()as f32];self.thumb_bounds.set(bounds);
        let paint=self.thumb_paint.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        canvas.draw_round_rect(Some(bounds),radius,radius,Some(&paint.borrow()))?;
        if crate::utilities::Utilities::get()?.atleast_q{
            let left=native_java_math_sdk::floor(bounds[0]as f64)as i32;let top=native_java_math_sdk::floor(bounds[1]as f64)as i32;
            let right=native_java_math_sdk::ceil(bounds[2]as f64)as i32;let bottom=native_java_math_sdk::ceil(bounds[3]as f64)as i32;
            let mut rectangle=[left.wrapping_add(offset[0]),top.wrapping_add(offset[1]),right.wrapping_add(offset[0]),bottom.wrapping_add(offset[1])];
            if let Some(insets)=self.system_gesture_insets.get(){rectangle[0]=rectangle[2].wrapping_sub(insets[2]);}
            let shared=crate::image::class_fields()?.fast_scroller_exclusion_rect()?;
            shared.set(rectangle)?;
            source.set_system_gesture_exclusion_rects(Some(&[Some(&shared)]))?;
        }
        canvas.restore_to_count(saved)
    }
}
struct ScrollListener { scrollbar: ViewWeak<RecyclerViewFastScroller> }
impl OnScrollListener for ScrollListener {
    fn on_scrolled(&self, accepted: &ViewResult, _dx: i32, dy: i32) -> Result<(), CallbackFailure> {
        let bar = self.scrollbar.upgrade(&accepted.view().owner())?;
        bar.fields().dy.set(dy);
        let rv = bar.fields().callback_rv(accepted)?;
        all_apps_recycler_view::with_base(&rv, |base| base.on_update_scrollbar(dy, rv.view()))
    }
}
struct ScrollerCallbacks;

impl ViewOverrides<RecyclerViewFastScroller> for ScrollerCallbacks {
    const CALLBACKS: ViewCallbacks<RecyclerViewFastScroller> = ViewCallbacks {
        on_draw: Some(|entry, canvas| unsafe { entry.fields().on_draw(canvas, entry.view()) }),
        on_apply_window_insets: Some(apply_insets),
        ..ViewCallbacks::INHERITED
    };
}

fn apply_insets(entry: ViewCallback<'_, RecyclerViewFastScroller>, input: Option<&WindowInsetsValue>)
    -> Result<Option<WindowInsetsValue>, CallbackFailure> {
    if crate::utilities::Utilities::get()?.atleast_q {
        let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let insets = native_context_sdk::WindowInsets::borrowed(input).get_insets(16)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        entry.fields().system_gesture_insets.set(Some(insets.values()));
    }
    entry.view().on_apply_window_insets_super(input)
}
