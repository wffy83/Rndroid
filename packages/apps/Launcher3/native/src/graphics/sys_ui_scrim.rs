// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SysUiScrim, attached to its same LauncherRootView and Activity.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{statemanager::stateful_activity::StatefulActivity,
    util::{resource_utils,screen_on_tracker::{ScreenOnListener,ScreenOnTracker}}};
use native_bitmap_client::{Bitmap,Config};
use native_canvas_sdk::Canvas;
use native_drawable_client::Drawable;
use native_graphics_paint_client::Paint;
use native_handler_runtime::CallbackFailure;
use native_view_client::{AttachAction, AttachListener, ConstructorContext, View, ViewResult, ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::Arc};

pub struct SysUiScrim{
    root:ViewWeak,
    activity:Weak<dyn StatefulActivity>,
    final_mask_rect:Cell<[f32;4]>,
    bottom_mask_paint:RefCell<Paint>,
    bottom_mask:Option<Bitmap>,
    mask_height:i32,
    top_scrim:Option<Drawable>,
    draw_top_scrim:Cell<bool>,
    draw_bottom_scrim:Cell<bool>,
    progress:Cell<f32>,
    hide:Cell<bool>,
    animate_next:Cell<bool>,
    multiplier:Cell<f32>,
    screen_listener:Option<Arc<dyn ScreenOnListener>>,
    // Independent image code only. Root/View/Activity fields above are inward.
    
}
impl SysUiScrim{
    /// # Safety
    /// Original main owner, SAME declared View and original constructor Context.
    pub unsafe fn new(view:&ViewResult,context:&ConstructorContext,
        activity:Weak<dyn StatefulActivity>)->Result<Rc<Self>,CallbackFailure>{
        // Original field initializer precedes the constructor's Context reads.
        let bottom_mask_paint=Paint::new(2)?;
        let owner=activity.upgrade().ok_or_else(||CallbackFailure::new(RetiredActivity))?;
        let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mask_height=resource_utils::px_from_dp(200.0,&resources.display_metrics()?);
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut array=theme.obtain_styled_attributes_null_classified(
            &[crate::r::WORKSPACESTATUSBARSCRIM],0,0)?;
        let top_scrim = array.drawable(0)?;
        // Original Themes.getAttrDrawable recycles only after getDrawable success.
        array.recycle_classified()?;
        let (bottom_mask,hide)=if let Some(top)=&top_scrim{
            unsafe { top.set_dither(true) }?;
            let metrics=owner.resources()?.display_metrics()?;
            let width=resource_utils::px_from_dp(2.0,&metrics);
            let gradient_height=resource_utils::px_from_dp(500.0,&metrics);
            let bitmap=Bitmap::create(width,mask_height,Some(Config::Alpha8))?;
            let canvas=Canvas::with_bitmap(Some(&bitmap))?;
            let mut paint=Paint::new(4)?;
            let gradient=native_graphics_shader_client::Shader::linear_colors(
                [0.0,0.0,0.0,gradient_height as f32],
                Some(&[0x00ff_ffff,0xf2ff_ffff,0xffff_ffff]),Some(&[0.0,0.8,1.0]),
                Some(native_graphics_shader_client::TileMode::Clamp))?;
            paint.set_shader(Some(&gradient))?;
            canvas.draw_rect([0.0,0.0,width as f32,gradient_height as f32],Some(&paint))?;
            (Some(bitmap),false)
        }else{(None,true)};
        let root=view.weak_binding()?;
        let screen_listener:Arc<dyn ScreenOnListener>=Arc::new(ScreenListener{root:root.clone()});
        let this=Rc::new(Self{root,activity,final_mask_rect:Cell::new([0.0;4]),
            bottom_mask_paint:RefCell::new(bottom_mask_paint),bottom_mask,mask_height,top_scrim,
            draw_top_scrim:Cell::new(false),draw_bottom_scrim:Cell::new(false),
            progress:Cell::new(1.0),hide:Cell::new(hide),animate_next:Cell::new(false),
            multiplier:Cell::new(1.0),screen_listener:Some(screen_listener)});
        let listener = AttachListener::new(this.clone(), Some(&this.root));
        view.view().add_attach_listener(Some(&listener))?;
        Ok(this)
    }
    fn activity(&self)->Result<Rc<dyn StatefulActivity>,CallbackFailure>{
        self.activity.upgrade().ok_or_else(||CallbackFailure::new(RetiredActivity))
    }
    fn tracker(&self)->Result<Arc<ScreenOnTracker>,CallbackFailure>{
        let activity=self.activity()?;
        crate::image::class_fields()?.screen_on_tracker(activity.application_context())
    }
    fn attached(&self)->Result<(),CallbackFailure>{
        let activity=self.activity()?;
        if !crate::config::feature_flags::FeatureFlags::keyguard_animation(activity.application_context())?
            &&self.top_scrim.is_some(){
            self.tracker()?.add_listener(self.screen_listener.clone())?;
        }
        Ok(())
    }
    fn detached(&self)->Result<(),CallbackFailure>{
        let activity=self.activity()?;
        if !crate::config::feature_flags::FeatureFlags::keyguard_animation(activity.application_context())?
            &&self.top_scrim.is_some(){
            self.tracker()?.remove_listener(&self.screen_listener)?;
        }
        Ok(())
    }
    pub unsafe fn draw(self:&Rc<Self>,canvas:&Canvas)->Result<(),CallbackFailure>{
        if self.hide.get(){return Ok(());}
        if self.progress.get()<=0.0{self.animate_next.set(false);return Ok(());}
        if self.animate_next.get(){
            self.multiplier.set(0.0);
            unsafe { self.reapply_alpha_no_invalidate() }?;
            let animator=self.create_sysui_multiplier_anim(&[1.0])?;
            animator.set_duration(600)?;
            let activity=self.activity()?;
            let window=activity.activity().window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            animator.set_start_delay(window.transition_background_fade_duration()?);
            let root=self.root.rooted()?;
            animator.start(root.view().as_reference(),activity.application_context().source_binding())?;
            self.animate_next.set(false);
        }
        if self.draw_top_scrim.get(){
            self.top_scrim.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.draw(canvas)?;
        }
        if self.draw_bottom_scrim.get(){
            canvas.draw_bitmap_rect(self.bottom_mask.as_ref(),None,Some(self.final_mask_rect.get()),
                Some(&self.bottom_mask_paint.borrow()))?;
        }
        Ok(())
    }
    pub fn on_insets_changed(&self,insets:[i32;4])->Result<(),CallbackFailure>{
        let dp=self.activity()?.device_profile()?;
        self.draw_top_scrim.set(self.top_scrim.is_some()&&insets[1]>0);
        self.draw_bottom_scrim.set(self.bottom_mask.is_some()&&!dp.is_vertical_bar_layout()
            &&!dp.is_gesture_mode&&!dp.is_taskbar_present);
        Ok(())
    }
    pub unsafe fn set_size(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        if let Some(top)=&self.top_scrim{
            top.set_bounds([0,0,width,height])?;
            self.final_mask_rect.set([0.0,height.wrapping_sub(self.mask_height) as f32,width as f32,height as f32]);
        }
        Ok(())
    }
    pub fn progress(&self) -> f32 { self.progress.get() }
    pub unsafe fn set_progress(&self,progress:f32)->Result<(),CallbackFailure>{
        if progress!=self.progress.get(){self.progress.set(progress);unsafe { self.reapply_alpha() }?;}
        Ok(())
    }
    unsafe fn reapply_alpha(&self)->Result<(),CallbackFailure>{
        unsafe { self.reapply_alpha_no_invalidate() }?;
        if !self.hide.get(){self.root.rooted()?.view().invalidate()?;}
        Ok(())
    }
    unsafe fn reapply_alpha_no_invalidate(&self)->Result<(),CallbackFailure>{
        let factor=self.progress.get()*self.multiplier.get();
        self.bottom_mask_paint.borrow_mut().set_alpha(native_java_math_sdk::round_float(100.0*factor))?;
        if let Some(top)=&self.top_scrim{unsafe { top.set_alpha(native_java_math_sdk::round_float(255.0*factor)) }?;}
        Ok(())
    }
    pub fn create_sysui_multiplier_anim(self:&Rc<Self>,values:&[f32])
        ->Result<native_value_animator_client::ObjectAnimator,CallbackFailure>{
        let weak = Rc::downgrade(self);
        let name:Vec<u16>="sysUiAnimMultiplier".to_utf16_vec();
        let property = native_value_animator_client::FloatProperty::from_rc_target(Some(&name),
            Rc::as_ptr(self) as usize,
            move || {
                let Some(scrim) = weak.upgrade() else { return Ok(None); };
                let root = scrim.root.rooted()?;
                Ok(Some(Rc::new(Target { scrim, _root: root })))
            },
            |target| Ok(target.scrim.multiplier.get()),
            |target, value| {
                target.scrim.multiplier.set(value);
                unsafe { target.scrim.reapply_alpha() }
            });
        let animator=native_value_animator_client::ObjectAnimator::of_float(property,values)?;
        animator.set_auto_cancel(true);
        Ok(animator)
    }
}

impl AttachAction for SysUiScrim {
    fn attached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        self.attached()
    }

    fn detached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        self.detached()
    }
}

struct ScreenListener{root:ViewWeak}
impl ScreenOnListener for ScreenListener{
    fn on_screen_on_changed(&self,on:bool)->Result<(),CallbackFailure>{
        with_scrim(&self.root,|scrim|{if !on{scrim.animate_next.set(true);}Ok(())})
    }
    fn on_user_present(&self)->Result<(),CallbackFailure>{
        with_scrim(&self.root,|scrim|{scrim.animate_next.set(false);Ok(())})
    }
}
fn with_scrim(root:&ViewWeak,body:impl FnOnce(&Rc<SysUiScrim>)->Result<(),CallbackFailure>)
    ->Result<(),CallbackFailure>{
    let view=root.rooted()?;
    let root = crate::launcher_root_view::CLASS.borrow(&view)?
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    body(&root.fields().scrim()?)
}
// FloatProperty is main-local in the original ObjectAnimator owner. Its resident
// property/code lease retires these operations on that owner, never a queue thread.
struct Target { scrim: Rc<SysUiScrim>, _root: ViewResult }

#[derive(Debug)]
struct RetiredActivity;
impl std::fmt::Display for RetiredActivity{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("NativeBoundary: same SysUiScrim enclosing Activity retired before its View")
    }
}
impl std::error::Error for RetiredActivity{}
