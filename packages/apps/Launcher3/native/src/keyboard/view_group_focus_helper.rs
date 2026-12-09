// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewGroupFocusHelper/FocusIndicatorHelper constructor and initial
//! drawing state. Its real container is a field backedge, never another View.
use native_handler_runtime::CallbackFailure;
use native_view_client::{FocusAction, ScopedViewResult, ViewResult, ViewWeak};
use native_graphics_paint_client::Paint;
use std::{cell::{Cell,RefCell},rc::Rc};

/// Same original ItemFocusIndicatorHelper/FocusIndicatorHelper superclass
/// fields and constructor, shared by the two actual original subclasses.
pub struct FocusIndicatorHelper{
    container:ViewWeak,
    paint:RefCell<Paint>,
    max_alpha:i32,
    alpha:Cell<f32>,
    shift:Cell<f32>,
    radius:Cell<f32>,
    dirty_rect:Cell<[i32;4]>,
    is_dirty:Cell<bool>,
    current_item:RefCell<Option<ViewWeak>>,
    target_item:RefCell<Option<ViewWeak>>,
    last_focused_item:RefCell<Option<ViewWeak>>,
}
impl FocusIndicatorHelper{
    /// Same actual DragLayer constructor and getResources/getContext receiver.
    pub fn new(container:&ViewResult,application:&native_application_client::InwardApplicationContext)
        ->Result<Self,CallbackFailure>{
        let resources=container.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color=resources.color_with_theme(crate::r::FOCUSED_BACKGROUND,None)
            .map_err(|error|error.into_callback_failure())?;
        let mut paint=Paint::new(1)?;
        let max_alpha=(color>>24)as i32;
        paint.set_color(0xff000000|color);
        let helper=Self{container:container.weak_binding()?,paint:RefCell::new(paint),max_alpha,
            alpha:Cell::new(0.0),shift:Cell::new(0.0),radius:Cell::new(0.0),dirty_rect:Cell::new([0;4]),
            is_dirty:Cell::new(false),current_item:RefCell::new(None),target_item:RefCell::new(None),
            last_focused_item:RefCell::new(None)};
        helper.set_alpha(0.0)?;
        helper.shift.set(0.0);
        // This is a dynamic release flag, not the BuildConfig debug constant.
        if crate::config::feature_flags::FeatureFlags::enable_device_search(application)?{
            let context=container.view().context()?;
            let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let fallback=resources.dimension_float(crate::r::DEFAULT_DIALOG_CORNER_RADIUS)
                .map_err(|error|error.into_callback_failure())?;
            let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut attributes=theme.obtain_styled_attributes_null_classified(
                &[crate::r::framework::DIALOGCORNERRADIUS],0,0)?;
            let radius=attributes.get_dimension_classified(0,fallback)?;
            attributes.recycle_classified()?;
            helper.radius.set(radius);
        }
        Ok(helper)
    }
    fn set_alpha(&self,alpha:f32)->Result<(),CallbackFailure>{
        self.alpha.set(alpha);self.paint.borrow_mut().set_alpha((alpha*self.max_alpha as f32)as i32)
    }
    pub fn enclosing(&self)->&ViewWeak{&self.container}
    /// Original initial alpha is zero, so the genuine first-frame body returns
    /// before reading a focus item or issuing any draw. Positive focus animation
    /// is not silently replaced with a permanently transparent indicator.
    pub fn draw(&self,_canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        if self.alpha.get()<=0.0{return Ok(());}
        Err(crate::boundary("selected focus-indicator animated draw is not paired"))
    }
    pub fn on_focus_change(&self,view:&native_view_client::ScopedViewResult<'_>,focused:bool)->Result<(),CallbackFailure>{
        if focused{return Err(crate::boundary("selected focus-indicator gainFocus animation is not paired"));}
        let current=view.weak_binding()?;
        let same=self.last_focused_item.borrow().as_ref().map_or(false,|old|
            old.identity()==current.identity());
        if same{return Err(crate::boundary("selected focus-indicator loss animation is not paired"));}
        // The original non-current loss branch only invalidates existing draw
        // state before clearing mLastFocusedItem. The actual initial empty
        // state does no drawing and does not create or start an animator.
        if self.is_dirty.get()||self.current_item.borrow().is_some(){
            return Err(crate::boundary("selected focus-indicator dirty rectangle invalidation is not paired"));
        }
        let old=self.last_focused_item.replace(None);drop(old);Ok(())
    }
}
pub struct ViewGroupFocusHelper { base: FocusIndicatorHelper, _group_container: ViewWeak }
impl ViewGroupFocusHelper {
    /// Original super(container), followed by the subclass's same mContainer assignment.
    pub fn new(container:&ViewResult,application:&native_application_client::InwardApplicationContext)
        ->Result<Rc<Self>,CallbackFailure>{
        let base=FocusIndicatorHelper::new(container,application)?;
        Ok(Rc::new(Self{base,_group_container:container.weak_binding()?}))
    }

}
impl std::ops::Deref for ViewGroupFocusHelper {
    type Target=FocusIndicatorHelper;
    fn deref(&self)->&Self::Target{&self.base}
}
/// Actual FocusIndicatorHelper.SimpleFocusIndicatorHelper, not the ViewGroup
/// subclass. Its rectangle projection differs; inherited paint/state is shared code.
pub struct SimpleFocusIndicatorHelper { base: FocusIndicatorHelper }
impl SimpleFocusIndicatorHelper {
    pub fn new(container:&ViewResult,application:&native_application_client::InwardApplicationContext)
        ->Result<Rc<Self>,CallbackFailure>{
        Ok(Rc::new(Self{base:FocusIndicatorHelper::new(container,application)?}))
    }

}
impl std::ops::Deref for SimpleFocusIndicatorHelper {
    type Target=FocusIndicatorHelper;
    fn deref(&self)->&Self::Target{&self.base}
}
impl FocusAction for ViewGroupFocusHelper {
    fn focus_changed(&self, view: &ScopedViewResult<'_>, focused: bool) -> Result<(), CallbackFailure> {
        self.on_focus_change(view, focused)
    }
}

impl FocusAction for SimpleFocusIndicatorHelper {
    fn focus_changed(&self, view: &ScopedViewResult<'_>, focused: bool) -> Result<(), CallbackFailure> {
        self.on_focus_change(view, focused)
    }
}
