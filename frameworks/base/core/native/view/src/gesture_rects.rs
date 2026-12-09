// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View rectangles/position Runnable. Inward listener edges are weak;
//! accepted dispatchers root the whole View until queue recycle/discard.
use super::{construction, CallbackFailure, ConstructorResources, View, ViewReference};
use native_handler_runtime::{CallbackToken, HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_window_session_client::KeepClearRectList;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
pub(super) struct ListenerInfo {
    exclusion_rects: Option<KeepClearRectList>,
    prefer_keep_clear: bool,
    keep_clear_rects: Option<KeepClearRectList>,
    unrestricted_keep_clear_rects: Option<KeepClearRectList>,
    handwriting_area: Option<Arc<Mutex<crate::native_rect::Rect>>>,
    position_listener: Option<Arc<dyn crate::native_render_node::PositionUpdateListener>>,
    position_changed_update: Option<Arc<ViewUpdate>>,
}
#[derive(Clone, Copy)]
enum Update { Gesture, KeepClear, Handwriting, Position }
struct ViewUpdate { view: Weak<View>, token: CallbackToken, update: Update }
struct PostedUpdate { runnable: Arc<ViewUpdate>, source: ViewReference }
impl TypedEventDispatcher<()> for PostedUpdate {
    fn dispatch(&self, _event: ()) { unreachable!("fallible original View Runnable"); }
    fn try_dispatch(&self, _event: ()) -> Result<(), CallbackFailure> {
        // Pending.dispatcher survives dispatch and only leaves at original recycle/discard.
        unsafe { self.source.view().run_position_update(self.runnable.update) }
    }
}
struct PositionListener(Weak<View>);
impl crate::native_render_node::PositionUpdateListener for PositionListener {
    fn position_changed(&self, _frame: i64, _bounds: [i32; 4]) -> Result<(), CallbackFailure> { self.post() }
    fn position_lost(&self, _frame: i64) -> Result<(), CallbackFailure> { self.post() }
}
impl PositionListener {
    fn post(&self) -> Result<(), CallbackFailure> {
        let Some(view) = self.0.upgrade() else { return Ok(()); };
        let update = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .gesture_info.position_changed_update.clone();
        view.post_update(update)
    }
}
fn post_result(result: Result<(), HandlerError>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post(false) is ignored.
        Err(HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}
impl View {
    /// Original preference field commit, listener update and same Handler front-post.
    /// # Safety
    /// The same serialized View/Context/complete object remains rooted.
    pub unsafe fn set_prefer_keep_clear(self: &Arc<Self>, enabled: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            fields.gesture_info.prefer_keep_clear = enabled;
        }
        self.update_position_listener()?;
        self.post_keep_clear_update()
    }
    /// Original auto-handwriting flag precedes the same position listener and postUpdate.
    /// # Safety
    /// Same hierarchy/main owner, complete receiver and original Context/code roots.
    pub unsafe fn set_auto_handwriting_enabled(self: &Arc<Self>, enabled: bool) -> Result<(), CallbackFailure> {
        self.set_constructor_flag4(0x0001_0000, enabled);
        self.update_position_listener()?;
        self.post_update(Some(Arc::new(ViewUpdate { view: Arc::downgrade(self),
            token: CallbackToken::new(), update: Update::Handwriting })))
    }
    /// Original member list, including nullable ListenerInfo/list and local Rect aliases.
    pub fn system_gesture_exclusion_rects(&self) -> KeepClearRectList {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .gesture_info.exclusion_rects.clone().unwrap_or_else(KeepClearRectList::empty)
    }
    /// Original commit precedes listener registration and asynchronous update.
    /// # Safety
    /// Same serialized hierarchy/main owner and whole View/component/image.
    pub unsafe fn set_system_gesture_exclusion_rects(self: &Arc<Self>, rects: Option<&KeepClearRectList>)
        -> Result<(), CallbackFailure> {
        let rects = rects.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if rects.is_empty() && !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listener_info_initialized { return Ok(()); }
        let list = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            fields.gesture_info.exclusion_rects.clone()
        };
        if let Some(list) = list { list.clear()?; list.add_all(rects)?; }
        else {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .gesture_info.exclusion_rects = Some(KeepClearRectList::from_elements(rects.elements()));
        }
        self.update_position_listener()?;
        self.post_gesture_update()
    }
    /// Original same PFLAG3_AGGREGATED_VISIBLE.
    pub fn is_aggregated_visible(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 & 0x2000_0000 != 0
    }
    /// Original same PFLAG4_AUTO_HANDWRITING_ENABLED.
    pub fn is_auto_handwriting_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 & 0x0001_0000 != 0
    }
    /// Original setHandwritingArea retains the supplied nullable Rect itself.
    /// Commit precedes position-listener changes and the same front-of-queue update,
    /// including when detached or auto-handwriting is disabled. No caller lock spans either.
    /// # Safety
    /// Same serialized View/Context/component and complete receiver through CF/RETURN.
    pub(super) unsafe fn set_handwriting_area(self: &Arc<Self>,
        area: Option<Arc<Mutex<crate::native_rect::Rect>>>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.gesture_info.handwriting_area, area)
        };
        drop(retired);
        self.update_position_listener()?;
        self.post_update(Some(Arc::new(ViewUpdate { view: Arc::downgrade(self),
            token: CallbackToken::new(), update: Update::Handwriting })))
    }
    /// Original nullable member value copy, not an invented handwriting area.
    pub fn handwriting_area(&self) -> Option<crate::native_rect::Rect> {
        let area = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .gesture_info.handwriting_area.clone();
        area.map(|area| *area.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    /// Original focus/configuration/member gates; includes the real View bounds when selected.
    /// # Safety
    /// Same hierarchy/main owner and actual Context resource getter.
    pub unsafe fn collect_prefer_keep_clear_rects(&self) -> Result<KeepClearRectList, CallbackFailure> {
        let focused = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 2 != 0;
        let keep_for_focus = if focused {
            let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
                &ConstructorResources::framework().configuration)?.prefer_keep_clear_for_focus_enabled()
        } else { false };
        let (prefer, custom) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.gesture_info.prefer_keep_clear, fields.gesture_info.keep_clear_rects.clone())
        };
        if !prefer && !keep_for_focus && custom.is_none() { return Ok(KeepClearRectList::empty()); }
        let mut rects = Vec::new();
        if prefer || keep_for_focus {
            let bounds = self.bounds();
            rects.push(Some(Arc::new(Mutex::new(crate::native_rect::Rect { left: 0, top: 0,
                right: bounds[2].wrapping_sub(bounds[0]), bottom: bounds[3].wrapping_sub(bounds[1]) }))));
        }
        if let Some(custom) = custom { rects.extend(custom.elements()); }
        Ok(KeepClearRectList::from_elements(rects))
    }
    /// Original unrestricted collector returns the same local member or emptyList.
    pub fn collect_unrestricted_keep_clear_rects(&self) -> KeepClearRectList {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .gesture_info.unrestricted_keep_clear_rects.clone().unwrap_or_else(KeepClearRectList::empty)
    }
    pub(super) unsafe fn update_position_listener(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).listener_info_initialized = true;
        let empty = self.system_gesture_exclusion_rects().is_empty()
            && self.collect_prefer_keep_clear_rects()?.is_empty()
            && self.collect_unrestricted_keep_clear_rects().is_empty()
            && (self.handwriting_area().is_none() || !self.is_auto_handwriting_enabled());
        let (listener, node) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.gesture_info.position_listener.clone(), fields.render_node.clone())
        };
        if empty {
            if let Some(listener) = listener {
                node.ok_or_else(|| construction::unpaired("View constructor RenderNode"))?
                    .remove_position_update_listener(&listener);
                let retired = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (fields.gesture_info.position_listener.take(), fields.gesture_info.position_changed_update.take())
                };
                drop(retired);
            }
        } else if listener.is_none() {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .gesture_info.position_changed_update = Some(Arc::new(ViewUpdate {
                    view: Arc::downgrade(self), token: CallbackToken::new(), update: Update::Position }));
            let listener: Arc<dyn crate::native_render_node::PositionUpdateListener> = Arc::new(PositionListener(Arc::downgrade(self)));
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .gesture_info.position_listener = Some(listener.clone());
            node.ok_or_else(|| construction::unpaired("View constructor RenderNode"))?.add_position_update_listener(listener);
        }
        Ok(())
    }
    fn post_update(&self, runnable: Option<Arc<ViewUpdate>>) -> Result<(), CallbackFailure> {
        let Some(handler) = self.handler()? else { return Ok(()); };
        match runnable {
            Some(runnable) => {
                let view = runnable.view.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?;
                let token = runnable.token;
                let posted = Arc::new(PostedUpdate { runnable, source: view.reference()? });
                post_result(handler.typed(posted).send_at_front((), MessageOptions { callback_token: Some(token), ..Default::default() }))
            }
            // Racing post(null) still queues H0 at front: the actual Root's default
            // body is empty and retains only its same Handler/Root, not this View.
            None => {
                let message = native_message_client::Message::obtain();
                // Original getPostMessage(null) has no Runnable callback. Dispatch
                // through the SAME Root Handler, not a sender-specific no-op target.
                let _accepted = unsafe { crate::native_message::send_to_handler_at_front(
                    message.as_raw(), handler.into_owned_native_handle()) }
                    .map_err(|failure| unsafe { CallbackFailure::from_owned_handle(failure) })?;
                Ok(())
            },
        }
    }
    pub(super) unsafe fn post_gesture_update(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_update(Some(Arc::new(ViewUpdate { view: Arc::downgrade(self), token: CallbackToken::new(), update: Update::Gesture })))
    }
    pub(super) unsafe fn post_keep_clear_update(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_update(Some(Arc::new(ViewUpdate { view: Arc::downgrade(self), token: CallbackToken::new(), update: Update::KeepClear })))
    }
    unsafe fn run_position_update(self: &Arc<Self>, update: Update) -> Result<(), CallbackFailure> {
        if matches!(update, Update::Gesture | Update::Position) {
            if let Some(attach) = self.attach_info() {
                attach.view_root.rooted().ok_or_else(|| construction::unpaired("attached View Root lifetime"))?.into_owned()?
                    .update_gesture_exclusion_for_view(&self.reference()?.as_reference())?;
            }
        }
        if matches!(update, Update::KeepClear | Update::Position) {
            if let Some(attach) = self.attach_info() {
                attach.view_root.rooted().ok_or_else(|| construction::unpaired("attached View Root lifetime"))?.into_owned()?
                    .update_keep_clear_for_view(&self.reference()?.as_reference())?;
            }
        }
        if matches!(update, Update::Position | Update::Handwriting) && self.is_auto_handwriting_enabled() {
            if let Some(attach) = self.attach_info() {
                attach.view_root.rooted().ok_or_else(|| construction::unpaired("attached View Root lifetime"))?.into_owned()?
                    .update_handwriting_for_view(&self.reference()?.as_reference())?;
            }
        }
        Ok(())
    }
}
