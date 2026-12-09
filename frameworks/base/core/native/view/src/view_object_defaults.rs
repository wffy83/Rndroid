// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View inherited behavior, emitted once in its declaring owner.
//! The shared bodies receive the SAME most-derived receiver and use its virtual
//! methods. Vtable entries keep only a thin forwarding body; no object, retain,
//! registry or new callback protocol is introduced. Constant bodies stay inline.
//! Keep local static state and existing concrete overrides in lib.rs.
use super::*;

macro_rules! view_default_function {
    (shared [$( $safety:tt )*] $(#[$attr:meta])* fn $name:ident
        ($receiver:ident $(, $arg:ident: $ty:ty)*) -> $ret:ty $body:block) => {
        $(#[$attr])*
        #[inline(never)]
        pub(super) $( $safety )* fn $name($receiver: &dyn ViewObject $(, $arg: $ty)*) -> $ret $body
    };
    (inline $($tokens:tt)*) => {};
}
macro_rules! view_default_method {
    (shared [$( $safety:tt )*] $(#[$attr:meta])* fn $name:ident
        ($receiver:ident $(, $arg:ident: $ty:ty)*) -> $ret:ty $body:block) => {
        $(#[$attr])*
        $( $safety )* fn $name(&self $(, $arg: $ty)*) -> $ret {
            $crate::native_view::view_object_defaults::$name(
                $crate::native_view::AsViewObject::as_view_object(self) $(, $arg)*)
        }
    };
    (inline [$( $safety:tt )*] $(#[$attr:meta])* fn $name:ident
        ($receiver:ident $(, $arg:ident: $ty:ty)*) -> $ret:ty $body:block) => {
        $(#[$attr])*
        $( $safety )* fn $name(&$receiver $(, $arg: $ty)*) -> $ret $body
    };
}
// One declaration supplies the trait/vtable entry and its original owner body.
macro_rules! define_view_object_defaults {
    ($( $(#[$attr:meta])* [$kind:ident $( $safety:tt )*] fn $name:ident
        ($receiver:ident $(, $arg:ident: $ty:ty)* $(,)?) -> $ret:ty $body:block)*) => {
        $(view_default_function!($kind [$( $safety )*] $(#[$attr])*
            fn $name($receiver $(, $arg: $ty)*) -> $ret $body);)*
        macro_rules! view_object_defaults {
            () => { $(view_default_method!($kind [$( $safety )*] $(#[$attr])*
                fn $name($receiver $(, $arg: $ty)*) -> $ret $body);)* };
        }
    };
}

define_view_object_defaults! {
    /// Host of the original parentless OverlayViewGroup.
    [inline] fn overlay_host(self) -> Option<Arc<View>> { None }
    /// Original onHoverEvent handling on the concrete View after child dispatch.
    /// # Safety
    /// The same live MotionEvent and View remain on their original hierarchy owner.
    [shared unsafe] fn on_hover_event(receiver_object, event: &crate::native_motion_event::MotionEvent)
        -> Result<bool, CallbackFailure> {
        receiver_object.inherited_view().on_hover_event_super(receiver_object, event)
    }
    /// Original generic motion event on the retained View.
    /// # Safety
    /// The same event and View hierarchy stay live on their UI owner.
    [inline unsafe] fn on_generic_motion_event(self, _event: &crate::native_motion_event::MotionEvent)
        -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original virtual View.scrollTo; ScrollView clamps to its own content bounds.
    /// # Safety
    /// Same UI hierarchy and View source through notifications and invalidation.
    [shared unsafe] fn scroll_to(receiver_object, x: i32, y: i32) -> Result<(), CallbackFailure> {
        receiver_object.inherited_view().scroll_to(x, y)
    }
    /// # Safety
    /// Same actual parent and descendants, serialized on the owning Looper.
    [inline unsafe] fn on_start_nested_scroll(self, _child: &ViewReference, _target: &ViewReference,
        _axes: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    /// # Safety
    /// Same actual parent and descendants, serialized on the owning Looper.
    [shared unsafe] fn on_nested_scroll_accepted(receiver_object, _child: &ViewReference,
        _target: &ViewReference, axes: i32) -> Result<(), CallbackFailure> {
        if let Some(group) = receiver_object.inherited_group() { group.set_nested_scroll_axes(axes); }
        Ok(())
    }
    /// # Safety
    /// Same actual parent and descendants, serialized on the owning Looper.
    [shared unsafe] fn on_stop_nested_scroll(receiver_object, _target: &ViewReference) -> Result<(), CallbackFailure> {
        receiver_object.inherited_view().stop_nested_scroll()?;
        if let Some(group) = receiver_object.inherited_group() { group.set_nested_scroll_axes(0); }
        Ok(())
    }
    /// # Safety
    /// Same actual parent and descendants, serialized on the owning Looper.
    [shared unsafe] fn on_nested_scroll(receiver_object, _target: &ViewReference,
        consumed: [i32; 2], unconsumed: [i32; 2]) -> Result<(), CallbackFailure> {
        receiver_object.inherited_view().dispatch_nested_scroll(consumed, unconsumed, None)?;
        Ok(())
    }
    /// # Safety
    /// Same actual parent and descendants and exclusive consumed output on their Looper.
    [shared unsafe] fn on_nested_pre_scroll(receiver_object, _target: &ViewReference,
        delta: [i32; 2], consumed: &mut [i32; 2]) -> Result<(), CallbackFailure> {
        receiver_object.inherited_view().dispatch_nested_pre_scroll(delta, Some(consumed), None)?;
        Ok(())
    }
    /// # Safety
    /// Same actual parent and descendants, serialized on the owning Looper.
    [shared unsafe] fn on_nested_fling(receiver_object, _target: &ViewReference,
        velocity: [f32; 2], consumed: bool) -> Result<bool, CallbackFailure> {
        receiver_object.inherited_view().dispatch_nested_fling(velocity, consumed)
    }
    /// # Safety
    /// Same actual parent and descendants, serialized on the owning Looper.
    [shared unsafe] fn on_nested_pre_fling(receiver_object, _target: &ViewReference,
        velocity: [f32; 2]) -> Result<bool, CallbackFailure> {
        receiver_object.inherited_view().dispatch_nested_pre_fling(velocity)
    }
    /// # Safety
    /// Same View and UI owner through accessibility notification.
    [shared unsafe] fn set_state_description(receiver_object, value: Option<crate::native_spannable::TextLease>) -> Result<(), CallbackFailure> {
        receiver_object.inherited_view().set_state_description_super(value)
    }
    /// Additional original DecorView.mWindow physical relation. Ordinary View
    /// allocations have no such slot; this says nothing about their Fields.
    /// Decor's original owner overrides this with its same weak MAIN transport.
    /// No Rc borrow, source acquisition or APP callback is allowed here.
    [inline] fn capture_decor_window(self) -> Result<Option<ContextOwnerPayloadPin>,
        native_application_abi::fields::PayloadCaptureStatus> { Ok(None) }
    /// Original virtual enabled body; TextView supplies its real override.
    /// # Safety
    /// Use this complete View on its original serialized hierarchy caller, retaining
    /// Context, actual Drawables and component/code through virtual callbacks and CF release RETURN.
    [shared unsafe] fn set_enabled_in_read(receiver_object,enabled:bool,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_enabled_super(enabled,read)
    }
    /// Original virtual key dispatch on the same complete receiver/hierarchy.
    /// # Safety
    /// The original UI owner retains this complete View and event through release.
    /// Original pre-IME dispatch follows the same focused-child route; the base
    /// View.onKeyPreIme has no handling behavior.
    /// # Safety
    /// Same UI hierarchy/event and source through callback and failure RETURN.
    [shared unsafe] fn dispatch_key_event_pre_ime(receiver_object, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        // An APP class without a dispatchKeyEventPreIme override inherits the native
        // superclass route below, exactly like an absent dispatchKeyEvent slot.
        if let Some(result) = view.application_class()
            .and_then(|class| class.dispatch_key_event(&view, event, true)) {
            return result;
        }
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_key_pre_ime(event),
            None => <dyn ViewObject as ViewObject>::on_key_pre_ime(receiver_object,event.key_code(), event),
        }
    }
    /// Original focused rectangle, including the TextView selection override.
    /// # Safety
    /// Read the same complete View on its live hierarchy owner.
    [shared unsafe] fn focused_rectangle(receiver_object, read: &ViewReadLoan<'_>) -> Result<[i32; 4], CallbackFailure> {
        if let Some(text) = <dyn ViewObject as ViewObject>::text_view_superclass(receiver_object) {
            return unsafe { text.text_focus_rect(read) };
        }
        Ok(read.view().drawing_rect())
    }
    /// Original ViewGroup.requestChildRectangleOnScreen base returns false; scrolling
    /// containers override it on their own allocation.
    /// # Safety
    /// Same UI group and rectangle through RETURN.
    [inline unsafe] fn request_child_rectangle_on_screen(self, _child: &ViewReference, _rect: &mut [i32; 4], _immediate: bool) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original base View.onKeyPreIme returns false.
    /// # Safety
    /// Same UI receiver/event and source through RETURN.
    [inline unsafe] fn on_key_pre_ime(self, _code: i32, _event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original recursive unhandled-key dispatch; null means no actual listener consumed.
    /// # Safety
    /// Same UI hierarchy/event and source through callbacks and failure RETURN.
    [shared unsafe] fn dispatch_unhandled_key_event(receiver_object, event: &crate::native_key_event::KeyEvent) -> Result<Option<ViewReference>, CallbackFailure> {
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { return group.dispatch_unhandled_key(event); }
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if view.on_unhandled_key_event(event)? { return view.reference().map(Some); }
        Ok(None)
    }
    /// Dispatches the key event through this View allocation.
    /// # Safety
    /// Keep this allocation, the event, and their object/image source leases live
    /// on the owning UI thread until dispatch and callback release return.
    [shared unsafe] fn dispatch_key_event(receiver_object, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class| class.dispatch_key_event(&view, event, false)) {
            return result;
        }
        <dyn ViewObject as ViewObject>::dispatch_key_event_super(receiver_object, event)
    }
    /// Original unqualified View/ViewGroup super dispatch with the same event.
    /// # Safety
    /// Same original UI owner, focused children and event through return.
    [shared unsafe] fn dispatch_key_event_super(receiver_object, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_key_event_super(receiver_object, event),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_key_event_super(receiver_object, event),
        }
    }
    /// Original virtual touch dispatch; Group target traversal is a separate body.
    /// # Safety
    /// Same UI owner, actual event and View/image through callback RETURN.
    [shared unsafe] fn dispatch_touch_event(receiver_object, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class| class.dispatch_touch_event(&view, event)) { return result; }
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_touch_event_super(receiver_object, event),
            None => view.dispatch_touch_event_super(receiver_object, event),
        }
    }
    /// Original ViewGroup interception virtual.
    /// # Safety
    /// Same UI receiver/event and class code through callback RETURN.
    [shared unsafe] fn on_intercept_touch_event(receiver_object, event:&crate::native_motion_event::MotionEvent)->Result<bool,CallbackFailure>{
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|class.intercept_touch_event(&view,event)){return result;}
        <dyn ViewObject as ViewObject>::on_intercept_touch_event_super(receiver_object,event)
    }
    /// Actual native ViewGroup superclass, overridden by original widget owners.
    /// # Safety
    /// Same actual UI receiver/event through RETURN.
    [shared unsafe] fn on_intercept_touch_event_super(receiver_object,event:&crate::native_motion_event::MotionEvent)->Result<bool,CallbackFailure>{
        <dyn ViewObject as ViewObject>::inherited_group(receiver_object).ok_or_else(||construction::unpaired("touch interception requires ViewGroup"))?
            .on_intercept_touch_event_super(event)
    }
    /// Original Group requestDisallowInterceptTouchEvent virtual.
    /// # Safety
    /// Same UI hierarchy/source through ancestor and APP callbacks.
    [shared unsafe] fn request_disallow_intercept_touch_event(receiver_object,disallow:bool)->Result<(),CallbackFailure>{
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|class.request_disallow_intercept(&view,disallow)){return result;}
        <dyn ViewObject as ViewObject>::inherited_group(receiver_object).ok_or_else(||construction::unpaired("interception request requires ViewGroup"))?
            .request_disallow_intercept_super(disallow)
    }
    /// Original View pointer eligibility: visible or an actual running Animation reference.
    [shared] fn can_receive_pointer_events(receiver_object)->Result<bool,CallbackFailure>{
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(eligible) = view.application_class().and_then(|class| class.can_receive_pointer_events()) {
            return Ok(eligible);
        }
        let fields=view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(fields.view_flags & 0x0c == 0 || fields.current_animation.is_some())
    }
    /// Original virtual onTouchEvent, with the same actual native superclass.
    /// # Safety
    /// Same UI receiver, event and source through callbacks and queue acceptance.
    [shared unsafe] fn on_touch_event(receiver_object, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class| class.on_touch_event(&view, event)) { return result; }
        <dyn ViewObject as ViewObject>::on_touch_event_super(receiver_object,event)
    }
    /// Selected native superclass body; original widget overrides supply their own body.
    /// # Safety
    /// Same actual receiver/event/owner through RETURN.
    [shared unsafe] fn on_touch_event_super(receiver_object, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_touch_event_super(receiver_object, event)
    }
    /// Original overridable obscured-window filter, before touch delivery.
    /// # Safety
    /// Same actual UI receiver/event and declaring callback code.
    [shared unsafe] fn on_filter_touch_event_for_security(receiver_object, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class| class.filter_touch_event(&view, event)) { return result; }
        Ok(view.filter_touch_for_security(event))
    }
    /// Original ViewGroup delay query and constructor-declared constant APP overrides.
    [shared] fn should_delay_child_pressed_state(receiver_object) -> bool {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).application_class().and_then(|class| class.delay_child_pressed_state())
            .unwrap_or_else(|| <dyn ViewObject as ViewObject>::should_delay_child_pressed_state_super(receiver_object))
    }
    /// ViewGroup's true default; original layout subclasses return false.
    [shared] fn should_delay_child_pressed_state_super(receiver_object) -> bool {
        // Existing typed superclass facets preserve inherited Frame/Linear bodies.
        // ScrollView supplies its own true override; no class-name inference.
        <dyn ViewObject as ViewObject>::frame_layout_superclass(receiver_object).is_none() && <dyn ViewObject as ViewObject>::linear_layout_superclass(receiver_object).is_none()
    }
    /// Original confirm-key superclass body; actual TextView supplies its override.
    /// # Safety
    /// Same retained receiver/event on the original UI owner.
    [shared unsafe] fn on_key_down(receiver_object, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_key_down_super(receiver_object, code, event)
    }
    /// Original View.onKeyLongPress returns false.
    /// # Safety
    /// Same actual receiver/event on its original UI owner.
    [inline unsafe] fn on_key_long_press(self, _code: i32, _event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original confirm-key release and normal click dispatch.
    /// # Safety
    /// Same retained receiver/event/source through virtual work and queue retirement.
    [shared unsafe] fn on_key_up(receiver_object, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_key_up_super(receiver_object, code, event)
    }
    /// Original View.onKeyMultiple returns false.
    /// # Safety
    /// Same original UI receiver and mutable event.
    [inline unsafe] fn on_key_multiple(self, _code: i32, _count: i32, _event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original virtual cancellation; native widget and APP overrides remain separate.
    /// # Safety
    /// Same UI View/source through handler removals, reentry and final release.
    [shared unsafe] fn cancel_long_press(receiver_object)->Result<(),CallbackFailure>{
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|class.cancel_long_press(&view)){return result;}
        <dyn ViewObject as ViewObject>::cancel_long_press_super(receiver_object)
    }
    /// Actual native superclass cancellation, bypassing only the APP declaration.
    /// # Safety
    /// Same complete View and original hierarchy owner.
    [shared unsafe] fn cancel_long_press_super(receiver_object)->Result<(),CallbackFailure>{<dyn ViewObject as ViewObject>::inherited_view(receiver_object).cancel_long_press_super()}
    /// Original virtual performClick, not a direct listener-only call.
    /// # Safety
    /// Same UI View/component and actual listener source through CF/release.
    [shared unsafe] fn perform_click(receiver_object) -> Result<bool, CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).perform_click_super(receiver_object) }
    /// Original virtual performLongClick, including the TextView override.
    /// # Safety
    /// Same UI View/component and source through callback and CF/release.
    [shared unsafe] fn perform_long_click(receiver_object) -> Result<bool, CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).perform_long_click_super(receiver_object) }
    /// Original ViewGroup forwarding of the context menu through its current parent.
    /// # Safety
    /// Same ViewGroup, child and derived owners through menu creation.
    [shared unsafe] fn show_context_menu_for_child(receiver_object, child: Option<&ViewReference>, point: Option<[f32; 2]>) -> Result<bool, CallbackFailure> {
        let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) else {
            return Ok(false);
        };
        if let Some(result) = group.view().application_class()
            .and_then(|class| class.show_context_menu_for_child(group.view(), child, point)) {
            return result;
        }
        if let Some(list) = receiver_object.list_view_superclass() {
            return list.show_row_context_menu(child, point);
        }
        group.show_context_menu_for_child_super(receiver_object, child, point)
    }
    /// Original View.onCreateContextMenu callback. The default creates no menu items.
    /// # Safety
    /// The original receiver and menu remain on their UI owner.
    #[allow(private_interfaces, reason = "MenuBuilder stays within Framework")]
    [shared unsafe] fn on_create_context_menu(receiver_object, menu: &crate::native_menu::MenuBuilder) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class| class.on_create_context_menu(&view, menu)).unwrap_or(Ok(()))
    }
    /// Resolves this View's mouse pointer style with the original superclass dispatch.
    /// # Safety
    /// The event and complete View keep their original input owner through return.
    [shared unsafe] fn resolve_pointer_icon_type(receiver_object, source: &ViewReference,
        event: &crate::native_motion_event::MotionEvent) -> Result<Option<i32>, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.resolve_pointer_icon_type_super(receiver_object, source, event)
    }
    /// Original ViewGroup hover interception before dispatch to the hovered child.
    /// # Safety
    /// The complete group, event and its hierarchy are live on the same input owner.
    [shared unsafe] fn on_intercept_hover_event(receiver_object, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        receiver_object.inherited_view().intercept_hover_super(receiver_object, event)
    }
    /// Original virtual hotspot before setting pressed state.
    /// # Safety
    /// Same original UI View, Drawables and complete source until RETURN.
    [shared unsafe] fn drawable_hotspot_changed(receiver_object, x: f32, y: f32) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).drawable_hotspot_changed_super(receiver_object, x, y)
    }
    /// View's empty body; ViewGroup dispatches to its same live children.
    /// # Safety
    /// Same UI hierarchy and complete child/source loans.
    [shared unsafe] fn dispatch_drawable_hotspot_changed(receiver_object, x: f32, y: f32) -> Result<(), CallbackFailure> {
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_drawable_hotspot_changed_super(x, y)?; }
        Ok(())
    }
    /// Original superclass cancellation of this same View's pending input fields.
    /// # Safety
    /// Retain the actual View/input callbacks and component/code on the original
    /// hierarchy caller through cancellation and final callback/failure release RETURN.
    [shared unsafe] fn on_cancel_pending_input_events(receiver_object)->Result<(),CallbackFailure>{<dyn ViewObject as ViewObject>::inherited_view(receiver_object).cancel_pending_input_super()}
    /// Original cancellation dispatch, super-call verification and live child traversal.
    /// # Safety
    /// Use the same complete View/hierarchy and original serialized caller. Keep
    /// actual children/callback sources and code live through virtual cancellation and CF release.
    [shared unsafe] fn dispatch_cancel_pending_input_events(receiver_object)->Result<(),CallbackFailure>{
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3&=!0x10;
        <dyn ViewObject as ViewObject>::on_cancel_pending_input_events(receiver_object)?;
        if view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3&0x10==0{
            return Err(construction::unpaired("View onCancelPendingInputEvents override omitted original super"));
        }
        if let Some(group)=<dyn ViewObject as ViewObject>::inherited_group(receiver_object){group.cancel_pending_input_children()?;}
        Ok(())
    }
    /// Original virtual clearFocus, including inherited ViewGroup child dispatch.
    /// # Safety
    /// Same retained actual hierarchy and original serialized UI caller.
    [shared unsafe] fn clear_focus(receiver_object)->Result<(),CallbackFailure>{
        if let Some(group)=<dyn ViewObject as ViewObject>::inherited_group(receiver_object){
            if let Some(focused)=group.take_focused_child()?{
                return focused.allocation()?.clear_focus();
            }
        }
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).clear_focus_super()
    }
    /// Original virtual getter, including unattached DecorView's pending object.
    [shared] fn window_insets_controller_reference(receiver_object)->Result<Option<Reference>,CallbackFailure>{
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).window_insets_controller_reference_super()
    }
    /// Exact inherited FrameLayout body for an explicit declaring-class super call.
    /// This is only supplied by the real FrameLayout allocation, never by a name check.
    [inline] fn frame_layout_superclass(self) -> Option<&crate::native_frame_layout::FrameLayout> { None }
    /// Actual inherited LinearLayout body for an explicit subclass super call.
    /// Only that same allocating class supplies this facet; absence remains None.
    [inline] fn linear_layout_superclass(self) -> Option<&crate::native_linear_layout::LinearLayout> { None }
    /// Original ImageView fields, only from an actual ImageView allocation.
    [inline] fn image_view_superclass(self) -> Option<&dyn ImageViewSuperclass> { None }
    /// The actual android.window.SplashScreenView allocation, only from that final
    /// class itself, for its @hide Builder and field accessors.
    [inline] fn splash_screen_view(self) -> Option<&(dyn std::any::Any + Send + Sync)> { None }
    /// Actual inherited RelativeLayout body for an explicit subclass super call,
    /// without treating another group or requested XML class name as that allocation.
    [inline] fn relative_layout_superclass(self) -> Option<&dyn RelativeLayoutSuperclass> { None }
    /// The actual ScrollView owner for AlertController's original key call.
    [inline] fn scroll_view_superclass(self) -> Option<&crate::native_scroll_view::ScrollView> { None }
    /// The actual android.widget.ProgressBar owner for ProgressBar API calls.
    [inline] fn progress_bar_superclass(self) -> Option<&dyn ProgressBarSuperclass> { None }
    /// Original protected child measurement, dispatched on the actual parent.
    /// # Safety
    /// Same hierarchy owner, complete parent/child and source through RETURN.
    [shared unsafe] fn measure_child_with_margins(receiver_object, child: &ViewReference, spec: [i32; 2], used: [i32; 2])
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_group(receiver_object).ok_or_else(|| construction::unpaired("margin measurement on non-ViewGroup"))?
            .measure_child_with_margins(child, spec[0], used[0], spec[1], used[1])
    }
    /// Same protected virtual from an internal measurement loan. Unadapted
    /// overrides (including ScrollView) keep their Full argument and body.
    /// # Safety
    /// Same UI owner, with the exact loan issuer retained through RETURN.
    [shared unsafe] fn measure_child_with_margins_in_read(receiver_object, child: &ViewReadLoan<'_>,
        spec: [i32; 2], used: [i32; 2]) -> Result<(), CallbackFailure> {
        let child = child.rooted()?;
        <dyn ViewObject as ViewObject>::measure_child_with_margins(receiver_object,&child, spec, used)
    }
    /// The actual TextView allocation, not a class-name or layout projection.
    [inline] fn text_view_superclass(self)->Option<&dyn TextViewSuperclass>{None}
    /// Original virtual state creator on this complete View allocation. Null is
    /// preserved, including ViewGroup's nullable child-state collection.
    [shared] fn on_create_drawable_state(receiver_object, extra_space: i32, source: Option<&ViewReadLoan<'_>>)
        -> Result<Option<crate::native_state_set::DrawableState>, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.on_create_drawable_state_in_source(extra_space, source),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_create_drawable_state_in_source(extra_space, source),
        }
    }
    /// Actual getMinimumHeight override on the same concrete View allocation.
    [shared] fn minimum_height(receiver_object) -> i32 { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).minimum_height() }
    /// Original virtual View.getBaseline, queried by the actual parent layout.
    /// The base View has no text baseline; concrete widgets preserve their override.
    [inline] fn get_baseline(self) -> Result<i32, CallbackFailure> { Ok(-1) }
    /// Query the same virtual receiver while borrowing its actual field support.
    /// Scalar implementations keep their original virtual body; implementations
    /// that read captured fields use this loan throughout that operation.
    [shared] fn get_baseline_in_read(receiver_object, _read: &ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        <dyn ViewObject as ViewObject>::get_baseline(receiver_object)
    }
    /// Original instanceof TextView at AllCaps' getTextLocale consumer.
    /// This is pure class metadata; only the actual TextView projects this facet.
    [inline] fn text_locale_view(self) -> Option<&dyn TextLocaleView> { None }
    /// Original View empty computeScroll; TextView preserves its own override.
    /// # Safety
    /// Same serialized hierarchy owner with the actual component retained.
    [shared unsafe] fn compute_scroll(receiver_object) -> Result<(), CallbackFailure> {
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_scroll(&view)).unwrap_or(Ok(()))
    }
    /// Original computeHorizontalScrollRange virtual, including APP overrides.
    /// # Safety
    /// Same owner and complete receiver/code through callback RETURN.
    [shared unsafe] fn compute_horizontal_scroll_range(receiver_object) -> Result<i32, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_horizontal_scroll_range(&view))
            .unwrap_or_else(|| Ok(view.width()))
    }
    /// Original computeHorizontalScrollOffset virtual.
    /// # Safety
    /// Same owner and complete receiver/code through callback RETURN.
    [shared unsafe] fn compute_horizontal_scroll_offset(receiver_object) -> Result<i32, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_horizontal_scroll_offset(&view))
            .unwrap_or_else(|| Ok(view.scroll()[0]))
    }
    /// Original computeHorizontalScrollExtent virtual.
    /// # Safety
    /// Same owner and complete receiver/code through callback RETURN.
    [shared unsafe] fn compute_horizontal_scroll_extent(receiver_object) -> Result<i32, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_horizontal_scroll_extent(&view))
            .unwrap_or_else(|| Ok(view.width()))
    }
    /// Original computeVerticalScrollRange virtual.
    /// # Safety
    /// Same owner and complete receiver/code through callback RETURN.
    [shared unsafe] fn compute_vertical_scroll_range(receiver_object) -> Result<i32, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_vertical_scroll_range(&view))
            .unwrap_or_else(||<dyn ViewObject as ViewObject>::compute_vertical_scroll_range_super(receiver_object))
    }
    /// Original computeVerticalScrollOffset virtual.
    /// # Safety
    /// Same owner and complete receiver/code through callback RETURN.
    [shared unsafe] fn compute_vertical_scroll_offset(receiver_object) -> Result<i32, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_vertical_scroll_offset(&view))
            .unwrap_or_else(||<dyn ViewObject as ViewObject>::compute_vertical_scroll_offset_super(receiver_object))
    }
    /// Original computeVerticalScrollExtent virtual.
    /// # Safety
    /// Same owner and complete receiver/code through callback RETURN.
    [shared unsafe] fn compute_vertical_scroll_extent(receiver_object) -> Result<i32, CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|class.compute_vertical_scroll_extent(&view))
            .unwrap_or_else(||<dyn ViewObject as ViewObject>::compute_vertical_scroll_extent_super(receiver_object))
    }
    /// Actual superclass vertical range.
    /// # Safety
    /// Same owner and complete receiver through subclass field reads.
    [shared unsafe] fn compute_vertical_scroll_range_super(receiver_object) -> Result<i32, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).height()) }
    /// Actual superclass vertical offset.
    /// # Safety
    /// Same owner and complete receiver through subclass field reads.
    [shared unsafe] fn compute_vertical_scroll_offset_super(receiver_object) -> Result<i32, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).scroll()[1]) }
    /// Actual superclass vertical extent.
    /// # Safety
    /// Same owner and complete receiver through subclass field reads.
    [shared unsafe] fn compute_vertical_scroll_extent_super(receiver_object) -> Result<i32, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).height()) }
    /// Updates the original scrollbar style or placement, with subclass layout as needed.
    /// # Safety
    /// Same original View and its full source on the hierarchy owner.
    [shared unsafe] fn set_scrollbar_geometry(receiver_object, position: bool, value: i32) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_scrollbar_geometry_super(position, value)
    }
    /// Original View default; an actual scrolling subclass may hide its bar.
    /// # Safety
    /// Same owner and complete receiver through subclass field reads.
    [inline unsafe] fn is_vertical_scrollbar_hidden(self) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original onMeasure virtual; concrete widgets must preserve their own override.
    /// # Safety
    /// Same main hierarchy, actual View allocation and complete component/code root.
    [shared unsafe] fn on_measure(receiver_object, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class|
            class.on_measure(&view, width_spec, height_spec)) { return result; }
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_measure_super(receiver_object, width_spec, height_spec)
    }
    /// Native synchronous measurement under its admitted receiver. Unadapted
    /// owners keep independent Full and their actual virtual onMeasure body.
    /// # Safety
    /// Same main owner and complete issuer through callback/CF/release RETURN.
    [shared unsafe] fn on_measure_in_read(receiver_object, width_spec: i32, height_spec: i32,
        _source: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let _receiver = <dyn ViewObject as ViewObject>::inherited_view(receiver_object).reference()?;
        <dyn ViewObject as ViewObject>::on_measure(receiver_object,width_spec, height_spec)
    }
    /// Original View.layout, including the final ViewGroup suppression override.
    /// # Safety
    /// Same main hierarchy and complete concrete View/component source.
    [shared unsafe] fn layout_in_read(receiver_object, left: i32, top: i32, right: i32, bottom: i32,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            if !group.allow_layout()? { return Ok(()); }
        }
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).layout_super(receiver_object, left, top, right, bottom, read)
    }
    /// Original virtual setFrame, preserving actual Decor/TextView overrides.
    /// # Safety
    /// Same View/RenderNode staging owner through size and parent callbacks.
    [shared unsafe] fn set_frame(receiver_object, left: i32, top: i32, right: i32, bottom: i32) -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_frame_super(receiver_object, left, top, right, bottom)
    }
    /// Original empty View.onLayout; concrete containers retain their override.
    /// # Safety
    /// Same main hierarchy/component and concrete callback source.
    [shared unsafe] fn on_layout(receiver_object, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|
            class.on_layout(&view, changed, [left, top, right, bottom])).unwrap_or(Ok(()))
    }
    /// Original onLayout on the same receiver and already selected field source.
    /// # Safety
    /// The loan names this allocation on its original hierarchy owner, through
    /// callbacks and failure RETURN. It does not authorize an independent escape.
    [shared unsafe] fn on_layout_in_read(receiver_object, changed: bool, left: i32, top: i32,
        right: i32, bottom: i32, _read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_layout(receiver_object,changed, left, top, right, bottom)
    }
    /// Original empty View.onSizeChanged; ProgressBar retains its override.
    /// # Safety
    /// Same View/component and current Drawable source on the main owner.
    [shared unsafe] fn on_size_changed(receiver_object, width: i32, height: i32, old_width: i32, old_height: i32)
        -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|
            class.on_size_changed(&view, [width, height, old_width, old_height])).unwrap_or(Ok(()))
    }
    /// Original View.checkInputConnectionProxy default. Proxying subclasses
    /// override this virtual method; null retains the original nullable argument.
    [inline] fn check_input_connection_proxy(self, _view: Option<&ViewReference>)
        -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original View false hint; TextView queries its real Editor.
    [inline] fn on_check_is_text_editor(self) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original empty View input connection body. A derived editor must retain
    /// its actual override and the same mutable EditorInfo object.
    /// # Safety
    /// Use the original hierarchy/main owner, preserving this whole concrete
    /// View/component/code and the same EditorInfo through override, return and failure release.
    [inline unsafe] fn on_create_input_connection(self, _attributes: &Arc<crate::native_editor_info::EditorInfo>)
        -> Result<Option<Arc<dyn crate::native_input_binding::InputConnection>>, CallbackFailure> { Ok(None) }
    /// Original View callback when the active IMM session accepts the connection.
    [inline] fn on_input_connection_opened(self, _connection: &Arc<dyn crate::native_input_binding::InputConnection>,
        _editor: &Arc<crate::native_editor_info::EditorInfo>) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original disconnection callback. Base View has no editor state to clear.
    [inline] fn on_input_connection_closed(self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original View default overlap value; concrete classes keep their overrides.
    [shared] fn has_overlapping_rendering(receiver_object) -> Result<bool, CallbackFailure> {
        Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).application_class().and_then(|class|
            class.constant_overlap()).unwrap_or(true))
    }
    /// Original View opacity used by software cache construction and list dividers.
    [shared] fn is_opaque(receiver_object) -> Result<bool, CallbackFailure> {
        Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_opaque_base())
    }
    /// Original public draw base; Decor's public override remains separate.
    /// # Safety
    /// Same actual recording Canvas and View/component through every virtual call.
    [shared unsafe] fn draw_in_read(receiver_object, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|class.public_draw(&view,canvas)) {return result;}
        <dyn ViewObject as ViewObject>::draw_super_in_read(receiver_object,canvas,read)
    }
    /// Actual native superclass public draw, bypassing only the APP override.
    /// # Safety
    /// Same concrete receiver/Canvas/read and original graphics owner through RETURN.
    [shared unsafe] fn draw_super_in_read(receiver_object, canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).draw_super(receiver_object,canvas,read)
    }
    /// Original View protected empty onDraw; widget/Decor overrides are actual consumers.
    /// # Safety
    /// Same Canvas and concrete component are retained on the original main owner.
    [shared unsafe] fn on_draw(receiver_object, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class| class.on_draw(&view, canvas)).unwrap_or(Ok(()))
    }
    /// Original onDraw with the same selected receiver fields and Canvas.
    /// # Safety
    /// The loan names this allocation and the caller retains this Canvas and
    /// its original callback/code owner through callback and failure RETURN.
    [shared unsafe] fn on_draw_in_read(receiver_object, canvas: &DrawingCanvas<'_>,
        _read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_draw(receiver_object,canvas)
    }
    /// Original View empty dispatchDraw, with the actual ViewGroup override.
    /// # Safety
    /// Same actual hierarchy and recording Canvas on the original main owner.
    [shared unsafe] fn dispatch_draw_in_read(receiver_object, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class|
            class.dispatch_draw(&view, canvas)) { return result; }
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_draw_super(canvas, read), None => Ok(()),
        }
    }
    /// Original View/Group attachment dispatch, preserving the concrete
    /// onAttachedToWindow callback and each group's live child array.
    /// # Safety
    /// Invoke on this hierarchy's original main owner with its component rooted.
    /// A supplied source is this exact complete receiver, retained through all
    /// synchronous child calls; independent callbacks/results still acquire Full.
    [shared unsafe] fn dispatch_attached_to_window(receiver_object, info: &Arc<AttachInfo>, visibility: i32,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_attached_to_window_super(receiver_object, info, visibility, read),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_attached_to_window_super(receiver_object, info, visibility, read),
        }
    }
    /// Original View.onAttachedToWindow superclass body.
    /// # Safety
    /// The actual attached View/Root/component survives all synchronous calls.
    /// source, if present, is this same completed receiver for native synchronous
    /// access; an actual foreign override still independently roots its receiver.
    [shared unsafe] fn on_attached_to_window_in_read(receiver_object, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class|
            class.on_attached_to_window(&view)) { return result; }
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.on_attached_to_window_super(receiver_object, read),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_attached_to_window_super(receiver_object, read),
        }
    }
    /// Original protected View.onDetachedFromWindow base is empty; the actual
    /// inherited ViewGroup body clears only its cached layout mode. Concrete
    /// overrides remain separate from subsequent internal View cleanup.
    /// # Safety
    /// Same original main callback owner and complete View/component source.
    [shared unsafe] fn on_detached_from_window(receiver_object) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class|
            class.on_detached_from_window(&view)) { return result; }
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.on_detached_from_window_super(); }
        Ok(())
    }
    /// Original protected detach virtual with this same receiver's field loan.
    /// # Safety
    /// read names this actual allocation on the original callback owner and
    /// remains live through the protected callback's separate RETURN point.
    [shared unsafe] fn on_detached_from_window_in_read(receiver_object, _read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_detached_from_window(receiver_object)
    }
    /// Original package-private dispatch, including the ViewGroup override.
    /// # Safety
    /// Same main hierarchy/component source through every virtual and final release.
    [shared unsafe] fn dispatch_detached_from_window(receiver_object, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_detached_from_window_super(receiver_object, read),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_detached_from_window_super(receiver_object, read),
        }
    }
    /// Original internal superclass callback; TextView has a real override.
    /// # Safety
    /// Same original main hierarchy/component and all pending callback sources.
    [shared unsafe] fn on_detached_from_window_internal_in_read(receiver_object, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_detached_from_window_internal_super(receiver_object, read)
    }
    /// Original View.onStartTemporaryDetach on the admitted child.
    /// # Safety
    /// Keep the receiver and its original Looper loan through the callback.
    [shared unsafe] fn on_start_temporary_detach(receiver_object, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_start_temporary_detach_super(receiver_object, read)
    }
    /// Original empty base onFinishTemporaryDetach.
    /// # Safety
    /// Keep the receiver and its original Looper loan through the callback.
    [inline unsafe] fn on_finish_temporary_detach(self, _read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original temporary-detach dispatch including the inherited ViewGroup operation.
    /// # Safety
    /// Keep the actual receiver and its child sources on the hierarchy Looper.
    [shared unsafe] fn dispatch_start_temporary_detach(receiver_object, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_start_temporary_detach_super(receiver_object, read)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_temporary_detach_children(read, true)?;
        }
        Ok(())
    }
    /// Original finish dispatch, before a ViewGroup visits its current children.
    /// # Safety
    /// Keep the actual receiver and its child sources on the hierarchy Looper.
    [shared unsafe] fn dispatch_finish_temporary_detach(receiver_object, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_finish_temporary_detach_super(receiver_object, read)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_temporary_detach_children(read, false)?;
        }
        Ok(())
    }
    /// Original public jumpDrawablesToCurrentState including Group recursion.
    /// # Safety
    /// Same main hierarchy and component root; no field guard spans a callback.
    /// Only a matching completed source may lend its existing child-array pair.
    /// Independent calls and mismatches retain the original complete route.
    [shared unsafe] fn jump_drawables_to_current_state(receiver_object, source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).jump_drawables_to_current_state_super()?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.jump_drawables_to_current_state_children(source)?;
        }
        Ok(())
    }
    /// Original inherited View.onVisibilityChanged is empty.
    /// # Safety
    /// Same original callback owner and complete View/component lease. The
    /// changed parameter may be an internal synchronous loan here; an actual
    /// foreign override must independently root it before storing it.
    [shared unsafe] fn on_visibility_changed(receiver_object, changed: &ViewReadLoan<'_>, visibility: i32)
        -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class|
            class.on_visibility_changed(&view, changed, visibility)).unwrap_or(Ok(()))
    }
    /// Original visibility dispatch through the same concrete allocation and children.
    /// # Safety
    /// Retain the actual hierarchy/component through each synchronous virtual callback.
    [shared unsafe] fn dispatch_visibility_changed(receiver_object, changed: &ViewReadLoan<'_>, visibility: i32,
        read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_visibility_changed(receiver_object,changed, visibility)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_visibility_changed_children(changed, visibility, read)?;
        }
        Ok(())
    }
    /// Original superclass window visibility callback.
    /// # Safety
    /// Same original main callback owner and complete component lease.
    [shared unsafe] fn on_window_visibility_changed(receiver_object, visibility: i32)
        -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class|
            class.on_window_visibility_changed(&view, visibility)) { return result; }
        view.on_window_visibility_changed_super(visibility)
    }
    /// Original dispatch window visibility changed virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    [shared unsafe] fn dispatch_window_visibility_changed(receiver_object, visibility: i32, read: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_window_visibility_changed(receiver_object,visibility)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_window_visibility_changed_children(visibility, read)?; }
        Ok(())
    }
    /// Original display visibility hint for this View's owner.
    /// # Safety
    /// Call on the original hierarchy Looper with the concrete View retained.
    [inline unsafe] fn on_display_hint(self, _hint: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original display-hint dispatch delivers the receiver before its original children.
    /// # Safety
    /// Keep the complete original View and its child hierarchy on the owner Looper.
    [shared unsafe] fn dispatch_display_hint(receiver_object, hint: i32, read: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_display_hint(receiver_object, hint)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_display_hint_children(hint, read)?;
        }
        Ok(())
    }
    /// Original dispatch visibility aggregated virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    [shared unsafe] fn dispatch_visibility_aggregated(receiver_object, visible: bool, read: Option<&ViewReadLoan<'_>>) -> Result<bool, CallbackFailure> {
        let this_visible = <dyn ViewObject as ViewObject>::inherited_view(receiver_object).visibility() == 0;
        if this_visible || !visible { <dyn ViewObject as ViewObject>::on_visibility_aggregated(receiver_object,visible)?; }
        let visible = this_visible && visible;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_visibility_aggregated_children(visible, read)?; }
        Ok(visible)
    }
    /// Original superclass aggregated visibility callback.
    /// # Safety
    /// Same hierarchy/main owner with all Drawable callbacks independently rooted.
    [shared unsafe] fn on_visibility_aggregated(receiver_object, visible: bool) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class|
            class.on_visibility_aggregated(&view, visible)) { return result; }
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_visibility_aggregated_super(receiver_object, visible)
    }
    /// Original View getAutofillType base value, inherited by Frame/Decor.
    /// Concrete input classes must override this method rather than a flag mirror.
    [inline] fn get_autofill_type(self) -> Result<i32, CallbackFailure> { Ok(0) }
    /// Original CheckBox/Spinner/DatePicker/TimePicker/RadioGroup type predicate.
    /// Their actual declaring owner, not an XML name, supplies a positive value.
    [inline] fn is_platform_autofill_widget(self) -> bool { false }
    /// Original nullable superclass Parcelable, not a copied byte/state DTO.
    /// # Safety
    /// Keep this complete class/source through callbacks and returned state admission.
    [shared unsafe] fn on_save_instance_state(receiver_object)
        -> Result<Option<crate::native_abs_saved_state::SavedStateLease>, CallbackFailure> {
        receiver_object.inherited_view().on_save_instance_state_super()
    }
    /// Original restore virtual on the actual receiver and SAME state object.
    /// # Safety
    /// Keep receiver and input state/source through virtual work.
    [shared unsafe] fn on_restore_instance_state(receiver_object, state: Option<&crate::native_abs_saved_state::SavedStateLease>)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_restore_instance_state_super(receiver_object, state)
    }
    /// Original hierarchy dispatch on this actual receiver. ViewGroup calls its
    /// superclass first, then traverses its captured, same live child array.
    /// # Safety
    /// Same serialized hierarchy/component and original mutable state container.
    [shared unsafe] fn dispatch_save_instance_state(receiver_object, container: Option<&HierarchyState>)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_save_instance_state_super(receiver_object, container)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_saved_state_children(container, false)?; }
        Ok(())
    }
    /// Original matching restore dispatch, with the actual nullable container.
    /// # Safety
    /// Same hierarchy, actual state objects and complete caller/source leases.
    [shared unsafe] fn dispatch_restore_instance_state(receiver_object, container: Option<&HierarchyState>)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_restore_instance_state_super(receiver_object, container)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_saved_state_children(container, true)?; }
        Ok(())
    }
    /// Original View.getAccessibilityViewId is virtual on the same allocation.
    [shared] fn get_accessibility_view_id(receiver_object) -> i32 {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).accessibility_view_id()
    }
    /// Original drawable state callback, including ViewGroup's live children.
    /// # Safety
    /// Same View/main owner and actual component/Drawable callback sources.
    [shared unsafe] fn drawable_state_changed(receiver_object, source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.drawable_state_changed_super(receiver_object, source),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).constructor_drawable_state_changed_in_source(receiver_object, source),
        }
    }
    /// Original refreshDrawableState flag → virtual callback → current parent.
    /// # Safety
    /// Same original main hierarchy/component through synchronous parent callbacks.
    [shared unsafe] fn refresh_drawable_state(receiver_object) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::refresh_drawable_state_in_source(receiver_object,None)
    }
    /// Same refresh with the actual functional synchronous receiver. This is
    /// source transport only: overrides and each subsequent field read retain
    /// their original order. The same synchronous parent callback borrows its
    /// actual argument; a real escaping consumer must accept its own source.
    /// # Safety
    /// Same MAIN owner; source, if supplied, keeps this exact allocation and
    /// its original scope/pair through callback, failure and release RETURN.
    [shared unsafe] fn refresh_drawable_state_in_source(receiver_object, source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if source.map_or(false, |read| !std::ptr::eq(read.view(), view.as_ref())) {
            return Err(construction::unpaired("drawable refresh read names another View"));
        }
        view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags |= 0x400;
        <dyn ViewObject as ViewObject>::drawable_state_changed(receiver_object,source)?;
        if let Some(parent) = view.parent()? {
            match source {
                Some(read) => parent.child_drawable_state_changed(read)?,
                None => view.reference()?.with_read(|read| parent.child_drawable_state_changed(read))?,
            }
        }
        Ok(())
    }
    /// Original virtual getId; a subclass can replace the same synchronous call.
    /// # Safety
    /// The actual View/component and callback code remain rooted on their owner.
    [shared unsafe] fn get_id(receiver_object) -> Result<i32, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).id()) }
    /// Original View.toString virtual used by assignParent's common error.
    /// # Safety
    /// Same actual View/Context/component image survives resource and subclass calls.
    [shared unsafe] fn to_string_utf16(receiver_object) -> Result<Vec<u16>, CallbackFailure> {
        receiver_object.inherited_view().to_string_super(|| receiver_object.get_id())
    }
    /// Actual original RootViewSurfaceTaker class interface, absent on plain Views.
    [inline] fn root_surface_taker(self) -> Option<&dyn RootViewSurfaceTaker> { None }
    /// Original DecorView-only instanceof projection, absent on other Views.
    /// # Safety
    /// Retain this exact concrete View/Decor and component/code lease on the
    /// original hierarchy owner through the virtual caption query and failure release.
    [inline unsafe] fn decor_caption_insets_height(self) -> Result<Option<i32>, CallbackFailure> { Ok(None) }
    /// Original virtual View/ViewGroup focus queries and descendant traversal.
    [shared] fn has_focus(receiver_object) -> bool {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_focused()
            || <dyn ViewObject as ViewObject>::inherited_group(receiver_object).map_or(false, |group| group.has_focused_child())
    }
    /// Original public query, including ViewGroup's same live child-array loop.
    /// # Safety
    /// Same main hierarchy and complete child/component roots through queries.
    [shared unsafe] fn has_focusable(receiver_object) -> Result<bool, CallbackFailure> {
        let allow_auto = !compatibility::has_focusable_exclude_auto_focusable();
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.has_focusable_super(allow_auto, false),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).has_focusable_super(allow_auto),
        }
    }
    /// Explicit focusability excludes auto-focusability, including descendants.
    /// # Safety
    /// Same original owner and live hierarchy through traversal.
    [shared unsafe] fn has_explicit_focusable(receiver_object) -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.has_focusable_super(false, true),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).has_focusable_super(false),
        }
    }
    /// Original virtual focused flag query on this same receiver.
    [shared] fn is_focused(receiver_object) -> Result<bool, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_focused()) }
    /// Original virtual clickable flag query on this same child receiver.
    [shared] fn is_clickable(receiver_object) -> Result<bool, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_clickable()) }
    /// Original setter on this same receiver; selected subclasses inherit it.
    /// # Safety
    /// Same serialized View/Context owner through the original setFlags body.
    [shared unsafe] fn set_clickable(receiver_object, value: bool) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_clickable(value)
    }
    /// Original virtual touch-mode query, including detached Resources access.
    [shared] fn is_in_touch_mode(receiver_object) -> Result<bool, CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_in_touch_mode() }
    /// The original View queries its AttachInfo. Proxy anchors can forward to their host.
    [shared] fn is_attached_to_window(receiver_object) -> Result<bool, CallbackFailure> { Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_attached_to_window()) }
    /// Original nullable AttachInfo window-focus query.
    [shared] fn has_window_focus(receiver_object) -> Result<bool, CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).has_window_focus() }
    /// Original live hierarchy visibility query.
    [shared] fn is_shown(receiver_object) -> Result<bool, CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_shown() }
    /// Original virtual resolved layout direction.
    [shared] fn get_layout_direction(receiver_object) -> Result<i32, CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).layout_direction() }
    /// Original setter followed by actual class dispatchSetPressed.
    /// # Safety
    /// Same serialized whole receiver and callback/code sources through failure release.
    [shared unsafe] fn set_pressed(receiver_object, pressed: bool) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_pressed_super(receiver_object, pressed)
    }
    /// Original selection state change and its actual drawable/child callbacks.
    /// # Safety
    /// Same complete receiver and source through callback/error release RETURN.
    [shared unsafe] fn set_selected(receiver_object,selected:bool)->Result<(),CallbackFailure>{
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_selected_super(receiver_object,selected)
    }
    /// Original activated flag and ViewGroup child propagation.
    /// # Safety
    /// Same concrete hierarchy owner and retained receiver.
    [shared unsafe] fn set_activated(receiver_object, activated: bool) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_activated_super(receiver_object, activated)
    }
    /// Original empty View body or ViewGroup's captured live-child dispatch.
    /// # Safety
    /// Same serialized concrete hierarchy and all original callback roots.
    [shared unsafe] fn dispatch_set_selected(receiver_object,selected:bool)->Result<(),CallbackFailure>{
        if let Some(group)=<dyn ViewObject as ViewObject>::inherited_group(receiver_object){group.dispatch_set_selected_super(selected)?;}
        Ok(())
    }
    /// Base View body is empty; ViewGroup preserves its live child override.
    /// # Safety
    /// Same original main hierarchy, with child callbacks independently rooted.
    [shared unsafe] fn dispatch_set_pressed(receiver_object, pressed: bool) -> Result<(), CallbackFailure> {
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_set_pressed_super(pressed)?; }
        Ok(())
    }
    /// Original subclass hook for choosing the default keyboard-focus highlight.
    /// # Safety
    /// SAME retained Drawables and whole receiver through every virtual call.
    [shared unsafe] fn is_default_focus_highlight_needed(receiver_object, background: Option<&DrawableReference>,
        foreground: Option<&DrawableReference>) -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).is_default_focus_highlight_needed_super(receiver_object, background, foreground)
    }
    /// Original protected focus callback on the actual derived receiver.
    /// # Safety
    /// Same serialized whole receiver and nullable SAME mutable Rect/source.
    [shared unsafe] fn on_focus_changed(receiver_object, focused: bool, direction: i32,
        previous: Option<&Arc<Mutex<crate::native_rect::Rect>>>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_focus_changed_super(receiver_object, focused, direction, previous)
    }
    /// Original request focus virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    [shared unsafe] fn request_focus(receiver_object, direction: i32, previous: Option<&crate::native_rect::Rect>)
        -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.request_focus_super(receiver_object, direction, previous),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).request_focus_super(direction, previous),
        }
    }
    /// Original on request focus in descendants virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    [shared unsafe] fn on_request_focus_in_descendants(receiver_object, direction: i32, previous: Option<&crate::native_rect::Rect>)
        -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.request_focus_in_descendants(direction, previous),
            None => Ok(false),
        }
    }
    /// Original internal unFocus retains its separate no-propagation behavior.
    /// # Safety
    /// Same hierarchy and actual focused receiver/source through RETURN.
    [shared unsafe] fn unfocus(receiver_object, focused:Option<&ViewReference>)->Result<(),CallbackFailure>{
        if let Some(group)=<dyn ViewObject as ViewObject>::inherited_group(receiver_object){return group.unfocus_super(focused);}
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).clear_focus_internal(false,false)
    }
    /// Original restore default focus virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    [shared unsafe] fn restore_default_focus(receiver_object) -> Result<bool, CallbackFailure> {
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            if group.restore_default_child_focus()? { return Ok(true); }
        }
        <dyn ViewObject as ViewObject>::request_focus(receiver_object,130, None)
    }
    /// Original window-focus callback on this exact selected receiver.
    /// # Safety
    /// read names this allocation on its original hierarchy owner and keeps
    /// its old callback/code support through business and failure RETURN.
    [shared unsafe] fn on_window_focus_changed_in_read(receiver_object, has_focus: bool, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result) = view.application_class().and_then(|class| class.on_window_focus_changed(&view, has_focus)) { return result; }
        view.on_window_focus_changed_super(receiver_object, has_focus, read)
    }
    /// Original View accessibility entry; no fixed disabled policy substitutes
    /// for its actual Context's AccessibilityManager query.
    /// # Safety
    /// Use the same View/Context hierarchy owner and keep its complete allocation,
    /// component/code and original event receiver live through callbacks and failure release.
    [shared unsafe] fn send_accessibility_event(receiver_object, event_type: i32) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).send_accessibility_event_super(event_type)
    }

    /// Populates this native View's node on its owning Looper.
    #[allow(private_interfaces, reason = "Framework owns the node passed to this override")]
    [shared unsafe] fn initialize_accessibility_node(receiver_object,
        node: &mut crate::native_accessibility_node_info::AccessibilityNode) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object)
            .initialize_accessibility_node_super(receiver_object, node)
    }

    /// Performs the original inherited action on this View's Looper.
    [shared unsafe] fn perform_accessibility_action_internal(receiver_object,
        action: i32, arguments: Option<&crate::native_bundle_object::BundleReference>)
        -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object)
            .perform_accessibility_action_super(receiver_object, action, arguments)
    }

    /// Fills the same event from the original View on its owning Looper.
    #[allow(private_interfaces, reason = "The event is owned by Framework")]
    [shared unsafe] fn initialize_accessibility_event(receiver_object,
        event: &mut crate::native_accessibility_manager::event::AccessibilityEvent) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).initialize_accessibility_event_super(
            receiver_object, event)
    }

    /// Populates event text through the same receiver and child hierarchy.
    #[allow(private_interfaces, reason = "The event is owned by Framework")]
    [shared unsafe] fn dispatch_populate_accessibility_event(receiver_object,
        event: &mut crate::native_accessibility_manager::event::AccessibilityEvent) -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_populate_accessibility_event(event),
            None => {
                receiver_object.populate_accessibility_event(event)?;
                Ok(false)
            }
        }
    }

    /// Adds this View's own text to the event on the owning Looper.
    #[allow(private_interfaces, reason = "The event is owned by Framework")]
    [inline unsafe] fn populate_accessibility_event(self,
        _event: &mut crate::native_accessibility_manager::event::AccessibilityEvent) -> Result<(), CallbackFailure> {
        Ok(())
    }

    /// Lets this parent add to the child's event before forwarding it.
    #[allow(private_interfaces, reason = "The event is owned by Framework")]
    [inline unsafe] fn augment_accessibility_event(self, _child: &ViewReference,
        _event: &mut crate::native_accessibility_manager::event::AccessibilityEvent) -> Result<bool, CallbackFailure> {
        Ok(true)
    }
    /// Original View/Group: virtual receiver first, then fixed count/live children.
    /// # Safety
    /// Use the original hierarchy/main owner, retaining this actual View/Group,
    /// each live child and component/code through virtual focus callbacks and failure release.
    [shared unsafe] fn dispatch_window_focus_changed_in_read(receiver_object, has_focus: bool, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_window_focus_changed_in_read(receiver_object,has_focus, read)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) { group.dispatch_window_focus_children(has_focus, read)?; }
        Ok(())
    }
    /// Original on focus lost virtual operation on this same receiver.
    /// # Safety
    /// Use the original hierarchy/main owner and retain the whole concrete View,
    /// Root and component/code through callback, without a
    /// field guard across virtual calls. Unpaired positive branches stay explicit.
    [shared unsafe] fn on_focus_lost(receiver_object) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_focus_lost_super(receiver_object)
    }
    /// Original empty onRtlPropertiesChanged, with concrete overrides preserved.
    /// # Safety
    /// This actual View/component/image survives the synchronous main callback.
    [shared unsafe] fn on_rtl_properties_changed(receiver_object, direction: i32)
        -> Result<(), CallbackFailure> {
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|class.on_rtl_properties_changed(&view,direction)){return result;}
        view.initial_text_view_rtl(direction).unwrap_or(Ok(()))
    }
    /// Called after the original internalSetPadding superclass body succeeds.
    /// # Safety
    /// Keep the complete receiver on its original hierarchy owner.
    [inline unsafe] fn on_internal_padding_set(self, _padding: [i32; 4]) -> Result<(), CallbackFailure> { Ok(()) }
    /// Called for inherited setVisibility after the original flags change succeeds.
    /// # Safety
    /// The original receiver, its drawables and callbacks stay on the actual Looper.
    [inline unsafe] fn on_visibility_set(self, _visibility: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original empty onResolveDrawables; subclasses can replace this entry.
    /// # Safety
    /// The same main View/component/image is retained through this callback.
    [inline unsafe] fn on_resolve_drawables(self, _direction: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original View.invalidate(), with actual concrete virtual dispatch.
    /// # Safety
    /// The original main View/component/image remains live through parent callbacks.
    [shared unsafe] fn invalidate(receiver_object) -> Result<(), CallbackFailure> { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).invalidate() }
    /// Original View.getResources reads its constructor member; Decor overrides
    /// this getter to read its actual Context's current Resources each time.
    /// # Safety
    /// Actual main View/component/image is retained through any virtual Context call.
    [shared unsafe] fn get_resources(receiver_object) -> Result<Option<Resources>, CallbackFailure> {
        Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).resources.clone())
    }
    /// Original empty View.onConfigurationChanged. Concrete overrides receive
    /// the same nullable Configuration object, not a newly copied value.
    /// # Safety
    /// The actual View/APP component/image remains on its main callback owner.
    [shared unsafe] fn on_configuration_changed(receiver_object,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        let view = <dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        view.application_class().and_then(|class| class.on_configuration_changed(&view, configuration))
            .unwrap_or(Ok(()))
    }
    /// Original View callback followed by the Group's captured count/array and
    /// live child entries; callback failure stops the remaining dispatch.
    /// # Safety
    /// The complete actual hierarchy/component/image survives each callback.
    [shared unsafe] fn dispatch_configuration_changed(receiver_object,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_configuration_changed(receiver_object,configuration)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_configuration_changed_children(configuration)?;
        }
        Ok(())
    }
    /// Original empty View.onMovedToDisplay, replaced by concrete overrides.
    /// # Safety
    /// Same actual main View/component/image owner as the dispatch operation.
    [inline unsafe] fn on_moved_to_display(self, _display_id: i32,
        _configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original AttachInfo display commit precedes getState and the callback.
    /// # Safety
    /// Same actual hierarchy and callback owner, with its live AttachInfo/Root.
    [shared unsafe] fn dispatch_moved_to_display(receiver_object, display: Option<&native_display_client::Display>,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        let attach = <dyn ViewObject as ViewObject>::inherited_view(receiver_object).fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).attach_info.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let previous = std::mem::replace(&mut *attach.display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), display.cloned());
        drop(previous);
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = crate::native_display_manager_global::display_state(display)?;
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_state = state;
        <dyn ViewObject as ViewObject>::on_moved_to_display(receiver_object,display.id(), configuration)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_moved_to_display_children(Some(display), configuration)?;
        }
        Ok(())
    }
    /// Original empty View.onScreenStateChanged. A class with an actual override
    /// supplies that virtual callback; Group/Frame/Decor inherit the base body.
    /// # Safety
    /// This same View/component/image is retained on its published callback owner.
    [inline unsafe] fn on_screen_state_changed(self, _screen_state: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original View dispatch first calls the virtual callback. ViewGroup then
    /// captures its actual child array and count, not a snapshot of child values.
    /// # Safety
    /// Same real hierarchy/component/image, on its original main callback owner.
    [shared unsafe] fn dispatch_screen_state_changed(receiver_object, screen_state: i32)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_screen_state_changed(receiver_object,screen_state)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_screen_state_changed_children(screen_state)?;
        }
        Ok(())
    }
    /// Original virtual resource destruction, retaining actual subclass dispatch.
    /// # Safety
    /// Published original View owner and whole component/image survive all
    /// hierarchy/overlay/ghost callbacks and the complete return path.
    [shared unsafe] fn destroy_hardware_resources(receiver_object) -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.destroy_hardware_resources_super(),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).destroy_hardware_resources_super(),
        }
    }
    /// Original framework-optional flag, including ViewGroup's virtual child loop.
    /// # Safety
    /// Use the same published hierarchy owner; child callbacks remain rooted.
    [shared unsafe] fn make_framework_optional_fits_system_windows(receiver_object) -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.make_framework_optional_fits_system_windows_super(),
            None => { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).make_framework_optional_fits_system_windows(); Ok(()) }
        }
    }
    /// Original protected legacy entry, including dispatch/apply anti-recursion.
    /// # Safety
    /// Same hierarchy/component owner; the borrowed original Rect may be reentered.
    [shared unsafe] fn fit_system_windows(receiver_object, insets: Option<&Mutex<crate::native_rect::Rect>>)
        -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).fit_system_windows_super(receiver_object, insets)
    }
    /// Original protected computeFitSystemWindows over these same mutable Rects.
    /// # Safety
    /// Retain the actual hierarchy/code and use short Rect borrows across callbacks.
    [shared unsafe] fn compute_fit_system_windows(receiver_object, insets: Option<&Mutex<crate::native_rect::Rect>>,
        out_local_insets: Option<&Cell<crate::native_rect::Rect>>) -> Result<bool, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).compute_fit_system_windows_super(receiver_object, insets, out_local_insets)
    }
    /// Original inherited computeSystemWindowInsets. Subclasses with an actual
    /// override replace this entry; the selected Group/Frame/Decor inherit it.
    /// # Safety
    /// Same published main View/component/image, retained across listener code.
    [shared unsafe] fn compute_system_window_insets(receiver_object,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
        out_local_insets: Option<&Cell<crate::native_rect::Rect>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).compute_system_window_insets_super(insets, out_local_insets)
    }
    /// Original virtual Insets entry, including the real ViewGroup override.
    /// # Safety
    /// Same actual hierarchy/component/image remains rooted on main.
    [shared unsafe] fn dispatch_apply_window_insets(receiver_object,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>, read: Option<&ViewReadLoan<'_>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|
            class.dispatch_apply_window_insets(&view,insets.clone())){return result;}
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_apply_window_insets_super(receiver_object, insets, read),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_apply_window_insets_super(receiver_object, insets),
        }
    }
    /// Original default View policy; Decor supplies its actual override.
    /// # Safety
    /// Retain the same View/Decor, nullable Insets and component/code on the original
    /// hierarchy owner through policy callbacks, result and original failure release.
    [shared unsafe] fn on_apply_window_insets(receiver_object,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        let view=<dyn ViewObject as ViewObject>::inherited_view(receiver_object);
        if let Some(result)=view.application_class().and_then(|class|
            class.on_apply_window_insets(&view,insets.clone())){return result;}
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).on_apply_window_insets_super(receiver_object, insets)
    }
    /// Original empty View callback; Decor supplies the actual policy override.
    /// # Safety
    /// Invoke on the original hierarchy owner and retain this actual concrete
    /// View/Decor and component/code lease through callback and original failure release.
    [inline unsafe] fn on_system_bar_appearance_changed(self, _appearance: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Same virtual call on an already selected synchronous receiver. A class
    /// with no group traversal keeps its actual override through the default.
    [shared] fn resolve_layout_params_in_read(receiver_object, _read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::resolve_layout_params(receiver_object)
    }
    /// Original virtual View/ViewGroup resolveRtlPropertiesIfNeeded on the same allocation.
    /// # Safety
    /// Retain the actual hierarchy/component/code on its original UI owner
    /// through each real child callback and failure/final release. No extra
    /// field or child-array guard spans virtual resolution. A supplied source
    /// is this exact receiver's functional Full/Selected loan with its original
    /// outer retained through the synchronous call, never another View root.
    [shared unsafe] fn resolve_rtl_properties_if_needed(receiver_object, source: Option<&ViewReadLoan<'_>>) -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.resolve_rtl_properties_if_needed_super(source),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).resolve_rtl_properties_if_needed_super(source),
        }
    }
    /// Original View.isInEditMode base body. Runtime classes selected here do
    /// not override it; an actual layout-tool subclass provides its own method.
    [inline] fn is_in_edit_mode(self)->bool{false}
    /// The same concrete class's Drawable.Callback override. The callback keeps
    /// an inward weak link; the sender retains this actual View/component root.
    /// # Safety
    /// who is the original Drawable allocation, alive on the same synchronous
    /// View owner. No Drawable/View field guard spans this virtual call.
    /// Original protected verifyDrawable virtual on the actual allocation.
    /// # Safety
    /// Same real UI owner, Drawable identity and complete component through RETURN.
    [shared unsafe] fn verify_drawable(receiver_object,who:*const c_void)->Result<bool,CallbackFailure>{
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).verify_drawable_class(who)
    }
    /// Original inherited View.forceLayout. The selected ViewGroup, FrameLayout
    /// and Decor classes do not override it; a concrete override replaces this
    /// virtual entry rather than being bypassed by Root's recursive traversal.
    /// # Safety
    /// The Root retains this actual class/component/image on its original owner.
    #[allow(clippy::unused_unit)]
    [shared unsafe] fn force_layout(receiver_object) -> () { <dyn ViewObject as ViewObject>::inherited_view(receiver_object).force_layout_super(); }
    /// Original View/Group virtual dispatch, outside every field guard.
    /// # Safety
    /// This actual View/component/image is retained on its main callback owner.
    [shared unsafe] fn update_local_system_ui_visibility(receiver_object, value: i32, changes: i32)
        -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.update_local_system_ui_visibility_super(value, changes),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).update_local_system_ui_visibility_super(value, changes),
        }
    }
    /// # Safety
    /// Same actual main owner and full View/component/image as the local update.
    [shared unsafe] fn dispatch_system_ui_visibility_changed(receiver_object, visibility: i32, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_system_ui_visibility_changed_super(visibility, read),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_system_ui_visibility_changed_super(visibility),
        }
    }
    /// Original empty View.onWindowSystemUiVisibilityChanged; an actual subclass
    /// such as Decor must override this virtual entry with its original body.
    /// # Safety
    /// Same main View/component/image owner as the dispatch call.
    [inline unsafe] fn on_window_system_ui_visibility_changed(self, _visible: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original View/Group dispatch: superclass callback, then each live array slot.
    /// # Safety
    /// Whole original hierarchy/component/image survives all synchronous callbacks.
    [shared unsafe] fn dispatch_window_system_ui_visibility_changed(receiver_object, visible: i32, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        <dyn ViewObject as ViewObject>::on_window_system_ui_visibility_changed(receiver_object,visible)?;
        if let Some(group) = <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            group.dispatch_window_system_ui_visibility_changed_children(visible, read)?;
        }
        Ok(())
    }
    /// Original inherited View.getViewTreeObserver. Concrete classes can replace
    /// this virtual entry; the selected Group/FrameLayout/Decor inherit it.
    /// # Safety
    /// The actual Context/component/image is retained on its original main owner.
    [shared unsafe] fn get_view_tree_observer(receiver_object, source: &ViewReference)
        -> Result<crate::native_view_tree_observer::ViewTreeObserverLease, CallbackFailure> {
        <dyn ViewObject as ViewObject>::inherited_view(receiver_object).get_view_tree_observer_super(source)
    }
    /// Original View/Group virtual setter of the one ListenerInfo callback.
    /// # Safety
    /// The actual View, listener and APP code remain live on their main owner.
    #[allow(clippy::unused_unit)]
    [shared unsafe] fn set_window_insets_animation_callback(receiver_object,
        callback: Option<Arc<dyn crate::native_window_insets_animation::Callback>>) -> () {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.set_window_insets_animation_callback_super(callback),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).set_window_insets_animation_callback_super(callback),
        }
    }
    /// # Safety
    /// Same actual main owner through the live hierarchy/virtual child queries.
    [shared unsafe] fn has_window_insets_animation_callback(receiver_object) -> Result<bool, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.has_window_insets_animation_callback_super(),
            None => Ok(<dyn ViewObject as ViewObject>::inherited_view(receiver_object).has_window_insets_animation_callback_super()),
        }
    }
    /// # Safety
    /// Whole same hierarchy/component/image is retained through every callback.
    [shared unsafe] fn dispatch_window_insets_animation_prepare(receiver_object,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_window_insets_animation_prepare_super(animation),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_window_insets_animation_prepare_super(animation),
        }
    }
    /// # Safety
    /// Same actual View/main callback owner; do not hold a field guard across APP code.
    [shared unsafe] fn dispatch_window_insets_animation_start(receiver_object,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>,
        bounds: Option<Arc<crate::native_window_insets_animation::Bounds>>)
        -> Result<Option<Arc<crate::native_window_insets_animation::Bounds>>, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_window_insets_animation_start_super(animation, bounds),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_window_insets_animation_start_super(animation, bounds),
        }
    }
    /// # Safety
    /// Same actual View/main callback owner and independently retained read-only list.
    [shared unsafe] fn dispatch_window_insets_animation_progress(receiver_object,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
        running: &Arc<Vec<Arc<crate::native_window_insets_animation::WindowInsetsAnimation>>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_window_insets_animation_progress_super(insets, running),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_window_insets_animation_progress_super(insets, running),
        }
    }
    /// # Safety
    /// Same actual View/main callback owner and complete enclosing code lease.
    [shared unsafe] fn dispatch_window_insets_animation_end(receiver_object,
        animation: &Arc<crate::native_window_insets_animation::WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> {
        match <dyn ViewObject as ViewObject>::inherited_group(receiver_object) {
            Some(group) => group.dispatch_window_insets_animation_end_super(animation),
            None => <dyn ViewObject as ViewObject>::inherited_view(receiver_object).dispatch_window_insets_animation_end_super(animation),
        }
    }
}
