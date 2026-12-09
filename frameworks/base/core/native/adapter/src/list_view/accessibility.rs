// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AbsListView's list and row actions, including ListView's collection items.
use super::{position_scroller, AdapterViewOwner, ListView, Result};
use crate::{
    native_accessibility_node_info::{action, AccessibilityNode, CollectionItem},
    native_bundle_object::BundleReference,
    native_view::{ViewLayoutParamsReference, ViewReference},
};

impl ListView {
    pub(super) unsafe fn perform_list_accessibility_action(&self, action: i32,
        arguments: Option<&BundleReference>,
    ) -> Result<bool> {
        let view = self.base.view();
        if unsafe { view.perform_accessibility_action_super(self, action, arguments)? } { return Ok(true); }
        let forward = match action {
            action::SCROLL_FORWARD | action::SCROLL_DOWN => true,
            action::SCROLL_BACKWARD | action::SCROLL_UP => false,
            action::SCROLL_TO_POSITION => {
                let row = arguments.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .get_int("android.view.accessibility.action.ARGUMENT_ROW_INT", -1)?;
                if row < 0 { return Ok(false); }
                let target = row.min(self.base.count().wrapping_sub(1));
                unsafe { self.smooth_scroll_to(position_scroller::PositionRequest::Visible { target, bound: -1 })?; }
                return Ok(true);
            }
            _ => return Ok(false),
        };
        if !view.is_enabled() { return Ok(false); }
        let can_scroll = if forward { self.can_scroll_down()? } else { self.can_scroll_up()? };
        if !can_scroll { return Ok(false); }
        let [_, top, _, bottom] = self.state().list_padding;
        let page = view.height().wrapping_sub(top).wrapping_sub(bottom);
        let distance = if forward { page } else { page.wrapping_neg() };
        unsafe { self.smooth_scroll_by(distance, position_scroller::DURATION, false, false)?; }
        Ok(true)
    }

    pub(crate) unsafe fn initialize_accessibility_item(&self, row: &ViewReference, node: &mut AccessibilityNode)
        -> Result<()> {
        let position = self.base.position_for_view(Some(row))?;
        let params = bound_row_params(row);
        if position != -1 {
            let actionable = self.base.view().is_enabled() && params.is_none_or(|params| params.is_enabled);
            if position == self.base.selected_item_position() {
                node.set_property(AccessibilityNode::SELECTED, true);
                if actionable { node.standard_actions |= action::CLEAR_SELECTION as i64; }
            } else if actionable {
                node.standard_actions |= action::SELECT as i64;
            }
            if !unsafe { row.allocation()?.has_explicit_focusable()? } {
                node.set_property(AccessibilityNode::CLICKABLE, actionable);
                if actionable { node.standard_actions |= action::CLICK as i64; }
            }
            if self.base.view().is_long_clickable() {
                node.set_property(AccessibilityNode::LONG_CLICKABLE, actionable);
                if actionable { node.standard_actions |= action::LONG_CLICK as i64; }
            }
        }
        node.collection_item = Some(CollectionItem {
            row: position,
            heading: params.is_some_and(|params| params.view_type == crate::native_adapter::HEADER_OR_FOOTER_VIEW_TYPE),
            checked: self.item_checked(position),
        });
        Ok(())
    }

    pub(crate) unsafe fn perform_accessibility_item_action(&self, row: &ViewReference, action: i32)
        -> Result<bool> {
        let position = self.base.position_for_view(Some(row))?;
        let Some(adapter) = self.binding.adapter() else { return Ok(false); };
        if position == -1 || position >= adapter.count()? || !self.base.view().is_enabled()
            || !bound_row_params(row).is_some_and(|params| params.is_enabled)
        {
            return Ok(false);
        }
        match action {
            action::CLEAR_SELECTION if self.base.selected_item_position() == position => {
                self.set_selection(-1)?;
                Ok(true)
            }
            action::SELECT if self.base.selected_item_position() != position => {
                self.set_selection(position)?;
                Ok(true)
            }
            action::CLICK if !unsafe { row.allocation()?.has_explicit_focusable()? } => {
                let id = self.base.item_id_at_position(self, position)?;
                unsafe { self.perform_list_click(Some(row), position, id) }
            }
            action::LONG_CLICK if self.base.view().is_long_clickable() => {
                let id = self.base.item_id_at_position(self, position)?;
                unsafe { self.call_long_click(Some(row), position, id, None) }
            }
            _ => Ok(false),
        }
    }
}

fn bound_row_params(row: &ViewReference) -> Option<super::super::list_layout_params::RowFields> {
    let ViewLayoutParamsReference::Group(params) = row.view().layout_params()? else { return None; };
    let fields = *params.list_layout()?.fields();
    Some(fields)
}
