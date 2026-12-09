// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatusBarIconController.DarkIconManager for ordinary system resource icons.

use crate::{
    dark_icon_dispatcher::DarkIconDispatcher,
    status_bar_content_insets_provider::ids::STATUS_BAR_ICON_PADDING,
    status_bar_icon_controller::{IconManager, LegacyIconHolder, StatusBarIconControllerImpl},
    status_bar_icon_view::StatusBarIconView,
    status_icon_container::StatusIconContainer,
    status_bar_window_controller::ids::STATUS_BAR_ICON_SIZE,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_linear_layout_client::LinearLayout;
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk as throwable;
use native_view_client::{ViewMember, ViewResult};
use std::{collections::BTreeSet, sync::{Arc, Mutex, MutexGuard, Weak}};

/// Owns the original collapsed bar icon container, using its real Framework children.
/// - group / inward member / original ViewGroup / fragment view retirement.
/// - context / inward member / constructor Context's source / component retirement.
/// - dispatcher / shared member / original tint registry / final owner release.
/// - controller / inward weak / same process-wide controller / removal or retirement.
pub struct DarkIconManager {
    group: ViewMember<StatusIconContainer>,
    context: InwardApplicationContext,
    handler: Handler,
    dispatcher: Arc<DarkIconDispatcher>,
    controller: Mutex<Weak<StatusBarIconControllerImpl>>,
    block_list: Mutex<BTreeSet<Vec<u16>>>,
    icon_size: i32,
    padding: i32,
}

impl DarkIconManager {
    /// The original DarkIconManager receives an already-constructed LinearLayout.
    /// # Safety
    /// Same root/Context on MAIN, with the bar's complete source alive through return.
    pub fn new(group: ViewResult, context: InwardApplicationContext, handler: Handler,
        dispatcher: Arc<DarkIconDispatcher>) -> Result<Arc<Self>, CallbackFailure> {
        let group = StatusIconContainer::admit(group)?;
        let resources = group.view().resources()?.ok_or_else(throwable::null_pointer_failure)?;
        let icon_size = resources.dimension(STATUS_BAR_ICON_SIZE).map_err(ResourceReadError::into_callback_failure)?;
        let padding = resources.dimension(STATUS_BAR_ICON_PADDING).map_err(ResourceReadError::into_callback_failure)?;
        Ok(Arc::new(Self { group: group.member(), context, handler, dispatcher,
            controller: Mutex::new(Weak::new()), block_list: Mutex::new(BTreeSet::new()),
            icon_size, padding }))
    }

    /// Original IconManager.setBlockList refreshes this same group through the controller.
    pub fn set_block_list(self: &Arc<Self>, values: BTreeSet<Vec<u16>>) -> Result<(), CallbackFailure> {
        self.check_main()?;
        *lock(&self.block_list) = values;
        let controller = lock(&self.controller).upgrade();
        if let Some(controller) = controller {
            let receiver: Arc<dyn IconManager> = self.clone();
            controller.remove_icon_group(&receiver)?;
            controller.add_icon_group(receiver)?;
        }
        Ok(())
    }

    fn check_main(&self) -> Result<(), CallbackFailure> {
        if self.handler.is_current_thread() { return Ok(()); }
        let message: Vec<u16> = "Should be called from the main thread.".encode_utf16().collect();
        Err(throwable::illegal_state_message(Some(&message)))
    }
}

impl IconManager for DarkIconManager {
    fn set_controller(&self, controller: &Arc<StatusBarIconControllerImpl>) {
        *lock(&self.controller) = Arc::downgrade(controller);
    }

    fn group_identity(&self) -> usize { self.group.identity() }

    fn on_icon_added(&self, index: i32, slot: Option<&[u16]>, blocked: bool,
        holder: &LegacyIconHolder) -> Result<(), CallbackFailure> {
        self.check_main()?;
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let blocked = blocked || slot.is_some_and(|slot| lock(&self.block_list).contains(slot));
        let parent = self.group.acquire_on_owner()?;
        let constructor = parent.view().context()?;
        let child = StatusBarIconView::construct(&constructor, &context, slot, blocked, holder.icon())?;
        let params = LinearLayout::layout_params(-2, self.icon_size)?;
        params.set_margin_fields([self.padding, 0, self.padding, 0])?;
        parent.view().add_view(Some(child.view()), index, &params)?;
        self.dispatcher.add_icon(&child)
    }

    fn on_set_icon_holder(&self, index: i32, holder: &LegacyIconHolder) -> Result<(), CallbackFailure> {
        self.check_main()?;
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let parent = self.group.acquire_on_owner()?;
        let child = parent.view().child_at(index)?.ok_or_else(throwable::null_pointer_failure)?;
        let child = StatusBarIconView::admit(child)?;
        StatusBarIconView::set_icon_on(&child, &context, holder.icon())?;
        self.dispatcher.apply_icon(&child)
    }

    fn on_remove_icon(&self, index: i32) -> Result<(), CallbackFailure> {
        self.check_main()?;
        let parent = self.group.acquire_on_owner()?;
        if let Some(child) = parent.view().child_at(index)? {
            self.dispatcher.remove_receiver(child.member());
        }
        parent.view().remove_view_at(index)
    }

    fn destroy(&self) -> Result<(), CallbackFailure> {
        self.check_main()?;
        let parent = self.group.acquire_on_owner()?;
        for index in 0..parent.view().child_count()? {
            if let Some(child) = parent.view().child_at(index)? {
                self.dispatcher.remove_receiver(child.member());
            }
        }
        parent.view().remove_all_views()
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
