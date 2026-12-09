// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/FocusFinder.java
//   Copyright (C) 2007 The Android Open Source Project

//! Original focus queries, gain/clear propagation and original nullable child
//! aliases on the same hierarchy. Unselected cluster/editor policies retain
//! explicit boundaries; ordinary decisions use current flags and live parents.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

impl View {
    /// Finds the next vertical focus candidate in this View's current window.
    /// # Safety
    /// Run on the original hierarchy owner with the complete initiating View retained.
    pub unsafe fn find_vertical_focus(self: &Arc<Self>, down: bool)
        -> Result<Option<ViewReference>, CallbackFailure> {
        unsafe { self.focus_search(if down { 130 } else { 33 }) }
    }

    pub(crate) unsafe fn focus_search(self: &Arc<Self>, direction: i32)
        -> Result<Option<ViewReference>, CallbackFailure> {
        match self.parent()? {
            Some(parent) => unsafe { parent.focus_search(&self.reference()?, direction) },
            None => Ok(None),
        }
    }
    /// Original attached Root first, then same View/Root parent recursion. A
    /// detached child under a Decor tree is not unconditionally null.
    pub fn window_insets_controller_reference(&self)->Result<Option<Reference>,CallbackFailure>{
        let receiver=self.reference()?;
        receiver.allocation()?.window_insets_controller_reference()
    }
    /// Superclass getWindowInsetsController: the attached Root first, then the
    /// same live parent chain, retaining the original nullable result.
    pub fn window_insets_controller_reference_super(&self)->Result<Option<Reference>,CallbackFailure>{
        if let Some(root)=self.view_root()?{return root.window_insets_controller_reference().map(Some);}
        self.parent()?.map(|parent|parent.window_insets_controller_reference()).transpose().map(Option::flatten)
    }
    /// Original clearFocus evaluates its compatibility/touch-mode prefix even
    /// when cold and unfocused. Positive focus ownership is not fabricated.
    pub(super) unsafe fn clear_focus_super(&self)->Result<(),CallbackFailure>{
        let refocus=compatibility::always_assign_focus()||!self.is_in_touch_mode()?;
        self.clear_focus_internal(true,refocus)
    }

    /// The original clearFocus and the current parent's cluster cleanup on View state changes.
    pub(super) unsafe fn clear_focus_and_parent_cluster(&self) -> Result<(), CallbackFailure> {
        self.reference()?.allocation()?.clear_focus()?;
        if let Some(group) = self.parent()?.and_then(|parent| parent.inherited_group()) {
            group.clear_focused_in_cluster()?;
        }
        Ok(())
    }
    /// Original getMinimumWidth/getMinimumHeight, not suggested/background minima.
    pub fn minimum_width(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).minimum_width
    }
    /// Original mMinHeight field.
    pub fn minimum_height(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).minimum_height
    }
    pub(super) fn has_focusable_super(&self, allow_auto: bool) -> Result<bool, CallbackFailure> {
        if !self.is_focusable_in_touch_mode() {
            let mut parent = self.parent()?;
            while let Some(group) = parent.and_then(|parent| parent.inherited_group()) {
                if group.should_block_touchscreen_focus()? { return Ok(false); }
                parent = group.view.parent()?;
            }
        }
        let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags;
        if flags & 0x0c != 0 || flags & 0x20 != 0 { return Ok(false); }
        Ok((allow_auto || flags & 0x10 == 0) && flags & 1 != 0)
    }
    pub(super) fn is_focused_by_default(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 & 0x40000 != 0
    }
    pub(super) fn has_size(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.bounds[3] > fields.bounds[1] && fields.bounds[2] > fields.bounds[0]
    }
    pub(super) fn can_take_focus(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.view_flags & 0x0c == 0 && fields.view_flags & 1 != 0
            && fields.view_flags & 0x20 == 0
            && (compatibility::can_focus_zero_sized() || fields.private_flags3 & 4 == 0
                || fields.private_flags & 0x1000 != 0
                || (fields.bounds[3] > fields.bounds[1] && fields.bounds[2] > fields.bounds[0]))
    }
    /// Reads View's original ENABLED flag.
    pub fn is_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).view_flags & 0x20 == 0
    }
    /// Original final temporary-detach flag; not inferred from AttachInfo.
    pub fn is_temporarily_detached(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 & 0x02000000 != 0
    }
    /// Queries the same attached Root's original ImeFocusController, or false when detached.
    pub fn has_ime_focus(&self) -> Result<bool, CallbackFailure> {
        Ok(self.view_root()?.map_or(false, |root| root.has_ime_focus()))
    }
    /// Same View callback state. Event-created timers/press/focus consumers are
    /// explicit positive gaps, not assumptions that every later loss is empty.
    /// # Safety
    /// Run on this concrete View's original hierarchy/main owner, retaining the
    /// same receiver, attached Root and component/code through virtual calls and
    /// failure release, without a View field guard across callbacks.
    #[inline(always)]
    pub unsafe fn on_window_focus_changed_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        has_focus: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_window_focus_changed_super_shared(receiver.as_view_object(), has_focus, read)
    }
    #[inline(never)]
    unsafe fn on_window_focus_changed_super_shared(&self, receiver: &dyn ViewObject,
        has_focus: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !has_focus {
            if self.is_pressed() {
                receiver.set_pressed(false)?;
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x20000;
            if self.is_focused() { self.notify_focus_change_to_ime(false)?; }
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_check_for_long_press.is_some() {
                self.remove_long_press_callback_in_read(read)?;
            }
            self.remove_tap_callback_in_read(read)?;
            receiver.on_focus_lost()?;
        } else if self.is_focused() {
            self.notify_focus_change_to_ime(true)?;
        }
        receiver.refresh_drawable_state()
    }
    pub(super) unsafe fn on_focus_lost_super<O: ViewObject + ?Sized>(&self, receiver: &O)
        -> Result<(), CallbackFailure> {
        self.reset_pressed_state(receiver)
    }
    #[inline(always)]
    pub(super) unsafe fn reset_pressed_state<O: ViewObject + ?Sized>(&self, receiver:&O)
        -> Result<(),CallbackFailure>{
        self.reset_pressed_state_shared(receiver.as_view_object())
    }
    #[inline(never)]
    unsafe fn reset_pressed_state_shared(&self, receiver: &dyn ViewObject)
        -> Result<(),CallbackFailure>{
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x20 != 0 { return Ok(()); }
        if self.is_pressed() {
            receiver.set_pressed(false)?;
            let pending = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                !fields.has_performed_long_press && fields.pending_check_for_long_press.is_some()
            };
            if pending {
                self.remove_long_press_callback()?;
            }
        }
        Ok(())
    }
    /// Reads the original REQUEST_TRANSPARENT_REGIONS flag.
    pub fn requests_transparent_regions(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 0x200 != 0
    }
    /// Reads this View's original focused flag.
    pub fn is_focused(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 2 != 0
    }
    /// Reads the original FOCUSABLE_IN_TOUCH_MODE flag.
    pub fn is_focusable_in_touch_mode(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x40000 != 0
    }
    pub(super) unsafe fn request_focus_super(&self, direction: i32,
        previous: Option<&crate::native_rect::Rect>) -> Result<bool, CallbackFailure> {
        if !self.can_take_focus(){return Ok(false);}
        if self.is_in_touch_mode()? && !self.is_focusable_in_touch_mode(){return Ok(false);}
        let touch=self.is_focusable_in_touch_mode();
        let mut ancestor=self.parent()?;
        while let Some(group)=ancestor.and_then(|parent|parent.inherited_group()){
            if group.descendant_focusability()==0x60000 || (!touch && group.should_block_touchscreen_focus()?){return Ok(false);}
            ancestor=group.view.parent()?;
        }
        if !self.is_layout_valid(){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags|=1;}
        else{self.clear_parents_want_focus()?;}
        self.handle_focus_gain(direction,previous)?;
        Ok(true)
    }
    pub(super) fn clear_parents_want_focus(&self)->Result<(),CallbackFailure>{
        if let Some(group)=self.parent()?.and_then(|parent|parent.inherited_group()){
            group.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags&=!1;
            group.view.clear_parents_want_focus()?;
        }
        Ok(())
    }
    pub(super) fn has_parent_wants_focus(&self)->Result<bool,CallbackFailure>{
        let mut parent=self.parent()?;
        while let Some(group)=parent.and_then(|parent|parent.inherited_group()){
            if group.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags&1!=0{return Ok(true);}
            parent=group.view.parent()?;
        }
        Ok(false)
    }
    fn keyboard_cluster(&self)->Result<Option<ViewReference>,CallbackFailure>{
        if let Some(group)=self.parent()?.and_then(|parent|parent.inherited_group()){
            let cluster=group.view.keyboard_cluster()?;
            if cluster.is_some(){return Ok(cluster);}
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3&0x8000!=0{return self.reference().map(Some);}
        }
        Ok(None)
    }
    unsafe fn handle_focus_gain(&self,direction:i32,previous:Option<&crate::native_rect::Rect>)->Result<(),CallbackFailure>{
        if self.is_focused(){return Ok(());}
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags|=2;
        let old=if self.attach_info().is_some(){self.inherited_view().root_view()?.find_focus()?}else{None};
        let this=self.reference()?;
        if let Some(parent)=self.parent()?{
            parent.request_child_focus(&this,Some(&this))?;
            if let Some(old)=old.as_ref(){
                let old_cluster=old.view().keyboard_cluster()?;
                let cluster=self.keyboard_cluster()?;
                let same=match (&old_cluster,&cluster){(None,None)=>true,(Some(a),Some(b))=>a.same_instance(b),_=>false};
                if !same{return Err(construction::unpaired("View actual cross-keyboard-cluster focus memory"));}
            }
        }
        if let Some(attach)=self.attach_info(){
            let observer=crate::native_view_tree_observer::ViewTreeObserver::escaping(attach.tree_observer.clone())?;
            observer.read()?.dispatch_on_global_focus_change(old.as_ref().map(ViewReference::as_reference).as_ref(),Some(&this.as_reference()))?;
        }
        if previous.is_some(){return Err(construction::unpaired("original non-null focus Rect object carrier"));}
        let allocation=this.allocation()?;
        allocation.on_focus_changed(true,direction,None)?;
        allocation.refresh_drawable_state()
    }
    /// Original clearFocusInternal with its separate propagate/refocus choices.
    /// # Safety
    /// Same actual serialized hierarchy and complete receiver/source to RETURN.
    pub unsafe fn clear_focus_internal(&self,propagate:bool,refocus:bool)->Result<(),CallbackFailure>{
        if !self.is_focused(){return Ok(());}
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags&=!2;
        self.clear_parents_want_focus()?;
        let this=self.reference()?;
        if propagate{if let Some(parent)=self.parent()?{parent.clear_child_focus(&this)?;}}
        let allocation=this.allocation()?;
        allocation.on_focus_changed(false,0,None)?;
        allocation.refresh_drawable_state()?;
        if propagate && (!refocus || !self.root_view_request_focus()?) {
            self.notify_global_focus_cleared(&this)?;
        }
        Ok(())
    }

    /// # Safety
    /// The View and its attached root stay live on the hierarchy Looper.
    pub(crate) unsafe fn request_focus_from_touch(&self) -> Result<bool, CallbackFailure> {
        let receiver = self.reference()?.allocation()?;
        if receiver.is_in_touch_mode()? {
            if let Some(root) = self.view_root()? {
                unsafe { root.ensure_touch_mode(false)? };
            }
        }
        unsafe { receiver.request_focus(130, None) }
    }

    pub(super) unsafe fn root_view_request_focus(&self) -> Result<bool, CallbackFailure> {
        self.inherited_view().root_view()?.allocation()?.request_focus(130, None)
    }

    pub(super) unsafe fn notify_global_focus_cleared(&self, old_focus: &ViewReference)
        -> Result<(), CallbackFailure> {
        if let Some(attach) = self.attach_info() {
            let observer = crate::native_view_tree_observer::ViewTreeObserver::escaping(attach.tree_observer.clone())?;
            observer.read()?.dispatch_on_global_focus_change(Some(&old_focus.as_reference()), None)?;
        }
        Ok(())
    }
    pub(crate) unsafe fn request_accessibility_focus(&self, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<bool, CallbackFailure> {
        const ACCESSIBILITY_FOCUSED: i32 = 0x0400_0000;
        const TYPE_VIEW_ACCESSIBILITY_FOCUSED: i32 = 0x8000;
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let constructor = context.accessibility_constructor_context()?;
        let manager = crate::native_view::context_accessibility_manager(context.as_ref(), constructor)?;
        let failure = native_binder_failure_sdk::status_to_callback_failure;
        if !manager.is_enabled().map_err(failure)?
            || !manager.is_touch_exploration_enabled().map_err(failure)? || self.visibility() != 0 {
            return Ok(false);
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags2 & ACCESSIBILITY_FOCUSED != 0 { return Ok(false); }
            fields.private_flags2 |= ACCESSIBILITY_FOCUSED;
        }
        let receiver = read.rooted()?;
        if let Some(root) = self.view_root()? {
            root.set_accessibility_focus_host(&receiver)?;
        }
        self.invalidate()?;
        receiver.allocation()?.send_accessibility_event(TYPE_VIEW_ACCESSIBILITY_FOCUSED)?;
        Ok(true)
    }

}
impl ViewGroup {
    pub(super) unsafe fn has_focusable_super(&self, allow_auto: bool, dispatch_explicit: bool)
        -> Result<bool, CallbackFailure> {
        let flags = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags;
        if flags & 0x0c != 0 { return Ok(false); }
        if (allow_auto || flags & 0x10 == 0) && flags & 1 != 0 { return Ok(true); }
        if self.descendant_focusability() == 0x60000 { return Ok(false); }
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            let focusable = children.with_child(index, |child| {
                if dispatch_explicit { child.has_explicit_focusable() } else { child.has_focusable() }
            })?;
            if focusable { return Ok(true); }
        }
        Ok(false)
    }
    /// Same nullable mFocused value. The temporary original field read bridges
    /// its prior sources to this outward result without a guard across rooting.
    pub fn focused_child(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let child = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).focused.clone();
        child.map(|child| ViewBinding::from_allocation(&child).rooted()).transpose()
    }
    pub(super) unsafe fn dispatch_unhandled_move(&self, focused: &ViewReference, direction: i32)
        -> Result<bool, CallbackFailure> {
        let Some(child) = self.focused_child()? else { return Ok(false) };
        unsafe { child.allocation()?.dispatch_unhandled_move(focused, direction) }
    }
    /// Original clearFocus takes and NULLS mFocused before the child call.
    /// Actual old source is loaned outside storage until outward rooting returns;
    /// a child failure must not restore the cleared Android field.
    pub(super) fn take_focused_child(&self)->Result<Option<ViewReference>,CallbackFailure>{
        let child=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).focused.clone();
        self.store_focused_child(None)?;
        child.map(|child|ViewBinding::from_allocation(&child).rooted()).transpose()
    }
    /// Original captured mChildren/count loop; each receiver is selected from
    /// that SAME array's live slot before independent callback admission.
    pub(super) unsafe fn dispatch_set_pressed_super(&self, pressed: bool)
        -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| {
                if !pressed || (!child.is_clickable()? && !child.inherited_view().is_long_clickable()) {
                    child.set_pressed(pressed)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_window_focus_children(&self, has_focus: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array_in_read(Some(read.receiver))?;
        for index in 0..count {
            children.with_child_in_read(index, |child, source| {
                let source = source.ok_or_else(|| construction::unpaired("window-focus child has no selected source"))?;
                child.dispatch_window_focus_changed_in_read(has_focus, &crate::native_view::ViewReadLoan::new(source))
            })?;
        }
        Ok(())
    }
    /// Reads the same ViewGroup's original descendant-focusability bits.
    pub fn descendant_focusability(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags & 0x60000
    }
    /// Tests the original nullable focused-child member.
    pub fn has_focused_child(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).focused.is_some()
    }
    pub(super) unsafe fn restore_default_child_focus(&self) -> Result<bool, CallbackFailure> {
        let child = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).default_focus.clone();
        if let Some(child) = child {
            if self.descendant_focusability() != 0x60000 && child.inherited_view().visibility() == 0
                && child.inherited_view().reference()?.allocation()?.restore_default_focus()? { return Ok(true); }
        }
        Ok(false)
    }
    #[inline(always)]
    pub(super) unsafe fn request_focus_super<O: ViewObject + ?Sized>(&self, receiver: &O, direction: i32,
        previous: Option<&crate::native_rect::Rect>) -> Result<bool, CallbackFailure> {
        self.request_focus_super_shared(receiver.as_view_object(), direction, previous)
    }
    #[inline(never)]
    unsafe fn request_focus_super_shared(&self, receiver: &dyn ViewObject, direction: i32,
        previous: Option<&crate::native_rect::Rect>) -> Result<bool, CallbackFailure> {
        let result = match self.descendant_focusability() {
            0x60000 => self.view.request_focus_super(direction, previous)?,
            0x20000 => self.view.request_focus_super(direction, previous)?
                || receiver.on_request_focus_in_descendants(direction, previous)?,
            0x40000 => receiver.on_request_focus_in_descendants(direction, previous)?
                || self.view.request_focus_super(direction, previous)?,
            value => return Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("descendant focusability must be one of FOCUS_BEFORE_DESCENDANTS, FOCUS_AFTER_DESCENDANTS, FOCUS_BLOCK_DESCENDANTS but is {value}")
                    .to_utf16_vec()))),
        };
        if result {
            let mut fields = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if (fields.private_flags3 & 4 == 0 || fields.private_flags & 0x1000 != 0)
                && fields.private_flags & 1 == 0 {
                fields.private_flags |= 1;
            }
        }
        Ok(result)
    }
    pub(super) unsafe fn request_focus_in_descendants(&self, direction: i32,
        previous: Option<&crate::native_rect::Rect>) -> Result<bool, CallbackFailure> {
        let (children, count) = self.rooted_child_array()?;
        let forward = direction & 2 != 0;
        for ordinal in 0..count {
            let index = if forward { ordinal } else { count - 1 - ordinal };
            let focused = children.with_child(index, |child| {
                if child.inherited_view().visibility() == 0 {
                    return child.request_focus(direction, previous);
                }
                Ok(false)
            })?;
            if focused { return Ok(true); }
        }
        Ok(false)
    }
}

impl ViewGroup {
    pub(super) fn should_block_touchscreen_focus(&self)->Result<bool,CallbackFailure>{
        if !self.boolean_flag(0x04000000) || !self.view.has_touchscreen()? {
            return Ok(false);
        }
        if !self.view.is_navigation_cluster() {
            return Ok(true);
        }
        if self.view.is_focused() || self.has_focused_child() {
            return Ok(false);
        }
        Ok(self.keyboard_navigation_cluster()?.is_some_and(|cluster| Arc::ptr_eq(&cluster, &self.view)))
    }

    pub(super) fn keyboard_navigation_cluster(&self) -> Result<Option<Arc<View>>, CallbackFailure> {
        let mut outermost = None;
        let mut current = self.view.clone();
        while let Some(parent) = current.parent()?.and_then(|parent| parent.field_view()) {
            if current.is_navigation_cluster() {
                outermost = Some(current);
            }
            current = parent;
        }
        Ok(outermost)
    }
    // mFocused owns the actual child; the replaced child retires outside the lock.
    fn store_focused_child(&self,value:Option<Arc<dyn ViewObject>>)->Result<(),CallbackFailure>{
        let old=std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).focused,value);
        drop(old);Ok(())
    }
    pub(super) unsafe fn unfocus_super(&self,focused:Option<&ViewReference>)->Result<(),CallbackFailure>{
        if let Some(child)=self.focused_child()?{
            child.allocation()?.unfocus(focused)?;
            self.store_focused_child(None)?;
        }else{self.view.clear_focus_internal(false,false)?;}
        Ok(())
    }
    pub(super) unsafe fn request_child_focus_super(&self,child:&ViewReference,focused:Option<&ViewReference>)->Result<(),CallbackFailure>{
        if self.descendant_focusability()==0x60000{return Ok(());}
        self.view.clear_focus_internal(false,false)?;
        let current=self.focused_child()?;
        if !current.as_ref().map_or(false,|current|current.same_instance(child)){
            if let Some(current)=current{current.allocation()?.unfocus(focused)?;}
            self.store_focused_child(Some(child.allocation()?))?;
        }
        if let Some(parent)=self.view.parent()?{parent.request_child_focus(&self.view.reference()?,focused)?;}
        Ok(())
    }
    pub(super) unsafe fn clear_child_focus_super(&self)->Result<(),CallbackFailure>{
        self.store_focused_child(None)?;
        if let Some(parent)=self.view.parent()?{parent.clear_child_focus(&self.view.reference()?)?;}
        Ok(())
    }
    pub(super) unsafe fn focusable_view_available_super(&self,view:&ViewReference)->Result<(),CallbackFailure>{
        if self.view.parent()?.is_some() && self.descendant_focusability()!=0x60000
            && self.view.visibility()==0
            && (self.view.is_focusable_in_touch_mode() || !self.should_block_touchscreen_focus()?)
            && !(self.view.is_focused() && self.descendant_focusability()!=0x40000){
            self.view.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.focusable_view_available(view)?;
        }
        Ok(())
    }
}
