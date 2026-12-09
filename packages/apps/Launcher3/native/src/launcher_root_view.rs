// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherRootView callbacks on the SAME InsettableFrameLayout/View.
use crate::{graphics::sys_ui_scrim::SysUiScrim,insettable_frame_layout::{InsettableFrameLayout,InsettableClass},
    statemanager::stateful_activity::StatefulActivity,views::declared_view::DeclaredClass};
use native_handler_runtime::CallbackFailure;
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
use once_cell::sync::OnceCell;

// Only the outer launcher creation boundary arms this finite detail budget.
static INSETS_DIAGNOSTIC_ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static INSETS_DIAGNOSTIC_REMAINING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(crate) fn begin_insets_diagnostic(){
    use std::sync::atomic::Ordering::Relaxed;
    if crate::launcher::creation_details_enabled() && !INSETS_DIAGNOSTIC_ARMED.swap(true,Relaxed){
        INSETS_DIAGNOSTIC_REMAINING.store(64,Relaxed);
    }
}
pub(crate) fn insets_diagnostic_marker(phase:&str){
    use std::sync::atomic::Ordering::Relaxed;
    let previous=INSETS_DIAGNOSTIC_REMAINING.fetch_update(Relaxed,Relaxed,
        |remaining|if remaining==0{None}else{Some(remaining-1)});
    if let Ok(previous)=previous{
        crate::launcher::creation_diagnostic_marker(phase);
        if previous==1{crate::launcher::creation_diagnostic_marker("insets.budget.exhausted");}
    }
}

// Original class-static data is rooted by the same LoadedApk/Application image
// envelope, not a permanently leaked Rust static holding an Android object.
pub struct LauncherRootViewClassFields{gesture_rect:OnceCell<native_rect_client::Rect>}
impl LauncherRootViewClassFields{
    pub fn new()->Self{Self{gesture_rect:OnceCell::new()}}
    fn gesture_rect(&self)->Result<native_rect_client::Rect,CallbackFailure>{
        self.gesture_rect.get_or_try_init(native_rect_client::Rect::new).cloned()
    }
}
fn gesture_rect()->Result<native_rect_client::Rect,CallbackFailure>{
    crate::image::class_fields()?.root_view_fields.gesture_rect()
}

pub trait WindowStateListener{
    fn on_window_focus_changed(&self,focused:bool)->Result<(),CallbackFailure>;
    fn on_window_visibility_changed(&self,visibility:i32)->Result<(),CallbackFailure>;
}
pub struct LauncherRootView{
    inherited:InsettableFrameLayout,
    temp_rect:Cell<[i32;4]>,
    activity:RefCell<Option<Weak<dyn StatefulActivity>>>,
    window_state_listener:RefCell<Option<Rc<dyn WindowStateListener>>>,
    disallow_back_gesture:Cell<bool>,
    force_hide_back_arrow:Cell<bool>,
    sys_ui_scrim:RefCell<Option<Rc<SysUiScrim>>>,
}
pub(crate) static CLASS: ViewClass<LauncherRootView> = ViewClass::new();

impl DeclaredClass for LauncherRootView{
    const NAME:&'static str="com.android.launcher3.LauncherRootView";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl InsettableClass for LauncherRootView{
    fn insettable_frame(&self)->&InsettableFrameLayout{&self.inherited}
}
impl LauncherRootView{
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    /// The declaring constructor is issued by this SAME Activity's LoadedApk
    /// inflater facet. The original fromContext relation is passed inward, never
    /// substituted with currentActivity/Application or a foreign Context guess.
    /// # Safety
    /// Original main owner, actual constructor Context/Activity and same image.
    pub unsafe fn construct(context:&ConstructorContext,
        attributes:Option<&native_system_resources_client::XmlParserSdkView>,
        activity:Weak<dyn StatefulActivity>)->Result<ViewResult,CallbackFailure>{
        gesture_rect()?;
        let fields=Self{
            inherited:InsettableFrameLayout::new(),temp_rect:Cell::new([0;4]),
            activity:RefCell::new(None),window_state_listener:RefCell::new(None),
            disallow_back_gesture:Cell::new(false),force_hide_back_arrow:Cell::new(false),
            sys_ui_scrim:RefCell::new(None)};
        let declaration = CLASS.declare::<RootCallbacks>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = native_frame_layout_client::FrameLayout::new_subclass(context, attributes,
            &Self::NAME_UTF16, declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        *fields.activity.borrow_mut()=Some(activity.clone());
        // This is the same View passed to SysUiScrim, not an extra raster/View.
        let scrim=unsafe { SysUiScrim::new(&result,context,activity) }?;
        *fields.sys_ui_scrim.borrow_mut()=Some(scrim);
        Ok(result)
    }
    pub(crate) fn activity(&self)->Result<Rc<dyn StatefulActivity>,CallbackFailure>{
        self.activity.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .upgrade().ok_or_else(||CallbackFailure::new(ReleasedActivity))
    }
    pub(crate) fn scrim(&self)->Result<Rc<SysUiScrim>,CallbackFailure>{
        self.sys_ui_scrim.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn handle_system_window_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        self.activity()?.device_profile()?.update_insets(insets);
        let reset_state=insets!=self.inherited.insets();
        self.set_insets(view,insets)?;
        if reset_state{self.activity()?.reapply_state(true)?;}
        Ok(())
    }
    pub fn apply_window_insets(&self,view:&View,insets:Option<&native_context_sdk::WindowInsets>)
        ->Result<native_context_sdk::WindowInsets,CallbackFailure>{
        let activity=self.activity()?;
        let configuration=activity.resources()?.configuration()?;
        activity.handle_configuration_changed(&configuration)?;
        let proxy={
            // INSTANCE.get(getContext()) evaluates this original argument. Its
            // provider is already scoped to the same published Application.
            let _context=view.context()?;
            crate::image::class_fields()?.window_manager_proxy(activity.application_context())?
        };
        let context=view.context()?;
        // Original null fails in normalizeWindowInsets, AFTER handleConfigurationChanged.
        let insets=insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (insets,rect)=proxy.normalize_view_window_insets(&context,insets)?;
        self.temp_rect.set(rect);
        self.handle_system_window_insets(view,self.temp_rect.get())?;
        Ok(insets)
    }
    pub fn set_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        if insets!=self.inherited.insets(){
            self.inherited.set_insets(view,insets)?;
            self.scrim()?.on_insets_changed(insets)?;
        }
        Ok(())
    }
    pub fn dispatch_insets(&self,view:&View)->Result<(),CallbackFailure>{
        insets_diagnostic_marker("insets.root.enter");
        let insets=self.inherited.insets();
        insets_diagnostic_marker("insets.root.profile.enter");
        self.activity()?.device_profile()?.update_insets(insets);
        insets_diagnostic_marker("insets.root.profile.return");
        insets_diagnostic_marker("insets.root.super.enter");
        self.inherited.set_insets(view,insets)?;
        insets_diagnostic_marker("insets.root.super.return");
        insets_diagnostic_marker("insets.root.return");
        Ok(())
    }
    pub fn set_window_state_listener(&self,listener:Option<Rc<dyn WindowStateListener>>){
        let old=self.window_state_listener.replace(listener);drop(old);
    }
    pub fn set_force_hide_back_arrow(&self,view:&View,force:bool)->Result<(),CallbackFailure>{
        self.force_hide_back_arrow.set(force);
        self.set_disallow_back_gesture(view,self.disallow_back_gesture.get())
    }
    pub fn set_disallow_back_gesture(&self,view:&View,disallow:bool)->Result<(),CallbackFailure>{
        let activity=self.activity()?;
        if crate::config::feature_flags::FeatureFlags::separate_recents_activity(activity.application_context())?{
            return Ok(());
        }
        self.disallow_back_gesture.set(disallow);
        if self.force_hide_back_arrow.get()||self.disallow_back_gesture.get(){
            let rect=gesture_rect()?;
            view.set_system_gesture_exclusion_rects(Some(&[Some(&rect)]))
        }else{view.set_system_gesture_exclusion_rects(Some(&[]))}
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let root = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            root.fields().set_insets(root.view(), insets)
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

struct RootCallbacks;

impl ViewOverrides<LauncherRootView> for RootCallbacks {
    const CALLBACKS: ViewCallbacks<LauncherRootView> = ViewCallbacks {
        on_apply_window_insets: Some(on_apply_window_insets),
        on_window_focus_changed: Some(on_window_focus_changed),
        on_window_visibility_changed: Some(on_window_visibility_changed),
        dispatch_draw: Some(dispatch_draw),
        on_layout: Some(on_layout),
        ..InsettableFrameLayout::callbacks()
    };
}

fn on_apply_window_insets(entry: ViewCallback<'_, LauncherRootView>, input: Option<&WindowInsetsValue>)
    -> Result<Option<WindowInsetsValue>, CallbackFailure> {
    let input = input.map(native_context_sdk::WindowInsets::borrowed);
    let result = entry.fields().apply_window_insets(entry.view(), input)?;
    Ok(Some(result.into_value()))
}

fn on_window_focus_changed(entry: ViewCallback<'_, LauncherRootView>, focused: bool) -> Result<(), CallbackFailure> {
    entry.view().super_on_window_focus_changed(focused)?;
    let listener = entry.fields().window_state_listener.borrow().clone();
    if let Some(listener) = listener { listener.on_window_focus_changed(focused)?; }
    Ok(())
}

fn on_window_visibility_changed(entry: ViewCallback<'_, LauncherRootView>, visibility: i32) -> Result<(), CallbackFailure> {
    entry.view().super_on_window_visibility_changed(visibility)?;
    let listener = entry.fields().window_state_listener.borrow().clone();
    if let Some(listener) = listener { listener.on_window_visibility_changed(visibility)?; }
    Ok(())
}

fn dispatch_draw(entry: ViewCallback<'_, LauncherRootView>, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
    unsafe { entry.fields().scrim()?.draw(canvas) }?;
    entry.view().super_dispatch_draw(canvas)
}

fn on_layout(entry: ViewCallback<'_, LauncherRootView>, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    native_frame_layout_client::FrameLayout::on_layout(view, changed, [left,top,right,bottom])?;
    gesture_rect()?.set([left,top,right,bottom])?;
    fields.set_disallow_back_gesture(view, fields.disallow_back_gesture.get())?;
    unsafe { fields.scrim()?.set_size(right.wrapping_sub(left), bottom.wrapping_sub(top)) }
}

#[derive(Debug)]
struct ReleasedActivity;
impl std::fmt::Display for ReleasedActivity{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("LauncherRootView lost its original enclosing StatefulActivity root")
    }
}
impl std::error::Error for ReleasedActivity{}
