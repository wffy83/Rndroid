// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Exact declaring APP class callbacks on the SAME native View allocation.
//! The View's original Looper carries opaque local ownership;
//! no APP Rc is touched by a transporting or final-drop thread.
use crate::native_view::{class_abi as abi, View};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use super::owned_class::OwnedClass;
use std::sync::Arc;

pub(super) struct LocalClass {
    // Drop the actual subclass/payload BEFORE releasing its independently
    // supplied code-image lease. Both final releases execute in resident Frame.
    pub(super) operations: abi::ClassOperations,
}

#[derive(Clone,Copy)]
struct Methods{
    dispatch_touch_event:Option<abi::Motion>,
    dispatch_key_event: Option<abi::Key>,
    on_key_shortcut: Option<abi::Key>,
    on_action_view_expanded: Option<abi::Void>,
    on_action_view_collapsed: Option<abi::Void>,
    set_checked: Option<abi::Boolean>,
    is_checked: Option<abi::BooleanResult>,
    toggle_checked: Option<abi::Void>,
    dispatch_key_event_pre_ime: Option<abi::Key>,
    constant_can_receive_pointer_events: i32,
    constant_inherits_key_callbacks: i32,
    request_child_rectangle_on_screen: Option<abi::ChildRectangle>,
    nested_scroll_parent: Option<super::nested_scroll_callback_abi::ParentCallback>,
    on_touch_event:Option<abi::Motion>,
    intercept_touch_event:Option<abi::Motion>,
    request_disallow_intercept:Option<abi::Boolean>,
    filter_touch_event:Option<abi::Motion>,
    constant_delay_child_pressed_state:i32,
    on_measure:Option<abi::Measure>,
    on_layout:Option<abi::Layout>,
    on_size_changed:Option<abi::Size>,
    on_draw:Option<abi::Draw>,
    public_draw:Option<abi::Draw>,
    cancel_long_press:Option<abi::Void>,
    on_configuration_changed: Option<abi::ConfigurationChanged>,
    dispatch_draw:Option<abi::Draw>,
    on_finish_inflate:Option<abi::Void>,
    on_create_context_menu: Option<abi::CreateContextMenu>,
    show_context_menu_for_child: Option<abi::ShowChildContextMenu>,
    show_context_menu_for_child_at: Option<abi::ShowChildContextMenu>,
    on_attached_to_window:Option<abi::Void>,
    on_detached_from_window:Option<abi::Void>,
    on_window_focus_changed:Option<abi::Boolean>,
    on_window_visibility_changed:Option<abi::Integer>,
    set_visibility:Option<abi::Integer>,
    on_visibility_aggregated:Option<abi::Boolean>,
    on_set_alpha:Option<abi::Alpha>,
    set_background_color:Option<abi::Color>,
    on_visibility_changed:Option<abi::Visibility>,
    on_view_added:Option<abi::ViewChild>,
    on_view_removed:Option<abi::ViewChild>,
    generate_layout_params:Option<abi::ParamsXml>,
    check_layout_params:Option<abi::ParamsCheck>,
    copy_layout_params:Option<abi::ParamsCopy>,
    on_apply_window_insets:Option<abi::ApplyInsets>,
    constant_has_overlapping_rendering:i32,
    on_create_drawable_state:Option<abi::CreateDrawableState>,
    set_text_color:Option<abi::Color>,
    set_text_color_list:Option<abi::TextColorList>,
    request_layout:Option<abi::Void>,
    set_accessibility_delegate:Option<abi::AccessibilityDelegate>,
    on_text_changed:Option<abi::TextChanged>,
    verify_drawable:Option<abi::DrawableCheck>,
    on_scroll_changed:Option<abi::Size>,
    compute_scroll:Option<abi::Void>,
    compute_horizontal_scroll_range:Option<abi::ScrollMetric>,
    compute_horizontal_scroll_offset:Option<abi::ScrollMetric>,
    compute_horizontal_scroll_extent:Option<abi::ScrollMetric>,
    compute_vertical_scroll_range:Option<abi::ScrollMetric>,
    compute_vertical_scroll_offset:Option<abi::ScrollMetric>,
    compute_vertical_scroll_extent:Option<abi::ScrollMetric>,
    get_child_drawing_order:Option<abi::DrawingOrder>,
    dispatch_apply_window_insets:Option<abi::ApplyInsets>,
    generate_default_layout_params:Option<abi::DefaultParams>,
    set_padding:Option<abi::Size>,
    on_rtl_properties_changed:Option<abi::Integer>,
}
impl Methods{fn new(operations:&abi::ClassOperations)->Self{Self{
    dispatch_touch_event:operations.dispatch_touch_event,
    dispatch_key_event: operations.dispatch_key_event,
    on_key_shortcut: operations.on_key_shortcut,
    on_action_view_expanded: operations.on_action_view_expanded,
    on_action_view_collapsed: operations.on_action_view_collapsed,
    set_checked: operations.set_checked,
    is_checked: operations.is_checked,
    toggle_checked: operations.toggle_checked,
    dispatch_key_event_pre_ime: operations.dispatch_key_event_pre_ime,
    constant_can_receive_pointer_events: operations.constant_can_receive_pointer_events,
    constant_inherits_key_callbacks: operations.constant_inherits_key_callbacks,
    request_child_rectangle_on_screen: operations.request_child_rectangle_on_screen,
    nested_scroll_parent: operations.nested_scroll_parent,
    on_touch_event:operations.on_touch_event,
    intercept_touch_event:operations.intercept_touch_event,
    request_disallow_intercept:operations.request_disallow_intercept,
    filter_touch_event:operations.filter_touch_event,
    constant_delay_child_pressed_state:operations.constant_delay_child_pressed_state,
    on_measure:operations.on_measure,
    on_layout:operations.on_layout,
    on_size_changed:operations.on_size_changed,
    on_draw:operations.on_draw,
    public_draw:operations.draw,
    cancel_long_press:operations.cancel_long_press,
    on_configuration_changed:operations.on_configuration_changed,
    dispatch_draw:operations.dispatch_draw,
    on_finish_inflate:operations.on_finish_inflate,
    on_create_context_menu: operations.on_create_context_menu,
    show_context_menu_for_child: operations.show_context_menu_for_child,
    show_context_menu_for_child_at: operations.show_context_menu_for_child_at,
    on_attached_to_window:operations.on_attached_to_window,
    on_detached_from_window:operations.on_detached_from_window,
    on_window_focus_changed:operations.on_window_focus_changed,
    on_window_visibility_changed:operations.on_window_visibility_changed,
    set_visibility:operations.set_visibility,
    on_visibility_aggregated:operations.on_visibility_aggregated,
    on_set_alpha:operations.on_set_alpha,
    set_background_color:operations.set_background_color,
    on_visibility_changed:operations.on_visibility_changed,
    on_view_added:operations.on_view_added,
    on_view_removed:operations.on_view_removed,
    generate_layout_params:operations.generate_layout_params,
    check_layout_params:operations.check_layout_params,
    copy_layout_params:operations.copy_layout_params,
    on_apply_window_insets:operations.on_apply_window_insets,
    constant_has_overlapping_rendering:operations.constant_has_overlapping_rendering,
    on_create_drawable_state:operations.on_create_drawable_state,
    set_text_color:operations.set_text_color,
    set_text_color_list:operations.set_text_color_list,
    request_layout:operations.request_layout,
    set_accessibility_delegate:operations.set_accessibility_delegate,
    on_text_changed:operations.on_text_changed,
    verify_drawable:operations.verify_drawable,
    on_scroll_changed:operations.on_scroll_changed,
    compute_scroll:operations.compute_scroll,
    compute_horizontal_scroll_range:operations.compute_horizontal_scroll_range,
    compute_horizontal_scroll_offset:operations.compute_horizontal_scroll_offset,
    compute_horizontal_scroll_extent:operations.compute_horizontal_scroll_extent,
    compute_vertical_scroll_range:operations.compute_vertical_scroll_range,
    compute_vertical_scroll_offset:operations.compute_vertical_scroll_offset,
    compute_vertical_scroll_extent:operations.compute_vertical_scroll_extent,
    get_child_drawing_order:operations.get_child_drawing_order,
    dispatch_apply_window_insets:operations.dispatch_apply_window_insets,
    generate_default_layout_params:operations.generate_default_layout_params,
    set_padding:operations.set_padding,
    on_rtl_properties_changed:operations.on_rtl_properties_changed,
}}}

/// One same-class virtual facet. Android fields stay in their actual View/APP
/// owner, and the concrete Frame/Text superclass allocation is not wrapped/copied.
#[repr(transparent)]
pub struct ApplicationClass {
    storage: std::mem::ManuallyDrop<ApplicationClassData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct ApplicationClassData {
    local: OwnedClass,
    methods:Methods,
    overlap: Option<bool>,
    declaration_name:Option<Arc<Vec<u16>>>,
    declaration_simple_name: Option<Arc<Vec<u16>>>,
    sdk_class_identity: usize,
    interfaces: super::object_abi::InterfaceFacet,
}

impl std::ops::Deref for ApplicationClass {
    type Target = ApplicationClassData;
    #[inline(always)]
    fn deref(&self) -> &ApplicationClassData { &self.storage }
}
impl std::ops::DerefMut for ApplicationClass {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut ApplicationClassData { &mut self.storage }
}
impl Drop for ApplicationClass {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
impl ApplicationClass {
    unsafe fn motion(self:&Arc<Self>, view:&Arc<View>, event:&crate::native_motion_event::MotionEvent,
        method:Option<abi::Motion>) -> Option<Result<bool,CallbackFailure>> {
        let method=method?;
        Some(self.with_receiver(view,|operations,receiver| {
            let mut handled=false;
            let event = abi::BorrowedMotionEvent::from_raw(std::ptr::from_ref(event).cast());
            failure(method(operations.instance.as_ptr(), receiver, event, &mut handled))?;
            Ok(handled)
        }))
    }
    /// Same original dispatchTouchEvent virtual.
    /// # Safety
    /// Same UI View/event and actual declaring code through callback RETURN.
    pub unsafe fn dispatch_touch_event(self:&Arc<Self>,view:&Arc<View>,event:&crate::native_motion_event::MotionEvent)
        ->Option<Result<bool,CallbackFailure>> { self.motion(view,event,self.methods.dispatch_touch_event) }
    /// Same original key dispatch virtual. This borrows the live Framework event
    /// on the hierarchy's original UI caller.
    /// # Safety
    /// Same UI View/event and declaring source through callback RETURN.
    pub unsafe fn dispatch_key_event(self: &Arc<Self>, view: &Arc<View>,
        event: &crate::native_key_event::KeyEvent, pre_ime: bool) -> Option<Result<bool, CallbackFailure>> {
        let method = if pre_ime { self.methods.dispatch_key_event_pre_ime } else { self.methods.dispatch_key_event };
        self.key(view, event, method)
    }

    pub(super) unsafe fn on_key_shortcut(self: &Arc<Self>, view: &Arc<View>,
        event: &crate::native_key_event::KeyEvent) -> Option<Result<bool, CallbackFailure>> {
        self.key(view, event, self.methods.on_key_shortcut)
    }

    unsafe fn key(self: &Arc<Self>, view: &Arc<View>,
        event: &crate::native_key_event::KeyEvent, callback: Option<abi::Key>) -> Option<Result<bool, CallbackFailure>> {
        let callback = callback?;
        Some(self.with_receiver(view, |ops, receiver| {
            let mut handled = false;
            let event = abi::BorrowedKeyEvent::from_raw(std::ptr::from_ref(event).cast());
            failure(callback(ops.instance.as_ptr(), receiver, event, &mut handled))?;
            Ok(handled)
        }))
    }

    /// Original Group interception virtual on this same declaring receiver.
    /// # Safety
    /// Original UI/event/source through callback and release RETURN.
    pub unsafe fn intercept_touch_event(self:&Arc<Self>,view:&Arc<View>,event:&crate::native_motion_event::MotionEvent)
        ->Option<Result<bool,CallbackFailure>>{self.motion(view,event,self.methods.intercept_touch_event)}
    /// Original Group ancestor-interception request virtual.
    /// # Safety
    /// Same UI owner and complete actual declaring receiver/code.
    pub unsafe fn request_disallow_intercept(self:&Arc<Self>,view:&Arc<View>,disallow:bool)
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.request_disallow_intercept?;
        Some(self.with_receiver(view,|operations,receiver|failure(method(operations.instance.as_ptr(),receiver,disallow))))
    }
    /// Same original onTouchEvent virtual.
    /// # Safety
    /// Same UI receiver/event/code through callback RETURN.
    pub unsafe fn on_touch_event(self:&Arc<Self>,view:&Arc<View>,event:&crate::native_motion_event::MotionEvent)
        ->Option<Result<bool,CallbackFailure>> { self.motion(view,event,self.methods.on_touch_event) }
    /// Same original security-filter virtual.
    /// # Safety
    /// Same UI receiver/event/code through callback RETURN.
    pub unsafe fn filter_touch_event(self:&Arc<Self>,view:&Arc<View>,event:&crate::native_motion_event::MotionEvent)
        ->Option<Result<bool,CallbackFailure>> { self.motion(view,event,self.methods.filter_touch_event) }
    /// Constant constructor-issued override, not an inferred class-name property.
    pub fn delay_child_pressed_state(&self)->Option<bool> {
        match self.methods.constant_delay_child_pressed_state { -1=>None,0=>Some(false),_=>Some(true) }
    }

    /// Original requestChildRectangleOnScreen override on this declaring group, if any.
    /// # Safety
    /// Same UI group, child source and rectangle storage through callback RETURN.
    pub unsafe fn request_child_rectangle_on_screen(self: &Arc<Self>, view: &Arc<View>,
        child: &crate::native_view::ViewReference, rect: &mut [i32; 4], immediate: bool)
        -> Option<Result<bool, CallbackFailure>> {
        let method = self.methods.request_child_rectangle_on_screen?;
        Some(self.with_receiver(view, |ops, receiver| {
            let child = crate::native_view::object_owner::result(child.clone());
            let mut scrolled = false;
            failure(method(ops.instance.as_ptr(), receiver, &child, rect.as_mut_ptr(), immediate, &mut scrolled))?;
            Ok(scrolled)
        }))
    }

    pub(super) unsafe fn nested_scroll_parent(self: &Arc<Self>, view: &Arc<View>,
        target: &super::ViewReference, action: super::nested_scroll_callback_abi::Action<&super::ViewReference>,
        consumed: Option<&mut [i32; 2]>, base: &super::nested_scroll_callback_abi::SuperCall,
    ) -> Option<Result<bool, CallbackFailure>> {
        let method = self.methods.nested_scroll_parent?;
        Some(self.with_receiver(view, |ops, receiver| {
            let target = super::object_owner::result(target.clone());
            let child = action.child().map(|child| super::object_owner::result(child.clone()));
            let action = action.with_child(|_| child.as_ref().expect("child of the same nested-scroll event"));
            let consumed = consumed.map_or(std::ptr::null_mut(), std::ptr::from_mut);
            let mut handled = false;
            failure(method(ops.instance.as_ptr(), receiver, &target, &action, consumed, base, &mut handled))?;
            Ok(handled)
        }))
    }
    /// Declared absence of APP onKey* overrides; undeclared is not treated as absent.
    pub fn inherits_key_callbacks(&self) -> bool { self.methods.constant_inherits_key_callbacks == 1 }

    /// Original constant pointer eligibility of the declaring subclass.
    pub fn can_receive_pointer_events(&self) -> Option<bool> {
        match self.methods.constant_can_receive_pointer_events {
            -1 => None,
            0 => Some(false),
            _ => Some(true),
        }
    }

    /// Original selected dispatchApplyWindowInsets override, separate from
    /// onApplyWindowInsets so inherited child/listener dispatch is not skipped.
    /// # Safety
    /// Same actual serialized hierarchy and immutable Insets/source through RETURN.
    pub unsafe fn dispatch_apply_window_insets(self:&Arc<Self>,view:&Arc<View>,
        insets:Option<Arc<crate::native_window_insets::WindowInsets>>)
        ->Option<Result<Option<Arc<crate::native_window_insets::WindowInsets>>,CallbackFailure>>{
        let method=self.methods.dispatch_apply_window_insets?;
        Some(self.with_receiver(view,|operations,receiver|{
            let insets=insets.as_ref().map(crate::native_window_insets::sdk::issue_value);
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            failure(method(operations.instance.as_ptr(),receiver,
                insets.as_ref(),&mut present,output.as_mut_ptr()))?;
            if present{crate::native_window_insets::sdk::adopt_reference(output.assume_init().into_reference()).map(Some)}else{Ok(None)}
        }))
    }
    /// Original virtual generateDefaultLayoutParams, including real null.
    /// # Safety
    /// Original group/declaring payload/source on its serialized hierarchy owner.
    pub unsafe fn default_layout_params(self:&Arc<Self>,view:&Arc<View>)
        ->Option<Result<Option<Arc<dyn crate::native_view::LayoutParamsObject>>,CallbackFailure>>{
        let method=self.methods.generate_default_layout_params?;
        Some(self.with_receiver(view,|operations,receiver|{
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            failure(method(operations.instance.as_ptr(),receiver,&mut present,output.as_mut_ptr()))?;
            if present{crate::native_view::layout_params_sdk::receiver(output.assume_init().as_reference()).map(Some)}else{Ok(None)}
        }))
    }
    /// Original same-allocation ViewGroup drawing-order virtual. A missing
    /// override selects the original superclass result, never an identity guess.
    /// # Safety
    /// Actual serialized hierarchy owner, complete receiver/image through RETURN.
    pub unsafe fn get_child_drawing_order(self:&Arc<Self>,view:&Arc<View>,count:i32,position:i32)
        ->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.get_child_drawing_order?;
        Some(self.with_receiver(view,|operations,receiver|{
            let mut output=0;failure(method(operations.instance.as_ptr(),receiver,count,position,&mut output))?;
            Ok(output)
        }))
    }
    /// Original selected View.onApplyWindowInsets override. Both directions
    /// retain the original WindowInsets issuer and same immutable allocation.
    /// # Safety
    /// Same main hierarchy owner, complete View/source and class code through
    /// callback, nullable return, error and any foreign release return.
    pub unsafe fn on_apply_window_insets(self:&Arc<Self>,view:&Arc<View>,
        insets:Option<Arc<crate::native_window_insets::WindowInsets>>)
        ->Option<Result<Option<Arc<crate::native_window_insets::WindowInsets>>,CallbackFailure>>{
        let method=self.methods.on_apply_window_insets?;
        Some(self.with_receiver(view,|operations,receiver|{
            let insets=insets.as_ref().map(crate::native_window_insets::sdk::issue_value);
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            failure(method(operations.instance.as_ptr(),receiver,
                insets.as_ref(),&mut present,output.as_mut_ptr()))?;
            if !present{Ok(None)}else{crate::native_window_insets::sdk::adopt_reference(output.assume_init().into_reference()).map(Some)}
        }))
    }
    pub(super) unsafe fn on_create_context_menu(self: &Arc<Self>, view: &Arc<View>,
        menu: &crate::native_menu::MenuBuilder) -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_create_context_menu?;
        Some(self.with_receiver(view, |operations, receiver| {
            let menu = crate::native_menu::export_menu(menu.own_reference()?)?;
            failure(method(operations.instance.as_ptr(), receiver, &menu))
        }))
    }

    pub(super) unsafe fn show_context_menu_for_child(
        self: &Arc<Self>, view: &Arc<View>, child: Option<&super::ViewReference>, point: Option<[f32; 2]>,
    ) -> Option<Result<bool, CallbackFailure>> {
        let method = if point.is_some() {
            self.methods.show_context_menu_for_child_at
        } else {
            self.methods.show_context_menu_for_child
        }?;
        let [x, y] = point.unwrap_or_default();
        Some(self.with_receiver(view, |operations, receiver| {
            let child = child.cloned().map(super::object_owner::result);
            let mut shown = false;
            failure(method(operations.instance.as_ptr(), receiver, child.as_ref(), x, y, &mut shown))?;
            Ok(shown)
        }))
    }

    /// Original group child virtual on the same complete child allocation.
    /// # Safety
    /// Same main owner and original parent/child lifetimes through foreign return.
    pub unsafe fn on_view_added(self:&Arc<Self>,view:&Arc<View>,
        child:&Arc<dyn crate::native_view::ViewObject>,source:Option<&crate::native_view::ViewReference>,
        child_source:Option<&crate::native_view::ViewReference>)->Option<Result<(),CallbackFailure>>{
        let method=self.methods.on_view_added?;
        Some(self.with_group_child(view,child,source,child_source,method))
    }
    /// Original onViewRemoved precedes the nullable hierarchy listener.
    /// # Safety
    /// Same main owner and complete removed child/source through callback return.
    pub unsafe fn on_view_removed(self:&Arc<Self>,view:&Arc<View>,
        child:&Arc<dyn crate::native_view::ViewObject>,source:Option<&crate::native_view::ViewReference>,
        child_source:Option<&crate::native_view::ViewReference>)->Option<Result<(),CallbackFailure>>{
        let method=self.methods.on_view_removed?;
        Some(self.with_group_child(view,child,source,child_source,method))
    }
    // The same actual add/remove arguments remain held through virtual calls,
    // reentry and failure. An existing Full is cloned, never issued again.
    unsafe fn with_group_child(self:&Arc<Self>,view:&Arc<View>,
        child:&Arc<dyn crate::native_view::ViewObject>,source:Option<&crate::native_view::ViewReference>,
        child_source:Option<&crate::native_view::ViewReference>,method:abi::ViewChild)->Result<(),CallbackFailure>{
        let invoke=|ops:&abi::ClassOperations,receiver:&abi::View<'_>|{
            let child=match child_source {
                Some(source)=>{
                    if !source.inward_binding().same_allocation(&crate::native_view::ViewBinding::from_allocation(child)) {
                        return Err(crate::native_view::construction::unpaired("group callback received another actual child source"));
                    }
                    crate::native_view::object_owner::result(source.clone())
                },
                None=>crate::native_view::object_owner::result(child.inherited_view().reference()?),
            };
            failure(method(ops.instance.as_ptr(),receiver,&child))
        };
        match source {
            Some(source)=>source.with_read(|read|self.with_receiver_input(view,Some(read),invoke)),
            None=>self.with_receiver(view,invoke),
        }
    }
    /// Original selected declaring class's XML LayoutParams constructor.
    /// # Safety
    /// Same live XmlBlock cursor and current themed Context on the main owner.
    pub unsafe fn generate_layout_params(self:&Arc<Self>,view:&Arc<View>,
        parser:&mut native_system_resources_client::XmlResourceParser)
        ->Option<Result<Arc<dyn crate::native_view::LayoutParamsObject>,CallbackFailure>>{
        let method=self.methods.generate_layout_params?;
        Some(self.with_receiver(view,|ops,receiver|{
            let context=view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let object=context.retained_context()?;
            let context=crate::native_view::constructor_context::for_inflation(context.clone(),object);
            let parser=parser.sdk_view()?;
            let mut output=std::mem::MaybeUninit::uninit();
            failure(method(ops.instance.as_ptr(),receiver,&context,&parser,output.as_mut_ptr()))?;
            crate::native_view::layout_params_sdk::receiver(output.assume_init().as_reference())
        }))
    }
    /// Same actual parameter object, with the original declaring-class instanceof check.
    /// # Safety
    /// Called synchronously on the original class/main owner.
    pub unsafe fn check_layout_params(self:&Arc<Self>,view:&Arc<View>,
        params:Arc<dyn crate::native_view::LayoutParamsObject>)
        ->Option<Result<bool,CallbackFailure>>{
        let method=self.methods.check_layout_params?;
        Some(self.with_receiver(view,|ops,receiver|{
            let params = super::object_abi::LayoutParams(crate::native_view::layout_params_sdk::reference(params)?);let mut output=false;
            failure(method(ops.instance.as_ptr(),receiver,&params,&mut output))?;Ok(output)
        }))
    }
    /// Original convert-to-declaring-LayoutParams copy constructor.
    /// # Safety
    /// Same complete parameter object, parent/main class and code through return.
    pub unsafe fn copy_layout_params(self:&Arc<Self>,view:&Arc<View>,
        params:Arc<dyn crate::native_view::LayoutParamsObject>)
        ->Option<Result<Arc<dyn crate::native_view::LayoutParamsObject>,CallbackFailure>>{
        let method=self.methods.copy_layout_params?;
        Some(self.with_receiver(view,|ops,receiver|{
            let params = super::object_abi::LayoutParams(crate::native_view::layout_params_sdk::reference(params)?);
            let mut output=std::mem::MaybeUninit::uninit();
            failure(method(ops.instance.as_ptr(),receiver,&params,output.as_mut_ptr()))?;
            crate::native_view::layout_params_sdk::receiver(output.assume_init().as_reference())
        }))
    }
    /// Original declaring payload on its actual owner. The class retains its image.
    pub(super) fn declaring_instance(&self) -> Result<Reference, CallbackFailure> {
        self.local.with(|class| class.operations.instance.clone())
    }

    pub(super) fn sdk_class_identity(&self) -> usize { self.sdk_class_identity }
    pub(super) fn interfaces(&self) -> super::object_abi::InterfaceFacet { self.interfaces }

    pub(super) fn can_handoff(&self) -> bool {
        self.local.can_handoff()
    }

    pub(super) fn prepare_handoff(&self, owner: std::thread::ThreadId) {
        self.local.prepare_handoff(owner);
    }

    pub(super) fn receive_handoff(&self) -> Result<(), CallbackFailure> {
        self.local.receive_handoff()
    }

    pub(super) fn abandon_handoff(&self) {
        self.local.abandon_handoff();
    }
    /// Called by the selected same-LoadedApk constructor with that image's real
    /// code lease, before the original styled-superconstructor can call overrides.
    /// # Safety
    /// The caller is on the constructing Looper or owns the detached handoff.
    /// Callbacks implement exactly
    /// the declaring class's methods, never unwind, and never treat an ordinary
    /// borrowed receiver as an inward field or weaken an escaping API reference.
    /// A supplied declaration-name span is valid immutable UTF-8 through this
    /// call; its bytes are copied before return and no pointer escapes.
    pub(super) unsafe fn new(operations: &abi::ClassOperations, source: native_application_abi::SourceLease)
        -> Result<Arc<Self>, CallbackFailure> {
        if operations.struct_size != std::mem::size_of::<abi::ClassOperations>() as u32
            || operations.version != abi::ClassOperations::VERSION || operations.instance.as_ptr().is_null()
            || operations.sdk_class_identity == 0
            || !(-1..=1).contains(&operations.constant_has_overlapping_rendering)
            || !(-1..=1).contains(&operations.constant_delay_child_pressed_state) {
            return Err(CallbackFailure::new(InvalidClassMethods));
        }
        // code is already rooted by resident Frame before the foreign retain.
        // Function-pointer presence is immutable resident metadata. Inherited
        // parent LP calls can select the native superclass without touching Rc.
        let methods=Methods::new(operations);
        let overlap = match methods.constant_has_overlapping_rendering {
            -1 => None, 0 => Some(false), _ => Some(true),
        };
        let name = &operations.declaration_name;
        let declaration_name = copy_declaration_name(name.data, name.length)?;
        let declaration_simple_name = copy_declaration_name(name.simple_data, name.simple_length)?;
        let sdk_class_identity = operations.sdk_class_identity;
        let interfaces = operations.interfaces;
        let mut operations=operations.clone();
        // This was a constructor-only loan, not another resident APP pointer.
        operations.declaration_name = abi::DeclarationName::absent();
        let local=LocalClass{operations};
        let local = OwnedClass::new(local, Some(source))?;
        Ok(Arc::new(Self { storage: std::mem::ManuallyDrop::new(ApplicationClassData {
            local, methods, overlap, declaration_name, declaration_simple_name, sdk_class_identity,
            interfaces,
        }) }))
    }

    /// Actual diagnostic name copied from the constructor, never a Class value.
    pub fn declaration_name(&self) -> Result<&Arc<Vec<u16>>, CallbackFailure> {
        self.declaration_name.as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "actual native View omitted its declaration name")))
    }

    pub(in crate::native_view) fn declaration_simple_name(&self) -> Option<&[u16]> {
        self.declaration_simple_name.as_deref().map(Vec::as_slice)
    }

    /// Same original computeScroll virtual called during first display-list draw.
    /// # Safety
    /// Actual serialized hierarchy and complete same View/source through RETURN.
    pub unsafe fn compute_scroll(self:&Arc<Self>,view:&Arc<View>)->Option<Result<(),CallbackFailure>>{
        let method=self.methods.compute_scroll?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver))))
    }
    /// Original computeHorizontalScrollRange on this same declaring instance.
    /// # Safety
    /// Actual hierarchy owner and complete receiver/class/image through callback and CF RETURN.
    pub unsafe fn compute_horizontal_scroll_range(self:&Arc<Self>,view:&Arc<View>)->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.compute_horizontal_scroll_range?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut output=0;failure(method(ops.instance.as_ptr(),receiver,&mut output))?;Ok(output)
        }))
    }
    /// Original computeHorizontalScrollOffset on this same declaring instance.
    /// # Safety
    /// Actual hierarchy owner and complete receiver/class/image through callback and CF RETURN.
    pub unsafe fn compute_horizontal_scroll_offset(self:&Arc<Self>,view:&Arc<View>)->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.compute_horizontal_scroll_offset?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut output=0;failure(method(ops.instance.as_ptr(),receiver,&mut output))?;Ok(output)
        }))
    }
    /// Original computeHorizontalScrollExtent on this same declaring instance.
    /// # Safety
    /// Actual hierarchy owner and complete receiver/class/image through callback and CF RETURN.
    pub unsafe fn compute_horizontal_scroll_extent(self:&Arc<Self>,view:&Arc<View>)->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.compute_horizontal_scroll_extent?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut output=0;failure(method(ops.instance.as_ptr(),receiver,&mut output))?;Ok(output)
        }))
    }
    /// Original computeVerticalScrollRange on this same declaring instance.
    /// # Safety
    /// Actual hierarchy owner and complete receiver/class/image through callback and CF RETURN.
    pub unsafe fn compute_vertical_scroll_range(self:&Arc<Self>,view:&Arc<View>)->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.compute_vertical_scroll_range?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut output=0;failure(method(ops.instance.as_ptr(),receiver,&mut output))?;Ok(output)
        }))
    }
    /// Original computeVerticalScrollOffset on this same declaring instance.
    /// # Safety
    /// Actual hierarchy owner and complete receiver/class/image through callback and CF RETURN.
    pub unsafe fn compute_vertical_scroll_offset(self:&Arc<Self>,view:&Arc<View>)->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.compute_vertical_scroll_offset?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut output=0;failure(method(ops.instance.as_ptr(),receiver,&mut output))?;Ok(output)
        }))
    }
    /// Original computeVerticalScrollExtent on this same declaring instance.
    /// # Safety
    /// Actual hierarchy owner and complete receiver/class/image through callback and CF RETURN.
    pub unsafe fn compute_vertical_scroll_extent(self:&Arc<Self>,view:&Arc<View>)->Option<Result<i32,CallbackFailure>>{
        let method=self.methods.compute_vertical_scroll_extent?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut output=0;failure(method(ops.instance.as_ptr(),receiver,&mut output))?;Ok(output)
        }))
    }
    /// Original onScrollChanged dispatch on this same allocating class.
    /// # Safety
    /// Actual hierarchy owner and complete receiver survive callback/CF RETURN.
    pub unsafe fn on_scroll_changed(self:&Arc<Self>,view:&Arc<View>,position:[i32;2],old:[i32;2])
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.on_scroll_changed?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,
            position[0],position[1],old[0],old[1]))))
    }
    /// Original selected verifyDrawable override receives the actual SAME
    /// Drawable, not its native handle reinterpreted by an APP.
    /// # Safety
    /// Same main owner and accepted live Drawable through callback/CF release.
    pub unsafe fn verify_drawable(self:&Arc<Self>,view:&Arc<View>,who:*const std::ffi::c_void)
        ->Option<Result<bool,CallbackFailure>>{
        let method=self.methods.verify_drawable?;
        Some(self.with_receiver(view,|ops,receiver|{
            let who = native_drawable_client::class_abi::DrawableValue::from_owner(
                crate::native_graphics_drawable::sdk_reference_for_instance(who));
            let mut accepted=false;failure(method(ops.instance.as_ptr(),receiver,&who,&mut accepted))?;Ok(accepted)
        }))
    }

    /// Original TextView.onTextChanged argument remains an opaque SAME original
    /// CharSequence. BTV ignores it, but no eager toString/length is added here.
    /// # Safety
    /// Same MAIN TextView/class and original rooted text through callback/CF.
    pub unsafe fn on_text_changed(self:&Arc<Self>,view:&Arc<View>,text:&Reference,
        start:i32,before:i32,after:i32)->Option<Result<(),CallbackFailure>>{
        let method=self.methods.on_text_changed?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,text,start,before,after))))
    }

    /// Same original nullable delegate argument. The View source and delegate's
    /// independent constructor root cover projection, callback and release RETURN.
    /// # Safety
    /// Original main View/declaring class, with a same-owner delegate API result.
    pub unsafe fn set_accessibility_delegate(self:&Arc<Self>,view:&Arc<View>,delegate:Option<&Reference>)
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.set_accessibility_delegate?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,
            delegate.map_or(std::ptr::null(),|value|value)))))
    }

    unsafe fn with_receiver<T>(self: &Arc<Self>, view: &Arc<View>,
        invoke: impl FnOnce(&abi::ClassOperations, &abi::View<'_>) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        self.with_receiver_input(view, None, invoke)
    }

    unsafe fn with_receiver_input<T>(self: &Arc<Self>, view: &Arc<View>,
        read: Option<&crate::native_view::ViewReadLoan<'_>>,
        invoke: impl FnOnce(&abi::ClassOperations, &abi::View<'_>) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let result = (|| {
            super::object_owner::check_ui_owner(view)?;
            let receiver = match read {
                Some(read) => {
                    if !std::ptr::eq(read.view(), view.as_ref()) {
                        return Err(crate::native_view::construction::unpaired("requestLayout callback has another functional receiver"));
                    }
                    match read.receiver.full_receiver() {
                        Some(full) => full.as_reference(),
                        None => crate::native_view::object_owner::read_reference(read.receiver),
                    }
                }
                None => view.reference()?.as_reference(),
            };
            let scope = ();
            let receiver = abi::View::issue(receiver, &scope);
            self.local.with(|local| invoke(&local.operations, &receiver))?
        })();
        // A Full can have a newer current by the time this callback fails.
        // Retain the exact entry read, including its old Selected, as well.
        // The failure's original operations/payload may themselves be APP code.
        // A resident CF guard holds this SAME class/image through its last readout
        // and final payload release RETURN, not just until this callback returns.
        result
    }

    // requestLayout's actual overrides only synchronously forward/suppress
    // this same receiver. Other callbacks keep the independent Full path.
    pub(super) unsafe fn request_layout_in_read(self: &Arc<Self>, view: &Arc<View>,
        read: &crate::native_view::ViewReadLoan<'_>) -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.request_layout?;
        Some(self.with_receiver_input(view, Some(read), |ops, receiver|
            failure(method(ops.instance.as_ptr(), receiver))))
    }

    /// Original constant method bodies such as ScrimView's unconditional false.
    /// This reads immutable class metadata only, never a main-local Rc off-thread.
    pub fn constant_overlap(&self) -> Option<bool> {
        // This value is copied at construction, rather than inspecting LocalClass.
        self.overlap
    }

    /// Same APP override, including original pre-field-initializer calls.
    /// # Safety
    /// Original main constructor/callback and complete code/source remain live.
    pub unsafe fn on_create_drawable_state(self:&Arc<Self>,view:&Arc<View>,extra:i32)
        ->Option<Result<Option<crate::native_view::DrawableState>,CallbackFailure>>{
        let method=self.methods.on_create_drawable_state?;
        Some(self.with_receiver(view,|ops,receiver|{
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            failure(method(ops.instance.as_ptr(),receiver,extra,&mut present,output.as_mut_ptr()))?;
            if !present{Ok(None)}else{crate::native_view::drawable_state_from_reference(&output.assume_init()).map(Some)}
        }))
    }
    /// Original setTextColor(int) virtual, with same typed receiver.
    /// # Safety
    /// Same main TextView/declaring image through callback and failure release.
    pub unsafe fn set_text_color(self:&Arc<Self>,view:&Arc<View>,color:u32)
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.set_text_color?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,color))))
    }
    /// Original nullable ColorStateList virtual argument, borrowed synchronously.
    /// # Safety
    /// Same main TextView/declaring image; ColorStateList issuer remains retained.
    pub unsafe fn set_text_color_list(self:&Arc<Self>,view:&Arc<View>,
        color:Option<&native_color_state_list_client::ColorStateList>)
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.set_text_color_list?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,
            color.map_or(std::ptr::null(),|color|color.as_native_handle())))))
    }

    /// Declaring class's onMeasure; None preserves the native superclass body.
    /// # Safety
    /// Use this actual View on its original serialized declaring/hierarchy caller.
    /// Retain its complete fields, payload and code through the callback and release RETURN.
    pub unsafe fn on_measure(self: &Arc<Self>, view: &Arc<View>, width: i32, height: i32)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_measure?;
        Some(self.with_receiver(view, |ops, receiver|
            failure(method(ops.instance.as_ptr(), receiver, width, height))))
    }
    /// Declaring class's onLayout with the original changed bit and coordinates.
    /// # Safety
    /// The bounds and changed bit belong to this same complete View on its original
    /// hierarchy caller; retain receiver, fields and declaring code through callback/CF release.
    pub unsafe fn on_layout(self: &Arc<Self>, view: &Arc<View>, changed: bool,
        bounds: [i32; 4]) -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_layout?;
        Some(self.with_receiver(view, |ops, receiver| failure(method(ops.instance.as_ptr(),
            receiver, changed, bounds[0], bounds[1], bounds[2], bounds[3]))))
    }

    /// # Safety
    /// Same complete View and configuration on the original dispatch owner.
    pub unsafe fn on_configuration_changed(self: &Arc<Self>, view: &Arc<View>,
        configuration: Option<&crate::native_configuration::ConfigurationReference>,
    ) -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_configuration_changed?;
        let configuration = configuration.map(crate::native_configuration::ConfigurationReference::sdk_reference);
        Some(self.with_receiver(view, |ops, receiver| failure(method(
            ops.instance.as_ptr(), receiver, configuration.as_ref()
                .map_or(std::ptr::null(), std::ptr::from_ref),
        ))))
    }
    /// Declaring class's size callback; no duplicate View field is written here.
    /// # Safety
    /// Invoke on the original serialized View caller with its actual new/old sizes.
    /// The complete receiver, fields and declaring image survive callback and failure release RETURN.
    pub unsafe fn on_size_changed(self: &Arc<Self>, view: &Arc<View>, size: [i32; 4])
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_size_changed?;
        Some(self.with_receiver(view, |ops, receiver| failure(method(ops.instance.as_ptr(),
            receiver, size[0], size[1], size[2], size[3]))))
    }
    /// Original cancelLongPress callback on the same actual declaring component.
    /// # Safety
    /// Same UI View/code/source through queue retirement and callback RETURN.
    pub unsafe fn cancel_long_press(self:&Arc<Self>,view:&Arc<View>)->Option<Result<(),CallbackFailure>>{
        let method=self.methods.cancel_long_press?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver))))
    }
    /// Original public View.draw callback, distinct from onDraw and dispatchDraw.
    /// # Safety
    /// Actual View/Canvas/code on the serialized drawing owner through failure RETURN.
    pub unsafe fn public_draw(self:&Arc<Self>,view:&Arc<View>,canvas:&crate::native_view::DrawingCanvas<'_>)
        ->Option<Result<(),CallbackFailure>> {
        let method=self.methods.public_draw?;Some(self.draw(view,canvas,method))
    }
    /// Original protected draw callback using a strong SAME Canvas API argument.
    /// # Safety
    /// The same View and live Canvas belong to this original drawing caller. Their
    /// complete sources and declaring image survive the borrowed draw, CF and foreign release RETURN.
    pub unsafe fn on_draw(self: &Arc<Self>, view: &Arc<View>, canvas: &crate::native_view::DrawingCanvas<'_>)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_draw?;
        Some(self.draw(view, canvas, method))
    }
    /// Original custom dispatchDraw; the subclass invokes its real super body explicitly.
    /// # Safety
    /// Retain this actual View/hierarchy, its live Canvas and declaring code on the
    /// original drawing caller through child/custom drawing, CF and foreign release RETURN.
    pub unsafe fn dispatch_draw(self: &Arc<Self>, view: &Arc<View>, canvas: &crate::native_view::DrawingCanvas<'_>)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.dispatch_draw?;
        Some(self.draw(view, canvas, method))
    }
    unsafe fn draw(self: &Arc<Self>, view: &Arc<View>, canvas: &crate::native_view::DrawingCanvas<'_>, method: abi::Draw)
        -> Result<(), CallbackFailure> {
        self.with_receiver(view, |ops, receiver| {
            let canvas = canvas.api_view()?;
            failure(method(ops.instance.as_ptr(), receiver, &canvas))
        })
    }
    /// Original protected onSetAlpha result, including pre-field-initializer calls.
    /// # Safety
    /// Use this same View and declaring payload on their original constructor or
    /// hierarchy caller, keeping complete fields/code through the callback.
    pub unsafe fn on_set_alpha(self: &Arc<Self>, view: &Arc<View>, alpha: i32)
        -> Option<Result<bool, CallbackFailure>> {
        let method = self.methods.on_set_alpha?;
        Some(self.with_receiver(view, |ops, receiver| {
            let mut output = false;
            failure(method(ops.instance.as_ptr(), receiver, alpha, &mut output))?;
            Ok(output)
        }))
    }
}

macro_rules! void_method {
    ($($name:ident;)*) => { impl ApplicationClass { $(
        #[doc = concat!("Original declaring class's ", stringify!($name), " callback.")]
        pub unsafe fn $name(self: &Arc<Self>, view: &Arc<View>) -> Option<Result<(), CallbackFailure>> {
            let method = self.methods.$name?;
            Some(self.with_receiver(view, |ops, receiver| failure(method(ops.instance.as_ptr(), receiver))))
        }
    )* } };
}
void_method! { on_finish_inflate; on_attached_to_window; on_detached_from_window; request_layout; on_action_view_expanded; on_action_view_collapsed; toggle_checked; }
macro_rules! bool_method {
    ($($name:ident;)*) => { impl ApplicationClass { $(
        #[doc = concat!("Original declaring class's ", stringify!($name), " callback.")]
        pub unsafe fn $name(self: &Arc<Self>, view: &Arc<View>, value: bool)
            -> Option<Result<(), CallbackFailure>> {
            let method = self.methods.$name?;
            Some(self.with_receiver(view, |ops, receiver| failure(method(ops.instance.as_ptr(), receiver, value))))
        }
    )* } };
}
bool_method! { on_window_focus_changed; on_visibility_aggregated; }

impl ApplicationClass {
    pub(crate) unsafe fn set_checked(self: &Arc<Self>, view: &Arc<View>, read: impl FnOnce() -> Result<bool, CallbackFailure>)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.set_checked?;
        Some(read().and_then(|checked| self.with_receiver(view, |ops, receiver| {
            failure(method(ops.instance.as_ptr(), receiver, checked))
        })))
    }

    pub(crate) fn implements_checkable(&self) -> bool {
        let methods = self.methods;
        methods.set_checked.is_some() && methods.is_checked.is_some() && methods.toggle_checked.is_some()
    }

    pub(crate) unsafe fn query_checked(self: &Arc<Self>, view: &Arc<View>) -> Option<Result<bool, CallbackFailure>> {
        let method = self.methods.is_checked?;
        Some(self.with_receiver(view, |ops, receiver| {
            let mut checked = false;
            failure(method(ops.instance.as_ptr(), receiver, &mut checked))?;
            Ok(checked)
        }))
    }
}
impl ApplicationClass {
    /// Original virtual setPadding; the same declaring payload/source is held to RETURN.
    /// # Safety
    /// The same complete View, padding arguments and declaring fields/code remain
    /// on their original serialized caller through reentrant layout/outline callbacks and CF release.
    pub unsafe fn set_padding(self:&Arc<Self>,view:&Arc<View>,padding:[i32;4])
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.set_padding?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,
            padding[0],padding[1],padding[2],padding[3]))))
    }
    /// Same declaring class's public setBackgroundColor override.
    /// # Safety
    /// Retain the same View, actual Drawable fields and declaring code on their
    /// original serialized caller through the override, callbacks and failure release RETURN.
    pub unsafe fn set_background_color(self: &Arc<Self>, view: &Arc<View>, color: u32)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.set_background_color?;
        Some(self.with_receiver(view, |ops, receiver|
            failure(method(ops.instance.as_ptr(), receiver, color))))
    }
    /// Original visibility callback with the SAME changed View argument rooted.
    /// # Safety
    /// changed is the original changed View, which may be a different descendant.
    /// Retain both complete View sources and declaring code on the original hierarchy caller through CF/release.
    pub unsafe fn on_visibility_changed(self: &Arc<Self>, view: &Arc<View>,
        changed: &crate::native_view::ViewReadLoan<'_>, value: i32) -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_visibility_changed?;
        // Only a real foreign override can retain the changed View. The
        // Native/default callback above does not need to reissue its graph.
        // Present methods keep the original changed-Full then receiver-Full
        // acquisition order, and both complete values survive foreign RETURN.
        let changed = match changed.rooted() {
            Ok(changed) => changed,
            // No new argument/receiver was accepted. Its partial failure already
            // owns the original source; this resident guard keeps class/code.
            Err(error) => return Some(Err(error)),
        };
        // Once arguments are complete, use with_receiver's ORIGINAL paired
        // receiver/class-code contract. Do not add an unfenced duplicate class
        // holder outside it; changed remains independently rooted on CF too.
        Some(self.with_receiver(view, |ops, receiver| {
            let scope = ();
            let changed = abi::View::issue(changed.as_reference(), &scope);
            failure(method(ops.instance.as_ptr(), receiver, &changed, value))
        }))
    }
    /// Original declaring class's onWindowVisibilityChanged callback.
    /// # Safety
    /// Use the actual retained View on its original hierarchy caller with the same
    /// window visibility; keep its fields and declaring code through callback/CF release RETURN.
    pub unsafe fn on_window_visibility_changed(self: &Arc<Self>, view: &Arc<View>, value: i32)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.on_window_visibility_changed?;
        Some(self.with_receiver(view, |ops, receiver| failure(method(ops.instance.as_ptr(), receiver, value))))
    }
    /// Original public visibility setter for the same declaring receiver.
    /// # Safety
    /// Run on the serialized View owner and retain the receiver through callback return.
    pub unsafe fn set_visibility(self: &Arc<Self>, view: &Arc<View>, visibility: i32,
        read: Option<&crate::native_view::ViewReadLoan<'_>>)
        -> Option<Result<(), CallbackFailure>> {
        let method = self.methods.set_visibility?;
        Some(self.with_receiver_input(view, read, |ops, receiver|
            failure(method(ops.instance.as_ptr(), receiver, visibility))))
    }
    /// Immutable absence is checked before any MAIN payload borrow.
    /// # Safety
    /// A present override runs on its original declaring/hierarchy caller with the
    /// same complete View and fields/code retained through callback and foreign release RETURN.
    pub unsafe fn on_rtl_properties_changed(self:&Arc<Self>,view:&Arc<View>,value:i32)
        ->Option<Result<(),CallbackFailure>>{
        let method=self.methods.on_rtl_properties_changed?;
        Some(self.with_receiver(view,|ops,receiver|failure(method(ops.instance.as_ptr(),receiver,value))))
    }
}
unsafe fn failure(error: *mut std::ffi::c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(error)) }
}
#[derive(Debug)]
struct InvalidClassMethods;
impl std::fmt::Display for InvalidClassMethods {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("View constructor's declaring-image method table is not its paired API layout")
    }
}
impl std::error::Error for InvalidClassMethods {}

// Only the enclosing unsafe constructor calls this while the source span lives.
unsafe fn copy_declaration_name(data: *const u8, length: usize)
    -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
    if data.is_null() {
        return if length == 0 { Ok(None) }
            else { Err(CallbackFailure::new(InvalidClassMethods)) };
    }
    if length > isize::MAX as usize {
        return Err(CallbackFailure::new(InvalidClassMethods));
    }
    let bytes = std::slice::from_raw_parts(data, length);
    let name = std::str::from_utf8(bytes)
        .map_err(|_| CallbackFailure::new(InvalidClassMethods))?;
    let mut owned = Vec::new();
    owned.try_reserve_exact(name.encode_utf16().count())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    owned.extend(name.encode_utf16());
    Ok(Some(Arc::new(owned)))
}
