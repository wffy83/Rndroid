// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ImeFocusController.java
// Copyright (C) 2019 The Android Open Source Project

//! The original ViewRoot-owned ImeFocusController. The resident Root edge is
//! weak; a synchronous operation promotes that same complete Root allocation.
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_input_event::InputEventReference;
use crate::native_input_method_manager::{FinishedInputEvent, InputMethodManager, InputMethodRoot};
use crate::native_view::ViewReference;
use crate::native_window_manager_layout_params::WindowAttributesReference;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};

/// The actual Root's existing Context, hierarchy and IMM-facing identity.
/// Methods have no defaults: the constructor must supply the same whole Root.
pub trait FocusRoot: Send + Sync {
    /// Original Context.getSystemService(InputMethodManager.class), using its
    /// actual display/cache. This is neither the WMG default IMM nor a new one.
    /// # Safety
    /// The actual Context's main-local resource callback and component/image
    /// stay on their original owner through forContext's synchronous getter.
    unsafe fn input_method_manager(&self) -> Result<Option<Arc<InputMethodManager>>, CallbackFailure>;
    /// Same nullable mView, not a reconstructed hierarchy or Activity Decor lookup.
    fn root_view(&self) -> Result<Option<ViewReference>, CallbackFailure>;
    /// Roots this same Root for the IMM's original current-root member.
    fn input_method_root(&self) -> Result<Arc<dyn InputMethodRoot>, CallbackFailure>;
}

/// Same Root-owned focus controller and original lazily captured IMM delegate.
pub struct ImeFocusController {
    root: Weak<dyn FocusRoot>,
    has_ime_focus: AtomicBool,
    // Original nullable mDelegate, lazily read from the same IMM. This facet is
    // the IMM itself, retaining its one delegate/fields rather than a new policy.
    delegate: Mutex<Option<Arc<InputMethodManager>>>,
}
impl ImeFocusController {
    /// Original constructor only assigns mViewRootImpl after field initializers.
    pub fn new(root: Weak<dyn FocusRoot>) -> Self {
        Self { root, has_ime_focus: AtomicBool::new(false), delegate: Mutex::new(None) }
    }
    fn root(&self) -> Result<Arc<dyn FocusRoot>, CallbackFailure> {
        self.root.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedFocusRoot))
    }
    unsafe fn delegate(&self, root: &dyn FocusRoot) -> Result<Arc<InputMethodManager>, CallbackFailure> {
        let current = self.delegate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(current) = current { return Ok(current); }
        // No field guard crosses the original virtual Context getter.
        let imm = root.input_method_manager()?
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let delegate = imm.get_delegate();
        let previous = self.delegate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(delegate.clone());
        drop(previous);
        Ok(delegate)
    }
    /// Original display move clears only the cached delegate.
    pub fn on_moved_to_display(&self) {
        let previous = self.delegate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(previous);
    }
    /// # Safety
    /// This actual Root/hierarchy is retained on its original UI owner.
    pub unsafe fn on_traversal(&self, has_window_focus: bool,
        attributes: &WindowAttributesReference) -> Result<(), CallbackFailure> {
        let has_ime_focus = may_use_input_method(attributes);
        if !has_window_focus || in_local_focus_mode(attributes) { return Ok(()); }
        if has_ime_focus == self.has_ime_focus.load(Ordering::Relaxed) { return Ok(()); }
        self.has_ime_focus.store(has_ime_focus, Ordering::Relaxed);
        if has_ime_focus {
            let root = self.root()?;
            self.delegate(root.as_ref())?.on_pre_window_gained_focus(root.input_method_root()?)?;
            let view = root.root_view()?.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            let focused = view.find_focus()?;
            // Original second getImmDelegate follows findFocus, not the first
            // getter's snapshot. A moved display clears the actual cached field.
            self.delegate(root.as_ref())?.on_post_window_gained_focus(
                focused.as_ref().unwrap_or(&view), attributes)?;
        }
        Ok(())
    }
    /// # Safety
    /// Same original Root UI owner and complete component/image lease.
    pub unsafe fn on_pre_window_focus(&self, has_window_focus: bool,
        attributes: &WindowAttributesReference) -> Result<(), CallbackFailure> {
        self.has_ime_focus.store(may_use_input_method(attributes), Ordering::Relaxed);
        if !has_window_focus || !self.has_ime_focus.load(Ordering::Relaxed)
            || in_local_focus_mode(attributes) {
            if !has_window_focus {
                let root = self.root()?;
                self.delegate(root.as_ref())?.on_window_lost_focus(&root.input_method_root()?)?;
            }
        } else {
            let root = self.root()?;
            self.delegate(root.as_ref())?.on_pre_window_gained_focus(root.input_method_root()?)?;
        }
        Ok(())
    }
    /// # Safety
    /// Same original UI owner; focused_view remains rooted across IMM callbacks.
    pub unsafe fn on_post_window_focus(&self, focused_view: Option<&ViewReference>,
        has_window_focus: bool, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        if !has_window_focus || !self.has_ime_focus.load(Ordering::Relaxed)
            || in_local_focus_mode(attributes) { return Ok(()); }
        let root = self.root()?;
        let view = match focused_view { Some(view) => Some(view.clone()), None => root.root_view()? }
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        self.delegate(root.as_ref())?.on_post_window_gained_focus(&view, attributes)
    }
    /// # Safety
    /// Called by this same Root's original check-focus H message.
    pub unsafe fn on_scheduled_check_focus(&self) -> Result<(), CallbackFailure> {
        let root = self.root()?;
        self.delegate(root.as_ref())?.on_scheduled_check_focus(&root.input_method_root()?)
    }
    /// # Safety
    /// Same UI owner and original nullable View argument.
    pub unsafe fn on_view_focus_changed(&self, view: Option<&ViewReference>, has_focus: bool)
        -> Result<(), CallbackFailure> {
        let root = self.root()?;
        self.delegate(root.as_ref())?.on_view_focus_changed(view, has_focus)
    }
    /// # Safety
    /// The same attached View still has AttachInfo while this callback runs.
    pub unsafe fn on_view_detached_from_window(&self, view: &ViewReference)
        -> Result<(), CallbackFailure> {
        let root = self.root()?;
        self.delegate(root.as_ref())?.on_view_detached_from_window(view, &root.input_method_root()?)
    }
    /// # Safety
    /// WMG/remove calls on the same original UI owner before Root detach.
    pub unsafe fn on_window_dismissed(&self) -> Result<(), CallbackFailure> {
        let root = self.root()?;
        self.delegate(root.as_ref())?.on_window_dismissed(&root.input_method_root()?)?;
        // Not a finally: the original assignment does not run on delegate failure.
        self.has_ime_focus.store(false, Ordering::Relaxed);
        Ok(())
    }
    /// Original focus/local-mode gate and dispatch through this Root's Context IMM.
    /// # Safety
    /// Use this same controller on its original UI/hierarchy owner, retaining
    /// the actual Root/Context/component and code through the getter, callback
    /// failure readout and release. No additional cached IMM delegate is used.
    pub unsafe fn on_process_ime_input_stage(&self, attributes: &WindowAttributesReference,
        event: InputEventReference, callback: FinishedInputEvent,
        handler: impl FnOnce() -> Result<Handler, CallbackFailure>)
        -> Result<i32, CallbackFailure> {
        if !self.has_ime_focus.load(Ordering::Relaxed) || in_local_focus_mode(attributes) {
            return Ok(0); // Original DISPATCH_NOT_HANDLED.
        }
        let root = self.root()?;
        let Some(imm) = root.input_method_manager()? else { return Ok(0); };
        imm.dispatch_input_event(event, callback, handler()?)
    }
    /// Original any-thread field read, independent of View or window visibility.
    pub fn has_ime_focus(&self) -> bool { self.has_ime_focus.load(Ordering::Relaxed) }
}
fn may_use_input_method(attributes: &WindowAttributesReference) -> bool {
    let flags = attributes.attributes().flags.load(Ordering::Relaxed);
    flags & 0x0000_0008 == 0 && flags & 0x0002_0000 == 0
}
fn in_local_focus_mode(attributes: &WindowAttributesReference) -> bool {
    attributes.attributes().flags.load(Ordering::Relaxed) & 0x1000_0000 != 0
}
#[derive(Debug)]
struct ReleasedFocusRoot;
impl std::fmt::Display for ReleasedFocusRoot {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ImeFocusController active callback lost its original whole Root lease")
    }
}
impl std::error::Error for ReleasedFocusRoot {}
