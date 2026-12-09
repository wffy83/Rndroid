// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original selected PageIndicatorDots on its SAME Framework View allocation.
//! Normal marker/scroll/fade use the original shared ObjectAnimator and same
//! View root. Entry animation is not selected by initial normal Home layout.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher::Launcher,views::declared_view::DeclaredClass};
use native_value_animator_client::{AnimationListener, ValueAnimator, ValueListener};
use native_canvas_sdk::Canvas;
use native_graphics_paint_client::Paint;
use native_handler_runtime::RunnableAction;
use native_handler_runtime::{CallbackFailure,CallbackToken,Handler,Looper};
use native_view_client::{ConstructorContext,OutlineAction,OwnedView,ScopedViewResult,View,ViewCallbacks,ViewClass,ViewOverrides,ViewResult,ViewWeak};
use once_cell::sync::OnceCell;
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::Mutex};

struct Statics{fade_delay:i32,gap_factor:i32,temp_rect:Mutex<[f32;4]>}
pub struct PageIndicatorDotsClassFields{values:OnceCell<Statics>}
impl PageIndicatorDotsClassFields{
    pub fn new()->Self{Self{values:OnceCell::new()}}
    fn get(&self,application:&native_application_client::InwardApplicationContext)->Result<&Statics,CallbackFailure>{
        self.values.get_or_try_init(||{
            let fade_delay=native_view_configuration_client::ViewConfiguration::scroll_default_delay();
            let gap_factor=if crate::config::feature_flags::FeatureFlags::show_dot_pagination(application)?{4}else{3};
            // Original private sTempRect is one shared, non-escaping RectF value
            // object. Its four data fields are passed by value to Canvas/Outline.
            Ok(Statics{fade_delay,gap_factor,temp_rect:Mutex::new([0.0;4])})
        })
    }
}
pub struct PageIndicatorDots{
    application:native_application_client::InwardApplicationContext,
    original_view: RefCell<Option<ViewWeak<PageIndicatorDots>>>,
    handler:RefCell<Option<Handler>>,hide_runnable:RefCell<Option<Rc<HideRunnable>>>,
    paint:RefCell<Option<Paint>>,dot_radius:Cell<f32>,circle_gap:Cell<f32>,is_rtl:Cell<bool>,
    num_pages:Cell<i32>,active_page:Cell<i32>,total_scroll:Cell<i32>,should_auto_hide:Cell<bool>,to_alpha:Cell<i32>,
    current_position:Cell<f32>,final_position:Cell<f32>,
    animator:RefCell<Option<native_value_animator_client::ObjectAnimator>>,
    alpha_animator:RefCell<Option<native_value_animator_client::ObjectAnimator>>,
    entry_radius_factors:RefCell<Option<Vec<f32>>>,
}
static CLASS: ViewClass<PageIndicatorDots> = ViewClass::new();

impl DeclaredClass for PageIndicatorDots{
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
    const NAME:&'static str="com.android.launcher3.pageindicators.PageIndicatorDots";

}
impl PageIndicatorDots{
    unsafe fn set_insets(&self,_view:&View,_insets:[i32;4])->Result<(),CallbackFailure>{Ok(())}

    /// # Safety
    /// Same MAIN XML Context, enclosing Activity and independently resident image.
    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&native_system_resources_client::XmlParserSdkView>,
        activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let activity=activity.upgrade().ok_or_else(||crate::boundary("PageIndicatorDots lost its original Activity"))?;
        let application=activity.application_context().clone();
        crate::image::class_fields()?.page_indicator_dots_fields.get(&application)?;
        let fields=Self{application,original_view:RefCell::new(None),
            handler:RefCell::new(None),hide_runnable:RefCell::new(None),paint:RefCell::new(None),
            dot_radius:Cell::new(0.0),circle_gap:Cell::new(0.0),is_rtl:Cell::new(false),
            num_pages:Cell::new(0),active_page:Cell::new(0),total_scroll:Cell::new(0),should_auto_hide:Cell::new(false),
            to_alpha:Cell::new(0),current_position:Cell::new(0.0),final_position:Cell::new(0.0),
            animator:RefCell::new(None),alpha_animator:RefCell::new(None),entry_radius_factors:RefCell::new(None)};
        let declaration = CLASS.declare::<Self>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let view = View::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let declared = CLASS.borrow(&view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = declared.fields();
        let weak = declared.downgrade()?;
        let old = this.original_view.replace(Some(weak.clone()));
        drop(old);
        // Original Handler field initializer precedes Paint/body initialization.
        let queue=Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old=this.handler.replace(Some(Handler::new_on_queue(Some(&queue))?));drop(old);
        let hide=Rc::new(HideRunnable{view:weak.clone(),token:CallbackToken::new()});
        let old=this.hide_runnable.replace(Some(hide));drop(old);
        let old=this.paint.replace(Some(Paint::new(1)?));drop(old);
        this.with_paint(|paint|{paint.set_fill_style();Ok(())})?;
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color=crate::graphics::graphics_utils::attr_color(&theme,crate::r::FOLDERPAGINATIONCOLOR)?;
        this.with_paint(|paint|{paint.set_color(color as u32);Ok(())})?;
        let resource=if this.show_dots()?{crate::r::PAGE_INDICATOR_DOT_SIZE_V2}else{crate::r::PAGE_INDICATOR_DOT_SIZE};
        let radius=view.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .dimension_float(resource).map_err(|error|error.into_callback_failure())?/2.0;
        this.dot_radius.set(radius);
        let fields=crate::image::class_fields()?;
        this.circle_gap.set(fields.page_indicator_dots_fields.get(&this.application)?.gap_factor as f32*radius);
        let provider = Rc::new(DotOutline { view: weak.clone() });
        view.view().set_outline_action(Some(provider), Some(&weak.erase()))?;
        this.is_rtl.set(crate::utilities::Utilities::is_rtl(&view.view().resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?);
        Ok(view)
    }
    fn show_dots(&self)->Result<bool,CallbackFailure>{
        crate::config::feature_flags::FeatureFlags::show_dot_pagination(&self.application)
    }
    fn with_paint<T>(&self,call:impl FnOnce(&mut Paint)->Result<T,CallbackFailure>)->Result<T,CallbackFailure>{
        let mut field=self.paint.borrow_mut();call(field.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    fn handler(&self)->Result<Handler,CallbackFailure>{self.handler.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn rooted(&self) -> Result<ViewResult, CallbackFailure> {
        let view = self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.rooted()
    }
    pub fn set_markers_count(&self,view:&View,count:i32)->Result<(),CallbackFailure>{self.num_pages.set(count);view.request_layout()}
    pub fn set_active_marker(&self,page:i32){if self.active_page.get()!=page{self.active_page.set(page);}}
    pub fn set_paint_color(&self,color:i32)->Result<(),CallbackFailure>{self.with_paint(|paint|{paint.set_color(color as u32);Ok(())})}
    pub unsafe fn set_should_auto_hide(&self,should:bool)->Result<(),CallbackFailure>{
        self.should_auto_hide.set(should&&self.show_dots()?);
        if should&&self.with_paint(|paint|Ok(paint.alpha()))?>0{unsafe { self.hide_after_delay() }?;}
        else if !should{self.handler()?.remove_callbacks_and_messages(None).map_err(CallbackFailure::new)?;}
        Ok(())
    }
    unsafe fn hide_after_delay(&self)->Result<(),CallbackFailure>{
        self.handler()?.remove_callbacks_and_messages(None).map_err(CallbackFailure::new)?;
        let runnable=self.hide_runnable.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields=crate::image::class_fields()?;
        let delay=fields.page_indicator_dots_fields.get(&self.application)?.fade_delay as i64;
        let root=self.rooted()?;
        let token = runnable.token;
        let _accepted = self.handler()?.post_delayed_local(runnable, token, delay, &root.shared_callback_source())?;
        Ok(())
    }
    fn animate_pagination_to_alpha(&self,alpha:i32)->Result<(),CallbackFailure>{
        if alpha==self.to_alpha.get(){return Ok(());}
        let previous=self.alpha_animator.borrow().clone();
        if let Some(old)=previous{old.as_value_animator().cancel()?;}
        let weak=self.property_weak()?;let root=self.rooted()?;
        let name:Vec<u16>="pagination_alpha".to_utf16_vec();
        let property = native_value_animator_client::IntProperty::from_rc_target(Some(&name),
            root.view().as_reference().as_ptr() as usize,
            move || acquire_property_target(&weak),
            |target| target.fields().paint.borrow().as_ref()
                .map(Paint::alpha).ok_or_else(native_throwable_sdk::null_pointer_failure),
            |target, alpha| {
                target.fields().with_paint(|paint| paint.set_alpha(alpha))?;
                target.view().invalidate()
            });
        let animator=native_value_animator_client::ObjectAnimator::of_int(property,&[alpha])?;
        let old=self.alpha_animator.replace(Some(animator.clone()));drop(old);
        animator.set_duration(if alpha<self.to_alpha.get(){167}else{83})?;
        let listener=Rc::new(AlphaListener{view:self.original_view.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?});
        animator.as_value_animator().add_listener(ValueListener::local(listener))?;
        animator.start(root.view().as_reference(),self.application.source_binding())?;
        self.to_alpha.set(alpha);Ok(())
    }
    fn animate_to_position(&self,position:f32)->Result<(),CallbackFailure>{
        self.final_position.set(position);
        if native_java_math_sdk::abs_float(self.current_position.get()-self.final_position.get())<0.1{
            self.current_position.set(self.final_position.get());}
        let no_animator=self.animator.borrow().is_none();
        if no_animator&&!float_equals(self.current_position.get(),self.final_position.get()){
            let position=if self.current_position.get()>self.final_position.get(){self.current_position.get()-0.5}
                else{self.current_position.get()+0.5};
            let weak=self.property_weak()?;let root=self.rooted()?;
            let name:Vec<u16>="current_position".to_utf16_vec();
            let property = native_value_animator_client::FloatProperty::from_rc_target(Some(&name),
                root.view().as_reference().as_ptr() as usize,
                move || acquire_property_target(&weak),
                |target| Ok(target.fields().current_position.get()),
                |target, position| {
                    target.fields().current_position.set(position);
                    target.view().invalidate()?;
                    target.view().invalidate_outline()
                });
            let animator=native_value_animator_client::ObjectAnimator::of_float(property,&[position])?;
            let old=self.animator.replace(Some(animator.clone()));drop(old);
            let listener=Rc::new(CycleListener{view:self.original_view.borrow().clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,cancelled:Cell::new(false)});
            animator.as_value_animator().add_listener(ValueListener::local(listener))?;
            animator.set_duration(150)?;
            animator.start(root.view().as_reference(),self.application.source_binding())?;
        }
        Ok(())
    }
    fn property_weak(&self)->Result<ViewWeak<Self>,CallbackFailure>{
        self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub unsafe fn set_scroll(&self,current:i32,total:i32)->Result<(),CallbackFailure>{
        if self.show_dots()?&&self.active_page.get()!=0&&current==0{
            self.current_position.set(self.active_page.get() as f32);let root=self.rooted()?;
            root.view().invalidate()?;return root.view().invalidate_outline();}
        if self.num_pages.get()<=1{return Ok(());}
        if self.should_auto_hide.get(){self.animate_pagination_to_alpha(255)?;}
        let current=if self.is_rtl.get(){total.wrapping_sub(current)}else{current};
        self.total_scroll.set(total);
        let per_page=java_div(total,self.num_pages.get().wrapping_sub(1))?;
        let left=if per_page==0{0}else{java_div(current,per_page)?};
        let left_scroll=left.wrapping_mul(per_page);let right_scroll=left_scroll.wrapping_add(per_page);
        let threshold=0.1*per_page as f32;
        if (current as f32)<left_scroll as f32+threshold{
            self.animate_to_position(left as f32)?;if self.should_auto_hide.get(){unsafe { self.hide_after_delay() }?;}
        }else if current as f32>right_scroll as f32-threshold{
            self.animate_to_position(left.wrapping_add(1) as f32)?;if self.should_auto_hide.get(){unsafe { self.hide_after_delay() }?;}
        }else{
            self.animate_to_position(left as f32+0.5)?;
            if self.should_auto_hide.get(){self.handler()?.remove_callbacks_and_messages(None).map_err(CallbackFailure::new)?;}
        }Ok(())
    }
    pub fn pause_animations(&self)->Result<(),CallbackFailure>{
        let animator=self.alpha_animator.borrow().clone();
        if let Some(animator)=animator{animator.as_value_animator().pause()?;}Ok(())
    }
    pub fn skip_animations_to_end(&self)->Result<(),CallbackFailure>{
        let animator=self.alpha_animator.borrow().clone();
        if let Some(animator)=animator{animator.as_value_animator().end()?;}Ok(())
    }
    pub fn stop_all_animations(&self)->Result<(),CallbackFailure>{
        let animator=self.animator.borrow().clone();
        if let Some(animator)=animator{animator.as_value_animator().cancel()?;
            let old=self.animator.replace(None);drop(old);}
        self.final_position.set(self.active_page.get() as f32);
        self.current_position.set(self.final_position.get());let view=self.rooted()?;
        view.view().invalidate()?;view.view().invalidate_outline()
    }
    fn measure(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        let width=if width as u32>>30==1{width&0x3fff_ffff}else{
            (self.num_pages.get().wrapping_mul(3).wrapping_add(2) as f32*self.dot_radius.get()) as i32};
        let height=if height as u32>>30==1{height&0x3fff_ffff}else{(4.0*self.dot_radius.get()) as i32};
        view.set_measured_dimension(width,height)
    }
    fn active_rect(&self,view:&View)->Result<[f32;4],CallbackFailure>{
        let start_circle=self.current_position.get() as i32 as f32;
        let mut delta=self.current_position.get()-start_circle;
        let radius=self.dot_radius.get();let gap=self.circle_gap.get();
        let width=view.geometry()?[0] as f32;let height=view.geometry()?[1] as f32;
        let start=(width-self.num_pages.get() as f32*gap+radius)/2.0;
        let left=start+start_circle*gap;let mut rect=[left,height*0.5-radius,left+2.0*radius,height*0.5+radius];
        if delta<0.5{rect[2]+=delta*gap*2.0;}else{rect[2]+=gap;delta-=0.5;rect[0]+=delta*gap*2.0;}
        if self.is_rtl.get(){let rect_width=rect[2]-rect[0];rect[2]=view.geometry()?[0] as f32-rect[0];rect[0]=rect[2]-rect_width;}
        let fields=crate::image::class_fields()?;let state=fields.page_indicator_dots_fields.get(&self.application)?;
        *state.temp_rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=rect;Ok(rect)
    }
    unsafe fn draw(&self,view:&View,canvas:&Canvas)->Result<(),CallbackFailure>{
        if self.num_pages.get()<2{return Ok(());}
        if self.should_auto_hide.get()&&self.total_scroll.get()==0{
            return self.with_paint(|paint|paint.set_alpha(0));}
        let mut gap=self.circle_gap.get();let radius=self.dot_radius.get();
        let width=view.geometry()?[0] as f32;let start=(width-self.num_pages.get() as f32*gap+radius)/2.0;
        let mut x=start+radius;let y=(view.geometry()?[1]/2) as f32;
        let factors=self.entry_radius_factors.borrow().clone();
        if let Some(factors)=factors{
            if self.is_rtl.get(){x=view.geometry()?[0] as f32-x;gap= -gap;}
            for (index,factor) in factors.iter().enumerate(){
                self.with_paint(|paint|paint.set_alpha(if index as i32==self.active_page.get(){255}else{128}))?;
                self.with_paint(|paint|canvas.draw_circle(x,y,radius*factor,Some(paint)))?;x+=gap;
            }
        }else{
            let alpha=self.with_paint(|paint|Ok(paint.alpha()))?;
            let dot_alpha=if self.show_dots()?{(alpha as f32*0.5) as i32}else{128};
            self.with_paint(|paint|paint.set_alpha(dot_alpha))?;
            let mut index=0;while index<self.num_pages.get(){
                self.with_paint(|paint|canvas.draw_circle(x,y,radius,Some(paint)))?;x+=gap;index+=1;}
            let active_alpha=if self.show_dots()?{alpha}else{255};
            self.with_paint(|paint|paint.set_alpha(active_alpha))?;
            let rect=self.active_rect(view)?;
            self.with_paint(|paint|canvas.draw_round_rect(Some(rect),radius,radius,Some(paint)))?;
        }Ok(())
    }
}
// These weak metadata payloads are inward parts of the SAME Dots object. The
// shared active registration separately retains the full original View and
// Application source until callback and foreign release have returned.
fn acquire_property_target(weak: &ViewWeak<PageIndicatorDots>)
    -> Result<Option<Rc<OwnedView<PageIndicatorDots>>>, CallbackFailure> {
    if !weak.is_alive() { return Ok(None); }
    Ok(Some(Rc::new(weak.upgrade_on_owner()?)))
}

struct AlphaListener { view: ViewWeak<PageIndicatorDots> }
struct CycleListener { view: ViewWeak<PageIndicatorDots>, cancelled: Cell<bool> }
impl AnimationListener<ValueAnimator> for AlphaListener {
    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade_on_owner()?;
        let old = view.fields().alpha_animator.replace(None);
        drop(old);
        Ok(())
    }
}

impl AnimationListener<ValueAnimator> for CycleListener {
    fn cancel(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        self.cancelled.set(true);
        Ok(())
    }

    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        if !self.cancelled.get() {
            let view = self.view.upgrade_on_owner()?;
            let dots = view.fields();
            if dots.should_auto_hide.get() && dots.show_dots()? {
                unsafe { dots.hide_after_delay() }?;
            }
            let old = dots.animator.replace(None);
            drop(old);
            dots.animate_to_position(dots.final_position.get())?;
        }
        Ok(())
    }
}
struct HideRunnable { view: ViewWeak<PageIndicatorDots>, token: CallbackToken }
struct DotOutline { view: ViewWeak<PageIndicatorDots> }
impl RunnableAction for HideRunnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        self.view.upgrade_on_owner()?.fields().animate_pagination_to_alpha(0)
    }
}
impl OutlineAction for DotOutline {
    fn outline(&self, view: &ScopedViewResult<'_>, outline: &native_outline_client::Outline)
        -> Result<(), CallbackFailure> {
        let dots = self.view.upgrade(&view.view().owner())?;
        if dots.fields().entry_radius_factors.borrow().is_none() {
            let rect = dots.fields().active_rect(dots.view())?;
            outline.set_round_rect(
                [rect[0] as i32, rect[1] as i32, rect[2] as i32, rect[3] as i32],
                dots.fields().dot_radius.get(),
            )?;
        }
        Ok(())
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let dots = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { dots.fields().set_insets(dots.view(), insets) }
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

impl ViewOverrides<PageIndicatorDots> for PageIndicatorDots {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_draw: Some(|entry, canvas| unsafe { entry.fields().draw(entry.view(), canvas) }),
        ..ViewCallbacks::INHERITED
    };
}

fn float_equals(a:f32,b:f32)->bool{let bits=|value:f32|if value.is_nan(){0x7fc0_0000}else{value.to_bits()};bits(a)==bits(b)}
fn java_div(value:i32,divisor:i32)->Result<i32,CallbackFailure>{
    if divisor==0{Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec()))) }
    else{Ok(if value==i32::MIN&&divisor==-1{i32::MIN}else{value/divisor})}
}
