// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DragLayer cold construction, inherited layout and first drawing.
//! No ordinary View replaces this real XML class or its touch-controller setup.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher::Launcher,workspace::Workspace,
    views::{base_drag_layer::{BaseDragLayer,BaseDragLayerLayoutParams},
        declared_view::DeclaredClass},
    insettable_frame_layout::{InsettableFrameLayout,InsettableClass},
    keyboard::view_group_focus_helper::ViewGroupFocusHelper,graphics::scrim::Scrim};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::{ConstructorContext, LayoutParams, View, ViewCallback, ViewCallbacks,
    ViewClass, ViewMember, ViewOverrides, ViewResult, ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
use once_cell::unsync::OnceCell;

pub struct DragLayer{
    base:BaseDragLayer,original_view:RefCell<Option<ViewWeak>>,
    is_rtl:Cell<bool>,
    // Launcher owns its DragController, whose listener lists hold these View class fields;
    // the original mDragController back edge is weak.
    drag_controller:RefCell<Option<std::rc::Weak<super::launcher_drag_controller::LauncherDragController>>>,
    _drop_anim:RefCell<Option<Reference>>,_drop_view:RefCell<Option<native_view_client::ViewMember>>,
    _hover_point_closes_folder:Cell<bool>,top_view_index:Cell<i32>,child_count_on_last_update:Cell<i32>,
    focus:OnceCell<Rc<ViewGroupFocusHelper>>,workspace_drag_scrim:RefCell<Option<Rc<Scrim>>>,
}
pub(crate) static CLASS: ViewClass<DragLayer> = ViewClass::new();

impl DeclaredClass for DragLayer{
    const NAME:&'static str="com.android.launcher3.dragndrop.DragLayer";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl InsettableClass for DragLayer{fn insettable_frame(&self)->&InsettableFrameLayout{&self.base.inherited}}
impl DragLayer{
    /// # Safety
    /// Original incoming XML Context, same MAIN Launcher and independent image.
    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&native_system_resources_client::XmlParserSdkView>,
        activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let fields=Self{base:BaseDragLayer::zeroed(),original_view:RefCell::new(None),
            is_rtl:Cell::new(false),drag_controller:RefCell::new(None),_drop_anim:RefCell::new(None),_drop_view:RefCell::new(None),
            _hover_point_closes_folder:Cell::new(false),top_view_index:Cell::new(0),child_count_on_last_update:Cell::new(-1),
            focus:OnceCell::new(),workspace_drag_scrim:RefCell::new(None)};
        let declaration = CLASS.declare::<DragLayerCallbacks>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = native_frame_layout_client::FrameLayout::new_subclass(context, attrs,
            &Self::NAME.to_utf16_vec(), declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = declared.fields();
        let old=this.original_view.replace(Some(result.weak_binding()?));drop(old);
        this.base.initialize(&result,context,&activity,1)?;
        result.view().set_motion_event_splitting_enabled(false)?;
        result.view().set_children_drawing_order_enabled(true)?;
        let helper=ViewGroupFocusHelper::new(&result,this.base.activity()?.application_context())?;
        this.focus.set(helper).unwrap_or_else(|_|unreachable!("same DragLayer focus initializer"));
        let resources=result.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        this.is_rtl.set(crate::utilities::Utilities::is_rtl(&resources)?);
        Ok(result)
    }
    pub fn original_view(&self)->Result<ViewWeak,CallbackFailure>{
        self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn focus_indicator_helper(&self)->Rc<ViewGroupFocusHelper>{
        self.focus.get().expect("DragLayer superclass/constructor returned successfully").clone()
    }
    pub(crate) fn workspace_drag_scrim(&self)->Result<Rc<Scrim>,CallbackFailure>{
        self.workspace_drag_scrim.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn setup(&self,view:&View,controller:&Rc<super::launcher_drag_controller::LauncherDragController>,
        workspace:&ViewMember<Workspace>)->Result<(),CallbackFailure>{
        let old=self.drag_controller.replace(Some(Rc::downgrade(controller)));drop(old);
        self.recreate_controllers()?;
        let result=self.original_view()?.result_in_source(view)?;
        let scrim=Rc::new(Scrim::new(&result)?);let old=self.workspace_drag_scrim.replace(Some(scrim));drop(old);
        workspace.acquire(&view.owner())?.fields().add_overlay_callback(&result)?;
        Ok(())
    }
    /// Original DragLayer.recreateControllers used by setup and forced first
    /// Recents orientation/insets dispatch. One body, same actual Activity.
    pub fn recreate_controllers(&self)->Result<(),CallbackFailure>{
        // setup/profile/Recents dispatch borrow this original DragLayer on MAIN;
        // its declaring Activity field/source roots the same Launcher through RETURN.
        let controllers=unsafe{self.base.activity()?.create_touch_controllers()?};
        let old=self.base.controllers.replace(Some(Rc::from(controllers)));drop(old);Ok(())
    }
    fn update_child_indices(&self,view:&View)->Result<(),CallbackFailure>{
        self.top_view_index.set(-1);let count=view.child_count()?;
        for index in 0..count{if let Some(child)=view.child_at(index)?{
            if crate::views::declared_view::is_drag_view(&child)?{self.top_view_index.set(index);}
        }}self.child_count_on_last_update.set(count);Ok(())
    }
    unsafe fn child_added(&self,view:&View,child:&native_view_client::ScopedViewResult<'_>)->Result<(),CallbackFailure>{
        self.base.inherited.on_view_added(view,child)?;
        self.update_child_indices(view)?;self.base.activity()?.on_drag_layer_hierarchy_changed()
    }
    unsafe fn child_removed(&self,view:&View,child:&native_view_client::ScopedViewResult<'_>)->Result<(),CallbackFailure>{
        // Original BaseDragLayer's inherited empty super runs before testing
        // the real removed floating view; do not report close(false) as done.
        if crate::abstract_floating_view::floating_view_open(child)?==Some(true){return Err(crate::boundary(
            "BaseDragLayer removed open floating view's delayed close(false) is not paired"));}
        self.update_child_indices(view)?;self.base.activity()?.on_drag_layer_hierarchy_changed()
    }
    fn child_drawing_order(&self,view:&View,count:i32,index:i32)->Result<i32,CallbackFailure>{
        if self.child_count_on_last_update.get()!=count{self.update_child_indices(view)?;}
        let top=self.top_view_index.get();
        Ok(if top==-1{index}else if index==count.wrapping_sub(1){top}else if index<top{index}else{index.wrapping_add(1)})
    }
    unsafe fn dispatch_draw(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        let scrim=self.workspace_drag_scrim.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { scrim.draw(canvas) }?;self.focus_indicator_helper().draw(canvas)?;view.super_dispatch_draw(canvas)
    }
    pub fn on_overlay_scroll_changed(&self,view:&View,progress:f32)->Result<(),CallbackFailure>{
        let alpha=1.-crate::image::class_fields()?.interpolator_fields.deaccel_3().get_interpolation(progress);
        let mut translation=view.measured_size()?[0]as f32*progress;
        if self.is_rtl.get(){translation = -translation;}
        view.set_translation_x(translation)?;
        self.base.set_alpha_channel(0,alpha)
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let layer = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            layer.fields().base.inherited.set_insets(layer.view(), insets)
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

struct DragLayerCallbacks;

impl ViewOverrides<DragLayer> for DragLayerCallbacks {
    const CALLBACKS: ViewCallbacks<DragLayer> = ViewCallbacks {
        on_view_added: Some(|entry, child| unsafe { entry.fields().child_added(entry.view(), child) }),
        on_view_removed: Some(|entry, child| unsafe { entry.fields().child_removed(entry.view(), child) }),
        on_layout: Some(|entry, changed, l, t, r, b| entry.fields().base.layout(entry.view(), changed, [l,t,r,b])),
        dispatch_draw: Some(|entry, canvas| unsafe { entry.fields().dispatch_draw(entry.view(), canvas) }),
        dispatch_touch_event: Some(dispatch_touch),
        intercept_touch_event: Some(|entry, event| unsafe { entry.fields().base.intercept_touch(entry.view(), event) }),
        on_touch_event: Some(|entry, event| unsafe { entry.fields().base.on_touch(entry.view(), event) }),
        get_child_drawing_order: Some(|entry, count, index| entry.fields().child_drawing_order(entry.view(), count, index)),
        dispatch_apply_window_insets: Some(dispatch_insets),
        generate_default_layout_params: Some(|_| BaseDragLayerLayoutParams::sized(-2,-2).map(Some)),
        generate_layout_params: Some(generate_params),
        check_layout_params: Some(|_, params| BaseDragLayerLayoutParams::with(params, |fields| Ok(fields.is_some()))),
        copy_layout_params: Some(|_, params| BaseDragLayerLayoutParams::copied(params)),
        ..InsettableFrameLayout::callbacks()
    };
}

fn dispatch_insets(entry: ViewCallback<'_, DragLayer>, input: Option<&WindowInsetsValue>)
    -> Result<Option<WindowInsetsValue>, CallbackFailure> {
    let insets = input.map(native_context_sdk::WindowInsets::borrowed);
    entry.fields().base.update_gesture_region(insets)?;
    entry.view().dispatch_apply_window_insets_super(input)
}

fn generate_params(_: ViewCallback<'_, DragLayer>, context: Option<&ConstructorContext>,
    attrs: Option<&native_system_resources_client::XmlParserSdkView>) -> Result<LayoutParams, CallbackFailure> {
    let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let attrs = attrs.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    BaseDragLayerLayoutParams::from_xml(context, attrs)
}

fn dispatch_touch(entry: ViewCallback<'_, DragLayer>, event: native_motion_event_client::BorrowedMotionEvent<'_>)
    -> Result<bool, CallbackFailure> {
    let view = entry.view();
    event.offset_location(view.translation_x()?, 0.0)?;
    let result = entry.fields().base.dispatch_touch(view, event);
    // The original finally re-reads translationX even if dispatch changed it or failed.
    event.offset_location(-view.translation_x()?, 0.0)?;
    result
}
