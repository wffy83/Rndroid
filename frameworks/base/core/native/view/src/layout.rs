// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original View layout/frame publication and normal tail flags.
use super::*;

type LayoutChanged = unsafe extern "C" fn(
    *const c_void, *const Reference, *const i32, *const i32,
) -> *mut c_void;

#[derive(Clone)]
pub(super) enum LayoutChangeListener {
    Sdk { object: native_application_abi::SharedReference, invoke: LayoutChanged },
    Framework(Arc<LayoutChangeCallback>),
}
pub(crate) type LayoutChangeCallback = dyn Fn(&ViewReference, [i32; 4], [i32; 4]) -> Result<(), CallbackFailure> + Send + Sync;

impl LayoutChangeListener {
    fn same_identity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Sdk { object: first, .. }, Self::Sdk { object: second, .. }) => first.as_ptr() == second.as_ptr(),
            (Self::Framework(first), Self::Framework(second)) => Arc::ptr_eq(first, second),
            _ => false,
        }
    }

    unsafe fn dispatch(&self, view: &ViewReference, sdk_view: &Reference, current: [i32; 4], old: [i32; 4]) -> Result<(), CallbackFailure> {
        match self {
            Self::Sdk { object, invoke } => {
                let failure = invoke(object.as_ptr(), sdk_view, current.as_ptr(), old.as_ptr());
                if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
            }
            Self::Framework(callback) => callback(view, current, old),
        }
    }
}

impl View {
    pub(crate) fn add_layout_change_callback(&self, callback: Arc<LayoutChangeCallback>) {
        self.add_layout_change_listener(LayoutChangeListener::Framework(callback));
    }

    pub(crate) fn remove_layout_change_callback(&self, callback: &Arc<LayoutChangeCallback>) {
        self.remove_layout_change_listener(|entry| matches!(entry,
            LayoutChangeListener::Framework(actual) if Arc::ptr_eq(actual, callback)));
    }

    fn add_layout_change_listener(&self, listener: LayoutChangeListener) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let listeners = fields.layout_change_listeners.get_or_insert_with(Vec::new);
        if !listeners.iter().any(|entry| entry.same_identity(&listener)) {
            listeners.push(listener);
        }
    }

    fn remove_layout_change_listener(&self, matches: impl FnMut(&LayoutChangeListener) -> bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let retired = fields.layout_change_listeners.as_mut().and_then(|listeners| {
            listeners.iter().position(matches).map(|index| listeners.remove(index))
        });
        drop(fields);
        drop(retired);
    }
}

/// Registers the original listener on this View.
/// # Safety
/// Receiver and listener loans stay live on the View's actual UI owner.
// API: M:android.view.View#addOnLayoutChangeListener(android.view.View.OnLayoutChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_add_layout_change_listener(
    view: *const Reference, listener: *const native_application_abi::SharedReference, invoke: LayoutChanged,
) -> *mut c_void {
    let result = object_owner::with_receiver_read(view, |read| {
        let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        read.view().add_layout_change_listener(LayoutChangeListener::Sdk { object: listener.clone(), invoke });
        Ok(())
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Removes the same listener.
/// # Safety
/// Receiver and listener loans stay live on the View's actual UI owner.
// API: M:android.view.View#removeOnLayoutChangeListener(android.view.View.OnLayoutChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_remove_layout_change_listener(
    view: *const Reference, listener: *const native_application_abi::SharedReference,
) -> *mut c_void {
    let result = object_owner::with_receiver_read(view, |read| {
        let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        read.view().remove_layout_change_listener(|entry| matches!(entry,
            LayoutChangeListener::Sdk { object, .. } if object.as_ptr() == listener.as_ptr()));
        Ok(())
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl ViewGroup {
    pub(super) unsafe fn allow_layout(&self) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).suppress_layout {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_called_while_suppressed = true;
            return Ok(false);
        }
        if let Some(transition)=self.layout_transition(){
            if transition.is_changing_layout(){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .layout_called_while_suppressed=true;return Ok(false);}
            transition.layout_change(&self.view.reference()?)?;
        }
        Ok(true)
    }
}
impl View {
    pub(super) fn is_layout_valid(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.private_flags3 & 4 != 0 && fields.private_flags & 0x1000 == 0
    }
    /// Original superclass body using the actual virtual receiver.
    /// # Safety
    /// Same main hierarchy/component/image through all normal/error returns.
    #[inline(always)]
    pub unsafe fn layout_super<T: ViewObject + ?Sized>(&self, receiver: &T,
        left: i32, top: i32, right: i32, bottom: i32, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.layout_super_shared(receiver.as_view_object(), left, top, right, bottom, read)
    }
    #[inline(never)]
    unsafe fn layout_super_shared(&self, receiver: &dyn ViewObject,
        left: i32, top: i32, right: i32, bottom: i32, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 & 8 != 0 {
            self.traversal_trace_begin(traversal_tracing::Section::MeasureBeforeLayout)?;
            let (width, height) = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                (fields.old_width_measure_spec, fields.old_height_measure_spec)
            };
            receiver.on_measure_in_read(width, height, read)?;
            self.traversal_trace_end();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 &= !8;
        }
        let old_bounds = self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds;
        let optical_parent = self.parent()?.and_then(|parent| parent.inherited_group())
            .map_or(false, |parent| parent.is_layout_mode_optical());
        let changed = if optical_parent {
            let parent = self.parent()?.and_then(|parent| parent.inherited_group());
            let parent_insets = match parent {
                Some(parent) => parent.view().get_optical_insets()?,
                None => crate::native_graphics_drawable::Insets::default(),
            };
            let child_insets = self.get_optical_insets_for(receiver)?;
            receiver.set_frame(left.wrapping_add(parent_insets.left).wrapping_sub(child_insets.left),
                top.wrapping_add(parent_insets.top).wrapping_sub(child_insets.top),
                right.wrapping_add(parent_insets.left).wrapping_add(child_insets.right),
                bottom.wrapping_add(parent_insets.top).wrapping_add(child_insets.bottom))?
        } else { receiver.set_frame(left, top, right, bottom)? };
        if changed || self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x2000 != 0 {
            self.traversal_trace_begin(traversal_tracing::Section::Layout)?;
            receiver.on_layout_in_read(changed, left, top, right, bottom, read)?;
            self.traversal_trace_end();
            let resources = self.fields.lock().unwrap_or_else(|e| e.into_inner()).resources.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let round = crate::native_system_resources::reference_configuration(resources.borrowed_handle())
                .map_err(resource_failure)?.screen_layout & 0x300 == 0x200;
            if round && self.attach_info().is_some() {
                return Err(construction::unpaired("View round-display Root/insets/scrollbar renderer"));
            }
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).round_scrollbar_renderer.take();
            drop(retired);
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !0x2000;
            let listeners = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .layout_change_listeners.clone();
            if let Some(listeners) = listeners.filter(|listeners| !listeners.is_empty()) {
                let view = self.reference()?;
                let sdk_view = view.as_reference();
                let current = [left, top, right, bottom];
                for listener in listeners {
                    listener.dispatch(&view, &sdk_view, current, old_bounds)?;
                }
            }
        }
        let was_valid = self.is_layout_valid();
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.private_flags &= !0x1000;
            fields.private_flags3 |= 4;
        }
        if !was_valid && receiver.is_focused()? {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !1;
            if self.can_take_focus(){self.clear_parents_want_focus()?;}
            else if self.view_root()?.is_none() || !self.view_root()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_in_layout(){
                self.clear_focus_internal(true,false)?;
                self.clear_parents_want_focus()?;
            }else if !self.has_parent_wants_focus()?{self.clear_focus_internal(true,false)?;}
        } else if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 1 != 0 {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags &= !1;
            if let Some(focused)=self.reference()?.find_focus()?{
                if !receiver.restore_default_focus()? && !self.has_parent_wants_focus()?{
                    focused.view().clear_focus_internal(true,false)?;
                }
            }
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 & 0x0800_0000 != 0 {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 &= !0x0800_0000;
            self.notify_autofill_enter_exit(receiver, true)?;
        }
        self.notify_content_capture_appearance(true)
    }
    /// Original bounds publication before virtual sizeChange/second invalidate.
    /// # Safety
    /// Same View/RenderNode staging owner and complete parent/Drawable sources.
    #[inline(always)]
    pub unsafe fn set_frame_super<T: ViewObject + ?Sized>(&self, receiver: &T,
        left: i32, top: i32, right: i32, bottom: i32) -> Result<bool, CallbackFailure> {
        self.set_frame_super_shared(receiver.as_view_object(), left, top, right, bottom)
    }
    #[inline(never)]
    unsafe fn set_frame_super_shared(&self, receiver: &dyn ViewObject,
        left: i32, top: i32, right: i32, bottom: i32) -> Result<bool, CallbackFailure> {
        let old = self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds;
        if old == [left, top, right, bottom] { return Ok(false); }
        let drawn = self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x20;
        let old_width = old[2].wrapping_sub(old[0]);
        let old_height = old[3].wrapping_sub(old[1]);
        let width = right.wrapping_sub(left);
        let height = bottom.wrapping_sub(top);
        let size_changed = width != old_width || height != old_height;
        self.invalidate_detached(size_changed, true)?;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds = [left, top, right, bottom];
        let node = self.fields.lock().unwrap_or_else(|e| e.into_inner()).render_node.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds;
        node.set_bounds(bounds[0], bounds[1], bounds[2], bounds[3]);
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= 0x10;
        if size_changed { self.size_change(receiver, width, height, old_width, old_height)?; }
        if self.visibility() == 0 || self.fields.lock().unwrap_or_else(|e| e.into_inner()).ghost_view.is_some() {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= 0x20;
            self.invalidate_detached(size_changed, true)?;
            self.invalidate_parent_caches()?;
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.private_flags |= drawn;
            fields.background_size_changed = true;
            fields.default_focus_highlight_size_changed = true;
            if let Some(foreground) = fields.foreground_info.as_mut() { foreground.bounds_changed = true; }
        }
        self.notify_subtree_accessibility_state_changed()?;
        Ok(true)
    }
    #[inline(always)]
    unsafe fn size_change<T: ViewObject + ?Sized>(&self, receiver: &T,
        width: i32, height: i32, old_width: i32, old_height: i32) -> Result<(), CallbackFailure> {
        self.size_change_shared(receiver.as_view_object(), width, height, old_width, old_height)
    }
    #[inline(never)]
    unsafe fn size_change_shared(&self, receiver: &dyn ViewObject,
        width: i32, height: i32, old_width: i32, old_height: i32) -> Result<(), CallbackFailure> {
        receiver.on_size_changed(width, height, old_width, old_height)?;
        if let Some(overlay) = self.existing_overlay() {
            unsafe { overlay.resize(width, height)? };
        }
        if !compatibility::can_focus_zero_sized() && self.is_layout_valid() {
            let suppressed = self.parent()?.and_then(|parent| parent.inherited_group())
                .map_or(false, |parent| parent.fields.lock().unwrap_or_else(|e| e.into_inner()).suppress_layout);
            if !suppressed {
                if width <= 0 || height <= 0 {
                    if receiver.has_focus() {
                        self.clear_focus_and_parent_cluster()?;
                    }
                    self.clear_accessibility_focus()?;
                } else if old_width <= 0 || old_height <= 0 {
                    if let Some(parent) = self.parent()? {
                        if self.can_take_focus() {
                            parent.focusable_view_available(&self.reference()?)?;
                        }
                    }
                }
            }
        }
        self.rebuild_outline()?;
        if receiver.on_check_is_text_editor()? || self.fields.lock().unwrap_or_else(|e| e.into_inner()).handwriting_delegator_callback.is_some() {
            receiver.inherited_view().set_handwriting_area(Some(Arc::new(Mutex::new(
                crate::native_rect::Rect { left: 0, top: 0, right: width, bottom: height }))))?;
        }
        Ok(())
    }
}
impl ViewReference {
    /// Layout of this exact concrete allocation, never only its base projection.
    /// # Safety
    /// Same main hierarchy/component/code source.
    pub unsafe fn layout(&self, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> { self.with_read(|read| self.allocation()?.layout_in_read(left, top, right, bottom, read)) }
}
