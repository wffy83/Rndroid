// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewTreeObserver.java
// Copyright (C) 2008 The Android Open Source Project

//! Original ViewTreeObserver state, listener order and live/old collections.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use native_application_abi::SourceLease;
use native_application_abi::fields::{CallbackBorrow, CallbackSource};
mod pre_draw;
mod window_events;
pub use pre_draw::{ObserverRead, ViewTreeObserverLease};

impl ViewTreeObserverLease {
    pub(crate) fn add_global_layout_callback(&self, listener: Arc<dyn OnGlobalLayoutListener>)
        -> Result<(), CallbackFailure> {
        let read = self.read()?;
        read.check_is_alive()?;
        self.global_layout_listeners.ensure_array(&read)?.add(Some(listener))
    }

    pub(crate) fn remove_global_layout_callback(&self, listener: &Arc<dyn OnGlobalLayoutListener>)
        -> Result<(), CallbackFailure> {
        self.read()?.check_is_alive()?;
        if let Some(array) = self.global_layout_listeners.array() {
            array.remove_same(Some(listener))?;
        }
        Ok(())
    }

    pub(crate) fn add_scroll_changed_callback(&self, listener: Arc<dyn OnScrollChangedListener>)
        -> Result<(), CallbackFailure> {
        let observer = self.read()?;
        observer.check_is_alive()?;
        self.scroll_changed_listeners.ensure_array(&observer)?.add(Some(listener))
    }

    pub(crate) fn remove_scroll_changed_callback(&self, listener: &Arc<dyn OnScrollChangedListener>)
        -> Result<(), CallbackFailure> {
        self.read()?.check_is_alive()?;
        if let Some(array) = self.scroll_changed_listeners.array() {
            array.remove_same(Some(listener))?;
        }
        Ok(())
    }
}

fn unpaired_scope() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "ViewTreeObserver listener has no actual typed capture issuer"))
}
/// Original OnPreDrawListener; invocations stay on the actual hierarchy/main owner.
pub trait OnPreDrawListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Original external callback identity, or the native Arc identity when absent.
    fn external_identity(&self) -> Option<usize> { None }
    /// Original declaring class name used by pre-draw cancellation diagnostics.
    fn class_name(&self) -> &[u16];
    /// Returns this original listener's allow-draw decision.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_pre_draw(&self) -> Result<bool, CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_pre_draw_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<bool, CallbackFailure> {
        self.on_pre_draw()
    }
}
/// Original OnComputeInternalInsetsListener; invocations stay on the actual hierarchy/main owner.
pub trait OnComputeInternalInsetsListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Updates this same original internal-insets callback argument.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_compute_internal_insets(&self, info: &InternalInsetsInfo) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_compute_internal_insets_in_borrow(&self, _borrow: &CallbackBorrow<'_>, info: &InternalInsetsInfo) -> Result<(), CallbackFailure> {
        self.on_compute_internal_insets(info)
    }
}
/// Original OnEnterAnimationCompleteListener; invocations stay on the actual hierarchy/main owner.
pub trait OnEnterAnimationCompleteListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Runs this original enter-animation completion callback.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_enter_animation_complete(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_enter_animation_complete_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_enter_animation_complete()
    }
}
/// Original OnWindowAttachListener; invocations stay on the actual hierarchy/main owner.
pub trait OnWindowAttachListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Runs the original window-attachment callback.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_window_attached(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_window_attached_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_window_attached()
    }
    /// Runs the original window-detachment callback.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_window_detached(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_window_detached_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_window_detached()
    }
}
/// Original OnWindowVisibilityChangeListener; invocations stay on the actual hierarchy/main owner.
pub trait OnWindowVisibilityChangeListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Original external callback identity, or the native Arc identity when absent.
    fn external_identity(&self) -> Option<usize> { None }
    /// Delivers the original live window visibility value.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_window_visibility_changed(&self, visibility: i32) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_window_visibility_changed_in_borrow(&self, _borrow: &CallbackBorrow<'_>, visibility: i32) -> Result<(), CallbackFailure> {
        self.on_window_visibility_changed(visibility)
    }
}
/// Original OnWindowFocusChangeListener; invocations stay on the actual hierarchy/main owner.
pub trait OnWindowFocusChangeListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Original external callback identity, or the native Arc identity when absent.
    fn external_identity(&self) -> Option<usize> { None }
    /// Delivers the original window-focus transition.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_window_focus_changed_in_borrow(&self, _borrow: &CallbackBorrow<'_>, has_focus: bool) -> Result<(), CallbackFailure> {
        self.on_window_focus_changed(has_focus)
    }
}
/// Original OnGlobalFocusChangeListener; invocations stay on the actual hierarchy/main owner.
pub trait OnGlobalFocusChangeListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Original external callback identity, or the native Arc identity when absent.
    fn external_identity(&self) -> Option<usize> { None }
    /// Delivers the same nullable old/new focus receivers.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_global_focus_changed(&self, old: Option<&native_application_abi::Reference>, new: Option<&native_application_abi::Reference>) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_global_focus_changed_in_borrow(&self, _borrow: &CallbackBorrow<'_>, old: Option<&native_application_abi::Reference>, new: Option<&native_application_abi::Reference>) -> Result<(), CallbackFailure> {
        self.on_global_focus_changed(old, new)
    }
}
/// Original OnGlobalLayoutListener; invocations stay on the actual hierarchy/main owner.
pub trait OnGlobalLayoutListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Runs the original global-layout callback.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_global_layout(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_global_layout_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_global_layout()
    }
}
/// Original OnTouchModeChangeListener; invocations stay on the actual hierarchy/main owner.
pub trait OnTouchModeChangeListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Delivers the original touch-mode value.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_touch_mode_changed(&self, in_touch_mode: bool) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_touch_mode_changed_in_borrow(&self, _borrow: &CallbackBorrow<'_>, in_touch_mode: bool) -> Result<(), CallbackFailure> {
        self.on_touch_mode_changed(in_touch_mode)
    }
}
/// Original OnDrawListener; invocations stay on the actual hierarchy/main owner.
pub trait OnDrawListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Original external callback identity, or the native Arc identity when absent.
    fn external_identity(&self) -> Option<usize> { None }
    /// Runs this original drawing callback.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_draw(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_draw_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_draw()
    }
}
/// Original hidden window-shown callback on the hierarchy's actual owner.
pub trait OnWindowShownListener: Send + Sync {
    /// Declare this same callback's captures under the supplied actual issuer.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Invoke the original window-shown callback.
    /// # Safety
    /// Use its actual owner/thread and retain its target, captures and code
    /// through invocation, failure readout and final release RETURN.
    unsafe fn on_window_shown(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact captured entry without issuing another receiver source.
    /// # Safety
    /// The borrow names this same callback entry and remains held on its actual
    /// owner through invocation, failure readout and final release RETURN.
    unsafe fn on_window_shown_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_window_shown()
    }
}
/// Original OnScrollChangedListener; invocations stay on the actual hierarchy/main owner.
pub trait OnScrollChangedListener: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Runs the original scroll-change callback.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn on_scroll_changed(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn on_scroll_changed_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.on_scroll_changed()
    }
}
/// Original OnSystemGestureExclusionRectsChanged; invocations stay on the actual hierarchy/main owner.
pub trait OnSystemGestureExclusionRectsChanged: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Delivers the original gesture-exclusion rectangles.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn accept(&self, rects: &crate::native_window_session_client::KeepClearRectList) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn accept_in_borrow(&self, _borrow: &CallbackBorrow<'_>, rects: &crate::native_window_session_client::KeepClearRectList) -> Result<(), CallbackFailure> {
        self.accept(rects)
    }
}
/// Original FrameCommitRunnable; invocations stay on the actual hierarchy/main owner.
pub trait FrameCommitRunnable: Send + Sync {
    /// Capture actual weak/enclosing targets at dispatch or independent transfer.
    /// A missing implementation must not silently erase a real capture.
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Err(unpaired_scope()) }
    /// Runs the original frame-commit Runnable.
    ///
    /// # Safety
    /// Invoke on this callback's original owner/thread, retaining its actual
    /// target and old Access/captures through call, CF and
    /// final release RETURN. Hold no added listener storage lock across reentry.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old callback with its explicitly captured receiver receipts.
    /// # Safety
    /// The borrow names this actual callback entry on its original owner and
    /// remains held through invocation and actual release RETURN.
    unsafe fn run_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> {
        self.run()
    }
}
/// Same detached original list with its selected complete support, captured before
/// its observer slot is cleared. Its targets retain their own actual fences.
pub struct FrameCommitList { array: Arc<pre_draw::Array<dyn FrameCommitRunnable>>, _capture: Arc<pre_draw::Access<dyn FrameCommitRunnable>> }
impl FrameCommitList {
    /// Reads the same detached list's emptiness while its support stays held.
    pub fn is_empty(&self) -> bool { self.array.size() == 0 }
}

// Original class field, reassigned by each ViewTreeObserver constructor rather
// than captured once for the first View or copied to individual observers.
static ILLEGAL_ON_DRAW_MODIFICATION_IS_FATAL: AtomicBool = AtomicBool::new(false);

struct InsetsFields {
    content_insets: crate::native_rect::Rect,
    visible_insets: crate::native_rect::Rect,
    touchable_insets: i32,
}
/// Original ViewTreeObserver.InternalInsetsInfo. Shared aliases name this same
/// object and its final native Region. Short field loans end before invoking
/// listeners, so reentrant callbacks do not hold an exclusive object borrow.
pub struct InternalInsetsInfo {
    fields: Mutex<InsetsFields>,
    region: Arc<Mutex<crate::native_graphics_region_client::Region>>,
}
impl InternalInsetsInfo {
    /// Original empty rectangles/Region and initial touchable-insets mode.
    pub fn new() -> Self {
        let content_insets = crate::native_rect::Rect::default();
        let visible_insets = crate::native_rect::Rect::default();
        let touchable_region = crate::native_graphics_region_client::Region::new();
        Self { fields: Mutex::new(InsetsFields { content_insets, visible_insets, touchable_insets: 0 }),
            region: Arc::new(Mutex::new(touchable_region)) }
    }
    /// Reads the original content rectangle at this access, not at callback entry.
    pub fn content_insets(&self) -> crate::native_rect::Rect {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_insets
    }
    /// Reads the original visible rectangle at this access.
    pub fn visible_insets(&self) -> crate::native_rect::Rect {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_insets
    }
    /// Updates only contentInsets.top, preserving the other live rectangle fields.
    pub fn set_content_top(&self, top: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_insets.top = top;
    }
    /// Updates only visibleInsets.top on this same object.
    pub fn set_visible_top(&self, top: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_insets.top = top;
    }
    /// Retains the SAME final Region, not a copied geometry or temporary handle.
    /// Its short native geometry loan must end before callbacks or Binder calls.
    pub fn touchable_region(&self) -> Arc<Mutex<crate::native_graphics_region_client::Region>> {
        self.region.clone()
    }
    /// Reads the current original touchable-insets mode.
    pub fn touchable_insets(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touchable_insets
    }
    /// Original setTouchableInsets, without changing the final Region allocation.
    pub fn set_touchable_insets(&self, mode: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touchable_insets = mode;
    }
    /// Original reset, including clear on the existing same Region allocation.
    pub fn reset(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_insets = crate::native_rect::Rect::default();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_insets = crate::native_rect::Rect::default();
        self.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_empty();
        self.set_touchable_insets(0);
    }
    /// Original emptiness predicate in content/visible/Region/mode order.
    pub fn is_empty(&self) -> bool {
        self.content_insets().is_empty() && self.visible_insets().is_empty()
            && self.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
            && self.touchable_insets() == 0
    }
    /// Original mode/rectangle/Region-value equality, not Region identity.
    pub fn equals(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) { return true; }
        self.touchable_insets() == other.touchable_insets()
            && self.content_insets() == other.content_insets()
            && self.visible_insets() == other.visible_insets()
            && (Arc::ptr_eq(&self.region, &other.region)
                || self.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .equals_region(Some(&other.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner))))
    }
    /// Original sequential field copy, retaining this object's Region allocation.
    pub fn set(&self, other: &Self) {
        let content = other.content_insets();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_insets = content;
        let visible = other.visible_insets();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_insets = visible;
        if !Arc::ptr_eq(&self.region, &other.region) {
            self.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set(&other.region.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
        self.set_touchable_insets(other.touchable_insets());
    }
}
impl Default for InternalInsetsInfo { fn default() -> Self { Self::new() } }

/// Same original live/dead tree observer and its separate listener collections.
pub struct ViewTreeObserver {
    global_focus_listeners: pre_draw::Slot<window_events::WindowArray>,
    window_focus_listeners: pre_draw::Slot<window_events::WindowArray>,
    window_visibility_listeners: pre_draw::Slot<window_events::WindowArray>,
    global_layout_listeners: pre_draw::Slot<pre_draw::Array<dyn OnGlobalLayoutListener>>,
    touch_mode_listeners: pre_draw::Slot<window_events::WindowArray>,
    pre_draw_listeners: pre_draw::Slot<pre_draw::Array<dyn OnPreDrawListener>>,
    compute_insets_listeners: pre_draw::Slot<pre_draw::Array<dyn OnComputeInternalInsetsListener>>,
    enter_animation_complete_listeners: pre_draw::Slot<window_events::WindowArray>,
    window_attach_listeners: pre_draw::Slot<window_events::WindowArray>,
    draw_listeners: pre_draw::Slot<pre_draw::Array<dyn OnDrawListener>>,
    scroll_changed_listeners: pre_draw::Slot<pre_draw::Array<dyn OnScrollChangedListener>>,
    gesture_exclusion_listeners: pre_draw::Slot<pre_draw::Array<dyn OnSystemGestureExclusionRectsChanged>>,
    frame_commit_listeners: pre_draw::Slot<pre_draw::Array<dyn FrameCommitRunnable>>,
    window_shown_listeners: pre_draw::Slot<pre_draw::Array<dyn OnWindowShownListener>>,
    window_shown: AtomicBool,
    alive: AtomicBool, in_dispatch_on_draw: AtomicBool,
    last_pre_draw_cancel_reason: Mutex<Option<Vec<u16>>>,
}
impl ViewTreeObserver {
    /// Runs the same Context.getApplicationInfo().targetSdkVersion expression
    /// at this constructor's original point, after AttachInfo's other assignments.
    pub fn new(target_sdk: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<Arc<Self>, CallbackFailure> {
        let observer = Self { alive: AtomicBool::new(true), in_dispatch_on_draw: AtomicBool::new(false),
            global_focus_listeners: pre_draw::Slot::new(),
            window_focus_listeners: pre_draw::Slot::new(),
            window_visibility_listeners: pre_draw::Slot::new(),
            global_layout_listeners: pre_draw::Slot::new(),
            touch_mode_listeners: pre_draw::Slot::new(),
            pre_draw_listeners: pre_draw::Slot::new(),
            compute_insets_listeners: pre_draw::Slot::new(),
            enter_animation_complete_listeners: pre_draw::Slot::new(),
            window_attach_listeners: pre_draw::Slot::new(),
            draw_listeners: pre_draw::Slot::new(),
            scroll_changed_listeners: pre_draw::Slot::new(),
            gesture_exclusion_listeners: pre_draw::Slot::new(),
            frame_commit_listeners: pre_draw::Slot::new(),
            window_shown_listeners: pre_draw::Slot::new(),
            window_shown: AtomicBool::new(false),
            last_pre_draw_cancel_reason: Mutex::new(None) };
        ILLEGAL_ON_DRAW_MODIFICATION_IS_FATAL.store(target_sdk()? >= 26, Ordering::Relaxed);
        Ok(Arc::new(observer))
    }
    /// Original isAlive field read, not a Root/attach readiness test.
    pub fn is_alive(&self) -> bool { self.alive.load(Ordering::Relaxed) }
    /// Original kill used only after the listener merge has completed normally.
    pub fn kill(&self) { self.alive.store(false, Ordering::Relaxed); }
    /// Accepts the SAME physical observer selected by its original owner.
    /// The alias owns listener data. Active dispatch snapshots capture enclosing
    /// targets; passive aliases do not implicitly retain a View hierarchy.
    pub fn escaping(observer: Arc<Self>) -> Result<ViewTreeObserverLease, CallbackFailure> {
        ViewTreeObserverLease::full(observer)
    }

}

impl ObserverRead<'_> {
    /// Original attach merge for the actual listener fields. Assignment shares
    /// the source collection itself; it does not snapshot/clear that field or
    /// invent registrations for absent listener producers.
    /// # Safety
    /// Both observers and their source callbacks remain on the original
    /// hierarchy's main owner, not concurrently mutated from another thread.
    pub unsafe fn merge(&self, observer: &ObserverRead<'_>) -> Result<(), CallbackFailure> {
        // Keep original field order, collection sharing and final-only kill.
        self.window_attach_listeners.merge(&observer.window_attach_listeners, self, observer)?;
        self.window_focus_listeners.merge(&observer.window_focus_listeners, self, observer)?;
        self.window_visibility_listeners.merge(&observer.window_visibility_listeners, self, observer)?;
        self.global_focus_listeners.merge(&observer.global_focus_listeners, self, observer)?;
        self.global_layout_listeners.merge(&observer.global_layout_listeners, self, observer)?;
        self.pre_draw_listeners.merge(&observer.pre_draw_listeners, self, observer)?;
        self.draw_listeners.merge(&observer.draw_listeners, self, observer)?;
        if let Some(array) = observer.frame_commit_listeners.take() {
            self.frame_commit_listeners.append_or_share(&array)?;
        }
        self.touch_mode_listeners.merge(&observer.touch_mode_listeners, self, observer)?;
        self.compute_insets_listeners.merge(&observer.compute_insets_listeners, self, observer)?;
        self.scroll_changed_listeners.merge(&observer.scroll_changed_listeners, self, observer)?;
        self.window_shown_listeners.merge(&observer.window_shown_listeners, self, observer)?;
        self.gesture_exclusion_listeners.merge(&observer.gesture_exclusion_listeners, self, observer)?;
        // Android 14 does not merge onEnterAnimationComplete.
        observer.kill();
        Ok(())
    }
    /// Same class field used by original add/remove-on-draw operations.
    fn check_on_draw_modification(&self, adding: bool) -> Result<(), CallbackFailure> {
        if !self.in_dispatch_on_draw.load(Ordering::Relaxed) { return Ok(()); }
        let message = if adding { "Cannot call addOnDrawListener inside of onDraw" }
            else { "Cannot call removeOnDrawListener inside of onDraw" }.to_utf16_vec();
        // Original constructs before reading the class-static fatal flag. The
        // existing producer completion distinguishes construction failure from
        // the successfully created IllegalStateException, without class guesses.
        let result = unsafe { native_core_oj::native_throwable_sdk_owner::native_illegal_state_exception_sdk_new_message(
            message.as_ptr(), message.len()) };
        let failed = !result.failure.is_null();
        let exception = unsafe { native_throwable_sdk::constructor_failure(result) };
        if failed || ViewTreeObserver::illegal_on_draw_modification_is_fatal() { return Err(exception); }
        let readout = native_throwable_sdk::borrowed_readout(&exception).ok_or_else(|| exception.clone())?;
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
            &"ViewTreeObserver".to_utf16_vec(), &message, readout) }
            .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
        Ok(())
    }
    /// Original alive check, nullable ArrayList allocation BEFORE illegal-
    /// modification check, then nullable add. No eager listener null guard.
    fn add_on_draw_listener_body(&self, listener: Option<Arc<dyn OnDrawListener>>)
        -> Result<(), CallbackFailure> {
        self.add_on_draw_listener_with(|| Ok(listener))
    }
    /// Same original add with foreign argument retention after its alive/list/
    /// in-dispatch checks. The adapter executes without any observer storage lock.
    #[inline(never)]
    fn add_on_draw_listener_with_body(&self,
        listener: &mut dyn FnMut() -> Result<Option<Arc<dyn OnDrawListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let array = self.draw_listeners.ensure_array(self)?;
        self.check_on_draw_modification(true)?;
        array.add(listener()?)
    }
    /// Original absent list returns before the illegal-modification check.
    /// Removal uses the same actual list, and old-target retirement is outside
    /// its storage guard. Selected actual Native listeners inherit equals.
    fn remove_on_draw_listener_body(&self, listener: Option<&Arc<dyn OnDrawListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let Some(array) = self.draw_listeners.array() else { return Ok(()); };
        self.check_on_draw_modification(false)?;
        array.remove_same(listener)
    }
    /// Thin API adapter's original remove; no replacement callback is constructed.
    fn remove_on_draw_listener_identity_body(&self, identity: Option<usize>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let Some(array) = self.draw_listeners.array() else { return Ok(()); };
        self.check_on_draw_modification(false)?;
        array.remove_external_identity(identity)
    }
    /// Original alive check, lazy same CopyOnWriteArray, and nullable listener insertion.
    fn add_system_gesture_exclusion_listener_body(&self, listener: Option<Arc<dyn OnSystemGestureExclusionRectsChanged>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        self.gesture_exclusion_listeners.ensure_array(self)?.add(listener)
    }
    /// Original first-same listener removal; absent collection stays absent.
    fn remove_system_gesture_exclusion_listener_body(&self, listener: Option<&Arc<dyn OnSystemGestureExclusionRectsChanged>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        if let Some(array) = self.gesture_exclusion_listeners.array() { array.remove_same(listener)?; }
        Ok(())
    }

    fn check_is_alive(&self) -> Result<(), CallbackFailure> {
        if !self.is_alive() {
            return Err(illegal_state("This ViewTreeObserver is not alive, call getViewTreeObserver() again"));
        }
        Ok(())
    }
    /// Same selected Root pre-draw listener; no registration-time null check.
    fn add_on_pre_draw_listener_body(&self, listener: Option<Arc<dyn OnPreDrawListener>>)
        -> Result<(), CallbackFailure> {
        self.add_on_pre_draw_listener_with(|| Ok(listener))
    }
    /// Original pre-draw add, retaining the actual SDK callback only after the
    /// alive check and original nullable array creation, outside storage guards.
    #[inline(never)]
    fn add_on_pre_draw_listener_with_body(&self,
        listener: &mut dyn FnMut() -> Result<Option<Arc<dyn OnPreDrawListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let array = self.pre_draw_listeners.ensure_array(self)?;
        array.add(listener()?)?;
        Ok(())
    }
    /// Original alive check followed by removal from the existing pre-draw array.
    fn remove_on_pre_draw_listener_body(&self, listener: Option<&Arc<dyn OnPreDrawListener>>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let array = self.pre_draw_listeners.array();
        if let Some(array) = array { array.remove_same(listener)?; }
        Ok(())
    }
    /// Same original pre-draw array removal by the caller's actual object identity.
    fn remove_on_pre_draw_listener_identity_body(&self, identity: Option<usize>)
        -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        if let Some(array) = self.pre_draw_listeners.array() {
            array.remove_external_identity(identity)?;
        }
        Ok(())
    }
    /// Original nullable pre-draw array's currently selected size.
    pub fn has_on_pre_draw_listeners(&self) -> bool {
        let array = self.pre_draw_listeners.array();
        array.map_or(false, |array| array.size() > 0)
    }

    /// Original diagnostic recorded during the most recent pre-draw dispatch.
    pub fn last_dispatch_on_pre_draw_canceled_reason(&self) -> Option<Vec<u16>> {
        self.last_pre_draw_cancel_reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original alive check/lazy array/add for the same in/out inset callback.
    fn add_on_compute_internal_insets_listener_body(&self,
        listener: Option<Arc<dyn OnComputeInternalInsetsListener>>) -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        self.compute_insets_listeners.ensure_array(self)?.add(listener)
    }
    /// Original alive check/removal, without allocating an absent array.
    fn remove_on_compute_internal_insets_listener_body(&self,
        listener: Option<&Arc<dyn OnComputeInternalInsetsListener>>) -> Result<(), CallbackFailure> {
        self.check_is_alive()?;
        let array = self.compute_insets_listeners.array();
        if let Some(array) = array { array.remove_same(listener)?; }
        Ok(())
    }
    /// Original nullable compute-insets array's currently selected size.
    pub fn has_compute_internal_insets_listeners(&self) -> bool {
        let array = self.compute_insets_listeners.array();
        array.map_or(false, |array| array.size() > 0)
    }

}

fn illegal_state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}

// Callback targets and their selected old support retire in the caller's
// explicit tuple/struct order on either outcome. Only an escaping failure
// needs a heap holder; successful dispatch retires these same values directly.
fn finish_dispatch<R, H: Send + Sync + 'static>(result: Result<R, CallbackFailure>, retained: H)
    -> Result<R, CallbackFailure> {
    match result {
        Ok(value) => { drop(retained); Ok(value) }
        Err(error) => Err(error),
    }
}

impl ObserverRead<'_> {
    /// Original CopyOnWriteArray Access/start/end finally, without an alive check.
    /// # Safety
    /// Same hierarchy/main owner and whole callback/component/code through failure release.
    pub unsafe fn dispatch_system_gesture_exclusion_changed(&self, rects: &crate::native_window_session_client::KeepClearRectList) -> Result<(), CallbackFailure> {
        let Some(array) = self.gesture_exclusion_listeners.selected(self)? else { return Ok(()); };
        if array.size() == 0 { return Ok(()); }
        let access = array.start()?;
        let result = (|| {
            for (entry_index, listener) in access.data().iter().enumerate() {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                listener.accept_in_borrow(&access.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?, rects)?;
            }
            Ok(())
        })();
        array.end();
        access.finish(result)
    }
    /// Original capture returns the same list, clearing only the observer field.
    /// The current Home hierarchy has no frame-commit registration producer;
    /// capture still reads this actual nullable field rather than a fixed null.
    pub fn capture_frame_commit_callbacks(&self) -> Result<Option<FrameCommitList>, CallbackFailure> {
        let Some(list) = self.frame_commit_listeners.selected(self)? else { return Ok(None); };
        let capture = list.capture()?;
        let array = self.frame_commit_listeners.take().expect("same original frame callback list");
        Ok(Some(FrameCommitList { array, _capture: capture }))
    }
    /// Original fixed count/live ArrayList indexes and normal-only flag clear.
    /// # Safety
    /// Same original main hierarchy and actual listener/code lifetimes.
    pub unsafe fn dispatch_on_draw(&self) -> Result<(), CallbackFailure> {
        let listeners = self.draw_listeners.selected(self)?;
        if let Some(listeners) = listeners {
            self.in_dispatch_on_draw.store(true, Ordering::Relaxed);
            let count = listeners.size();
            let result: Result<(), CallbackFailure> = (|| {
                // A dispatch-local original strong list also covers listeners
                // added to this SAME live list by a legacy onDraw callback.
                for index in 0..count {
                    let (listener, selected) = listeners.get(index)?;
                    let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let result = {
                        let borrow = selected.borrow(&listener)?;
                        listener.on_draw_in_borrow(&borrow)
                    };
                    finish_dispatch(result, (listener, selected))?;
                }
                self.in_dispatch_on_draw.store(false, Ordering::Relaxed);
                Ok(())
            })();
            return finish_dispatch(result, listeners);
        }
        Ok(())
    }
    /// Original nonrecursive Access iteration, including its finally end.
    /// # Safety
    /// Same original main hierarchy and actual listener/code lifetimes.
    pub unsafe fn dispatch_on_scroll_changed(&self) -> Result<(), CallbackFailure> {
        let Some(array) = self.scroll_changed_listeners.selected(self)? else { return Ok(()); };
        if array.size() == 0 { return Ok(()); }
        let access = array.start()?;
        let result = (|| {
            for (entry_index, listener) in access.data().iter().enumerate() {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                listener.on_scroll_changed_in_borrow(&access.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?)?;
            }
            Ok(())
        })();
        array.end();
        access.finish(result)
    }
    /// Original nonrecursive global-layout Access iteration and finally end.
    /// # Safety
    /// Run on the original hierarchy main owner. Each actual callback/component
    /// and its code must remain rooted through its turn, including reentrant
    /// list changes, and any failure's subsequent final release.
    pub unsafe fn dispatch_on_global_layout(&self) -> Result<(), CallbackFailure> {
        let Some(array) = self.global_layout_listeners.selected(self)? else { return Ok(()); };
        if array.size() == 0 { return Ok(()); }
        let access = array.start()?;
        let result = (|| {
            for (entry_index, listener) in access.data().iter().enumerate() {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                listener.on_global_layout_in_borrow(&access.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?)?;
            }
            Ok(())
        })();
        array.end();
        access.finish(result)
    }
    /// The cancel flag is ORed, but every remaining listener still runs. The
    /// diagnostic records each subsequent class while the aggregate is true.
    /// # Safety
    /// Invoke on the actual hierarchy main owner with complete Root/callback code roots.
    pub unsafe fn dispatch_on_pre_draw(&self) -> Result<bool, CallbackFailure> {
        let previous = self.last_pre_draw_cancel_reason.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
        let array = self.pre_draw_listeners.selected(self)?;
        let Some(array) = array else { return Ok(false); };
        if array.size() == 0 { return Ok(false); }
        let access = array.start()?;
        let result: Result<bool, CallbackFailure> = (|| {
            let mut cancel = false;
            for (entry_index, listener) in access.data().iter().enumerate() {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let result = listener.on_pre_draw_in_borrow(&access.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?)?;
                cancel |= !result;
                if cancel {
                    let reason = listener.class_name().to_vec();
                    let previous = std::mem::replace(&mut *self.last_pre_draw_cancel_reason.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner), Some(reason));
                    drop(previous);
                }
            }
            Ok(cancel)
        })();
        // Original finally: install mDataCopy even if a listener threw. The old
        // Access keeps all targets/source roots through finally AND any owned
        // failure's subsequent readout/destruction, not only the last callback.
        array.end();
        access.finish(result)
    }
    /// # Safety
    /// Same actual hierarchy main owner, in/out object, and complete callback roots.
    pub unsafe fn dispatch_on_compute_internal_insets(&self, info: &InternalInsetsInfo)
        -> Result<(), CallbackFailure> {
        let array = self.compute_insets_listeners.selected(self)?;
        let Some(array) = array else { return Ok(()); };
        if array.size() == 0 { return Ok(()); }
        let access = array.start()?;
        let result: Result<(), CallbackFailure> = (|| {
            for (entry_index, listener) in access.data().iter().enumerate() {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let borrow = access.borrow(entry_index, Arc::as_ptr(listener).cast::<()>() as usize)?;
                listener.on_compute_internal_insets_in_borrow(&borrow, info)?;
            }
            Ok(())
        })();
        array.end();
        access.finish(result)
    }
}

impl ViewTreeObserver {
    /// Original class-static onDraw modification policy.
    pub fn illegal_on_draw_modification_is_fatal() -> bool {
        ILLEGAL_ON_DRAW_MODIFICATION_IS_FATAL.load(Ordering::Relaxed)
    }
}

impl ObserverRead<'_> {
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_draw_listener(&self, listener: Option<Arc<dyn OnDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_draw_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_draw_listener_with(&self,
        listener: impl FnOnce() -> Result<Option<Arc<dyn OnDrawListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        let result = {
            // Drop an uncalled factory before retaining the original failure,
            // just as the old by-value body did. No allocation or eager call.
            let mut listener = Some(listener);
            self.add_on_draw_listener_with_body(&mut ||
                listener.take().expect("one original listener factory")())
        };
        result
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_draw_listener(&self, listener: Option<&Arc<dyn OnDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_draw_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_draw_listener_identity(&self, identity: Option<usize>)
        -> Result<(), CallbackFailure>{
        self.remove_on_draw_listener_identity_body(identity)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_system_gesture_exclusion_listener(&self, listener: Option<Arc<dyn OnSystemGestureExclusionRectsChanged>>)
        -> Result<(), CallbackFailure>{
        self.add_system_gesture_exclusion_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_system_gesture_exclusion_listener(&self, listener: Option<&Arc<dyn OnSystemGestureExclusionRectsChanged>>)
        -> Result<(), CallbackFailure>{
        self.remove_system_gesture_exclusion_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_pre_draw_listener(&self, listener: Option<Arc<dyn OnPreDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.add_on_pre_draw_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_pre_draw_listener_with(&self,
        listener: impl FnOnce() -> Result<Option<Arc<dyn OnPreDrawListener>>, CallbackFailure>)
        -> Result<(), CallbackFailure>{
        let result = {
            // Drop an uncalled factory before retaining the original failure,
            // just as the old by-value body did. No allocation or eager call.
            let mut listener = Some(listener);
            self.add_on_pre_draw_listener_with_body(&mut ||
                listener.take().expect("one original listener factory")())
        };
        result
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_pre_draw_listener(&self, listener: Option<&Arc<dyn OnPreDrawListener>>)
        -> Result<(), CallbackFailure>{
        self.remove_on_pre_draw_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_pre_draw_listener_identity(&self, identity: Option<usize>)
        -> Result<(), CallbackFailure>{
        self.remove_on_pre_draw_listener_identity_body(identity)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn add_on_compute_internal_insets_listener(&self,
        listener: Option<Arc<dyn OnComputeInternalInsetsListener>>) -> Result<(), CallbackFailure>{
        self.add_on_compute_internal_insets_listener_body(listener)
    }
    /// Same borrowed edit, retaining this exact O/outer on failure.
    pub fn remove_on_compute_internal_insets_listener(&self,
        listener: Option<&Arc<dyn OnComputeInternalInsetsListener>>) -> Result<(), CallbackFailure>{
        self.remove_on_compute_internal_insets_listener_body(listener)
    }
}
