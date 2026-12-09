// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! View and ViewGroup's real-node population on the original UI hierarchy.
use super::{AttachInfo, View, ViewObject, ViewReference};
use crate::{
    native_accessibility_node_info::{node_id, AccessibilityNode, HOST_VIEW_ID},
    native_spannable::PlainText,
};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

type Result<T> = std::result::Result<T, CallbackFailure>;

impl ViewReference {
    pub(crate) unsafe fn accessibility_node(&self) -> Result<AccessibilityNode> {
        let receiver = self.allocation()?;
        let mut node = AccessibilityNode {
            source: node_id(receiver.get_accessibility_view_id(), HOST_VIEW_ID),
            window_id: self.view().attach_info().map_or(-1, |attach| {
                attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_window_id
            }),
            ..AccessibilityNode::default()
        };
        unsafe { receiver.initialize_accessibility_node(&mut node)?; }
        if let Some(delegate) = self.view().accessibility_delegate() {
            unsafe { delegate.initialize_node(self, &mut node)?; }
        }
        Ok(node)
    }
}

impl View {
    pub(crate) unsafe fn initialize_accessibility_node_super(
        self: &Arc<Self>, receiver: &dyn ViewObject, node: &mut AccessibilityNode,
    ) -> Result<()> {
        let Some(attach) = self.attach_info() else { return Ok(()); };
        node.bounds_in_parent = self.drawing_rect();
        let window = unsafe { self.bounds_to_window(true)? };
        node.bounds_in_window = window.map(super::round_location);
        node.bounds_in_screen = unsafe { self.bounds_window_to_screen(&attach, window)? };
        if let Some(parent) = self.accessibility_parent()? {
            node.parent = node_id(parent.reference()?.allocation()?.get_accessibility_view_id(), HOST_VIEW_ID);
        }

        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        node.package = context.package_name()?.map(PlainText::from_owned);
        let flags = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_fetch_flags;
        let id = self.id() as u32;
        if flags & 0x100 != 0 && id != u32::MAX && id >> 24 != 0 {
            let resources = unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match resources.resource_name(id) {
                Ok(name) => node.view_id_resource_name = Some(name.encode_utf16().collect()),
                Err(error) if error.not_found => {},
                Err(error) => return Err(error.into_callback_failure()),
            }
        }
        node.class = Some(PlainText::from_owned(receiver.accessibility_class_name().to_vec()));
        let (accessibility_focused, live_region, state, description, pane) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.private_flags2 & 0x0400_0000 != 0, (fields.private_flags2 & 0x0180_0000) >> 23,
                fields.state_description.clone(), fields.content_description.clone(), fields.accessibility_pane_title.clone())
        };
        node.state_description = state;
        node.content_description = description;
        node.pane_title = pane;
        node.live_region = live_region;
        let enabled = self.is_enabled();
        let focused = self.is_focused();
        let focusable = self.is_focusable();
        let clickable = self.is_clickable();
        let long_clickable = self.is_long_clickable();
        for (property, value) in [
            (AccessibilityNode::FOCUSABLE, focusable),
            (AccessibilityNode::FOCUSED, focused),
            (AccessibilityNode::SELECTED, self.is_selected()),
            (AccessibilityNode::CLICKABLE, clickable),
            (AccessibilityNode::LONG_CLICKABLE, long_clickable),
            (AccessibilityNode::ENABLED, enabled),
            (AccessibilityNode::ACCESSIBILITY_FOCUSED, accessibility_focused),
            (AccessibilityNode::VISIBLE_TO_USER, unsafe { self.is_visible_to_user(receiver)? }),
            (AccessibilityNode::IMPORTANT, self.is_important_for_accessibility()?),
            (AccessibilityNode::DATA_SENSITIVE, self.is_accessibility_data_sensitive()),
        ] {
            node.set_property(property, value);
        }
        // Original ACTION_SELECT, CLEAR_SELECTION and accessibility focus are always advertised.
        node.standard_actions = AccessibilityNode::SHOW_ON_SCREEN
            | 4 | 8 | (if accessibility_focused { 128 } else { 64 });
        if focusable { node.standard_actions |= if focused { 2 } else { 1 }; }
        if clickable && enabled { node.standard_actions |= 16; }
        if long_clickable && enabled { node.standard_actions |= 32; }
        node.tooltip = self.tooltip_text();
        if node.tooltip.is_some() {
            node.standard_actions |= if self.tooltip_showing() { AccessibilityNode::HIDE_TOOLTIP }
                else { AccessibilityNode::SHOW_TOOLTIP };
        }
        if let Some(group) = receiver.inherited_group() {
            let (children, count) = group.rooted_child_array()?;
            for index in 0..count {
                children.with_child(index, |child| add_accessibility_children(child.as_ref(), &mut node.children))?;
            }
        }
        Ok(())
    }
}

fn add_accessibility_children(child: &dyn ViewObject, children: &mut Vec<i64>) -> Result<()> {
    let view = child.inherited_view();
    if view.visibility() != 0 { return Ok(()); }
    if view.include_for_accessibility(true)? {
        children.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        children.push(node_id(child.get_accessibility_view_id(), HOST_VIEW_ID));
    } else if let Some(group) = child.inherited_group() {
        let (slots, count) = group.rooted_child_array()?;
        for index in 0..count {
            slots.with_child(index, |child| add_accessibility_children(child.as_ref(), children))?;
        }
    }
    Ok(())
}

pub(crate) fn find_accessibility_view(id: i32, attach: &Arc<AttachInfo>) -> Result<Option<ViewReference>> {
    let Some(receiver) = super::accessibility_node_id::find(id) else { return Ok(None); };
    let view = receiver.inherited_view();
    if view.attach_info().is_none_or(|info| !Arc::ptr_eq(&info, attach))
        || !view.include_for_accessibility(true)? { return Ok(None); }
    view.reference().map(Some)
}
