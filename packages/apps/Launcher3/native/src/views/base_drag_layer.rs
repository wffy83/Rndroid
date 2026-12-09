// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseDragLayer constructor and its SAME InsettableFrameLayout
//! superclass/parameter fields. Positive touch dispatch is not a cold no-op.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{insettable_frame_layout::{InsettableFrameLayout,LayoutFields as InsettableParams},
    launcher::Launcher,util::multi_value_alpha::MultiValueAlpha};

use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::LayoutParamsClass;
use native_view_client::{ConstructorContext,LayoutParams,View,ViewMember,ViewResult};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

/// The original APP interface, used by both its actual floating Views and controllers.
pub trait TouchController{
    fn on_controller_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>;
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>;
}
pub trait TouchCompleteListener{fn on_touch_complete(&self)->Result<(),CallbackFailure>;}

// mActiveController is a resident inward field of the DragLayer object group.
// Own the selected floating View, without its outward Context/Activity pin;
// a callback takes an independent root for its full synchronous invocation.
struct FloatingTouchController(ViewMember);
impl TouchController for FloatingTouchController{
    fn on_controller_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        crate::abstract_floating_view::floating_touch(&self.0.rooted()?,event)
    }
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        crate::abstract_floating_view::floating_intercept_touch(&self.0.rooted()?,event)
    }
}

pub struct BaseDragLayer{
    pub(crate) inherited:InsettableFrameLayout,
    _tmp_xy:Cell<[f32;2]>,_tmp_rect_points:Cell<[f32;4]>,_hit_rect:Cell<[i32;4]>,
    system_gesture_region:Cell<[f32;4]>,touch_dispatch_state:Cell<i32>,
    activity:RefCell<Option<Weak<Launcher>>>,
    alpha:RefCell<Option<Rc<MultiValueAlpha>>>,
    pub(crate) controllers:RefCell<Option<Rc<[Rc<dyn TouchController>]>>>,
    active_controller:RefCell<Option<Rc<dyn TouchController>>>,
    _proxy_touch_controller:RefCell<Option<Rc<dyn TouchController>>>,
    touch_complete_listener:RefCell<Option<Rc<dyn TouchCompleteListener>>>,
}
impl BaseDragLayer{
    pub fn zeroed()->Self{Self{inherited:InsettableFrameLayout::new(),
        _tmp_xy:Cell::new([0.;2]),_tmp_rect_points:Cell::new([0.;4]),_hit_rect:Cell::new([0;4]),
        system_gesture_region:Cell::new([0.;4]),touch_dispatch_state:Cell::new(0),
        activity:RefCell::new(None),alpha:RefCell::new(None),
        controllers:RefCell::new(None),active_controller:RefCell::new(None),
        _proxy_touch_controller:RefCell::new(None),touch_complete_listener:RefCell::new(None)}}
    /// Initializes the original layer after the FrameLayout superclass returns.
    pub fn initialize(&self,result:&ViewResult,context:&ConstructorContext,
        launcher:&Weak<Launcher>,channels:usize)->Result<(),CallbackFailure>{
        let activity=Launcher::from_constructor_context(Some(context),launcher)?;
        let old=self.activity.replace(Some(Rc::downgrade(&activity)));drop(old);
        let alpha=Rc::new(MultiValueAlpha::new(result.weak_binding()?,channels)?);
        let old=self.alpha.replace(Some(alpha));drop(old);Ok(())
    }
    fn touch_complete(&self)->Result<(),CallbackFailure>{
        let listener=self.touch_complete_listener.borrow().clone();
        if let Some(listener)=listener{listener.on_touch_complete()?;}
        let old=self.touch_complete_listener.take();drop(old);Ok(())
    }
    fn is_event_in_launcher(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<bool,CallbackFailure>{
        let x=event.x(0)?;let y=event.y(0)?;let bounds=view.bounds()?;
        let region=self.system_gesture_region.get();
        Ok(x>=region[0]&&x<bounds[2].wrapping_sub(bounds[0])as f32-region[2]
            &&y>=region[1]&&y<bounds[3].wrapping_sub(bounds[1])as f32-region[3])
    }
    unsafe fn find_controller(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<Option<Rc<dyn TouchController>>,CallbackFailure>{
        let activity=self.activity()?;
        if let Some(top)=activity.top_open_floating_view(crate::abstract_floating_view::TYPE_ALL)?{
            // Keep the same selected View through a callback which may remove
            // itself. A false result continues with the original controller array.
            if (self.is_event_in_launcher(view,event)?
                ||crate::abstract_floating_view::floating_can_intercept_system_gesture_region(&top)?)
                &&crate::abstract_floating_view::floating_intercept_touch(&top,event)?{
                return Ok(Some(Rc::new(FloatingTouchController(top.into_member()))));
            }
        }
        let controllers=self.controllers.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Hold the same original array across callbacks which may recreate it.
        for controller in controllers.iter(){
            if controller.on_controller_intercept_touch_event(event)?{return Ok(Some(controller.clone()));}
        }
        Ok(None)
    }
    unsafe fn find_active_controller(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<bool,CallbackFailure>{
        let old=self.active_controller.take();drop(old);
        if self.touch_dispatch_state.get()&((1<<1)|(1<<2))==0{
            let found=unsafe { self.find_controller(view,event) }?;
            let old=self.active_controller.replace(found);drop(old);
        }
        Ok(self.active_controller.borrow().is_some())
    }
    pub unsafe fn intercept_touch(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<bool,CallbackFailure>{
        match event.action()?{
            1|3=>self.touch_complete()?,
            0=>{self.activity()?.finish_auto_cancel_action_mode()?;},
            _=>{}
        }
        unsafe { self.find_active_controller(view,event) }
    }
    pub unsafe fn on_touch(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<bool,CallbackFailure>{
        if matches!(event.action()?,1|3){self.touch_complete()?;}
        let active=self.active_controller.borrow().clone();
        if let Some(active)=active{
            if event.action()?!=4{return active.on_controller_touch_event(event);}
        }
        unsafe { self.find_active_controller(view,event) }
    }
    pub fn dispatch_touch(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<bool,CallbackFailure>{
        match event.action()?{
            0=>{
                if self.touch_dispatch_state.get()&(1<<3)!=0{
                    let action=event.action()?;event.set_action(3)?;
                    view.super_dispatch_touch_event(event)?;
                    event.set_action(action)?; // Original normal-only restore.
                }
                self.touch_dispatch_state.set(self.touch_dispatch_state.get()|1|(1<<3));
                if self.is_event_in_launcher(view,event)?{
                    self.touch_dispatch_state.set(self.touch_dispatch_state.get()&!(1<<1));
                }else{self.touch_dispatch_state.set(self.touch_dispatch_state.get()|(1<<1));}
            }
            1|3=>self.touch_dispatch_state.set(self.touch_dispatch_state.get()&!((1<<1)|1|(1<<3))),
            _=>{}
        }
        let activity = self.activity.borrow().as_ref().and_then(Weak::upgrade);
        if let Some(controller) = activity.and_then(|activity| activity.drag_controller.borrow().clone()) {
            if controller.dispatch_shortcut_drag(view, event)? { return Ok(true); }
        }
        view.super_dispatch_touch_event(event)?;
        Ok(true) // Original unconditional result after successful superclass dispatch.
    }
    pub fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.activity.borrow().as_ref().and_then(Weak::upgrade)
            .ok_or_else(||crate::boundary("BaseDragLayer lost its original enclosing Activity source"))
    }
    pub fn set_alpha_channel(&self,index:i32,value:f32)->Result<(),CallbackFailure>{
        let alpha=self.alpha.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        alpha.set_value(index,value)
    }
    /// Original FrameLayout layout first, then each live child LP cast and the
    /// optional BaseDragLayer custom-position store. No remove/add replacement.
    pub fn layout(&self,view:&View,changed:bool,bounds:[i32;4])->Result<(),CallbackFailure>{
        native_frame_layout_client::FrameLayout::on_layout(view,changed,bounds)?;
        let count=view.child_count()?;
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let Some(params)=child.view().layout_params()?else{continue;};
            // The original FrameLayout.LayoutParams checkcast occurs even if
            // this child does not have the derived custom-position fields.
            native_frame_layout_client::FrameLayout::layout_params_gravity(&params)?;
            let position = BaseDragLayerLayoutParams::with(&params, |original|
                Ok(original.filter(|fields| fields.custom_position.get()).map(|fields| [fields.x.get(), fields.y.get()])))?;
            if let Some([x,y])=position{let [width,height]=params.size()?;
                child.view().layout([x,y,x.wrapping_add(width),y.wrapping_add(height)])?;}
        }Ok(())
    }
    /// Called at the original dispatchApplyWindowInsets point, before the
    /// inherited group's listener/child dispatch. Mandatory/IME getters retain
    /// the same actual WindowInsets and Insets/NONE objects.
    pub fn update_gesture_region(&self,insets:Option<&native_context_sdk::WindowInsets>)->Result<(),CallbackFailure>{
        if crate::utilities::Utilities::get()?.atleast_q{
            let insets=insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let gesture=insets.get_insets(32).map_err(|e|e.into_callback_failure())?.values();
            let mut bottom=gesture[3];
            let ime=if crate::utilities::Utilities::get()?.atleast_r{
                insets.get_insets(8).map_err(|e|e.into_callback_failure())?.values()
            }else{[0;4]};
            let profile=self.activity()?.device_profile()?;
            if profile.is_taskbar_present{bottom=0.max(bottom.wrapping_sub(profile.taskbar_height));}
            self.system_gesture_region.set([gesture[0].max(ime[0])as f32,
                gesture[1].max(ime[1])as f32,gesture[2].max(ime[2])as f32,bottom.max(ime[3])as f32]);
        }Ok(())
    }
}

/// Same original derived LayoutParams allocation and inherited FrameLayout /
/// Insettable fields; copy constructors intentionally do not copy x/y/custom.
pub struct BaseDragLayerLayoutParams{
    inherited:InsettableParams,pub x:Cell<i32>,pub y:Cell<i32>,pub custom_position:Cell<bool>,
}
static LAYOUT_PARAMS_CLASS: LayoutParamsClass<BaseDragLayerLayoutParams> =
    LayoutParamsClass::new("com.android.launcher3.views.BaseDragLayer$LayoutParams");

impl BaseDragLayerLayoutParams {
    fn new() -> Self {
        Self { inherited: InsettableParams::new(), x: Cell::new(0), y: Cell::new(0), custom_position: Cell::new(false) }
    }

    pub(crate) fn with<T>(params: &LayoutParams, read: impl FnOnce(Option<&Self>) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        LAYOUT_PARAMS_CLASS.with(params, read)
    }

    pub(crate) fn ignore_insets(params: &LayoutParams) -> Result<Option<bool>, CallbackFailure> {
        Self::with(params, |fields| Ok(fields.map(|fields| fields.inherited.ignore_insets())))
    }

    pub fn from_xml(context: &ConstructorContext, attrs: &XmlParserSdkView) -> Result<LayoutParams, CallbackFailure> {
        let params = native_frame_layout_client::FrameLayout::subclass_layout_params_from_xml(
            context, attrs, LAYOUT_PARAMS_CLASS.declare(Self::new()))?;
        Self::with(&params, |fields| {
            fields.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?
                .inherited.initialize_xml(context, attrs)
        })?;
        Ok(params)
    }

    pub fn sized(width: i32, height: i32) -> Result<LayoutParams, CallbackFailure> {
        native_frame_layout_client::FrameLayout::sized_subclass_layout_params(
            width, height, LAYOUT_PARAMS_CLASS.declare(Self::new()))
    }

    pub fn copied(source: &LayoutParams) -> Result<LayoutParams, CallbackFailure> {
        native_frame_layout_client::FrameLayout::copy_subclass_layout_params(
            source, LAYOUT_PARAMS_CLASS.declare(Self::new()))
    }
}
