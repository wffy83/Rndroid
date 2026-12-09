// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite constructors on the same LoadedApk/image. This runs only AFTER the
//! original Factory2/Activity.onCreateView path returns null. Unknown classes
//! keep the inflater's real failure/fallback path, never a substitute View.
use super::Launcher;
use crate::{bubble_text_view::BubbleTextView,launcher_root_view::LauncherRootView,
    views::{declared_view::DeclaredClass,scrim_view::ScrimView},
    statemanager::stateful_activity::StatefulActivity,
    util::system_ui_controller::SystemUiControllerOwner};

use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext,ViewResult};
use std::rc::Rc;
impl Launcher{
    /// Same image's original Fragment.instantiate class choice; no View alias.
    pub(crate) unsafe fn create_declared_fragment(&self,name:&[u16],_context:&ConstructorContext)
        ->Result<native_application_abi::Reference,CallbackFailure>{
        if name.iter().copied().eq(crate::qsb::qsb_fragment::QsbFragment::NAME.encode_utf16()){
            return crate::qsb::qsb_fragment::QsbFragment::construct();
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "actual LoadedApk Fragment class has no migrated constructor")))
    }
    /// # Safety
    /// Actual MAIN constructor, same enclosing Activity/LoadedApk Context and
    /// independently retained image code through constructor/error release.
    pub(crate) unsafe fn create_declared_view(&self,name:&[u16],context:&ConstructorContext,
        attributes:&native_system_resources_client::XmlParserSdkView)
        ->Result<Option<ViewResult>,CallbackFailure>{
        if name.iter().copied().eq(crate::views::accessibility_actions_view::AccessibilityActionsView::NAME.encode_utf16()){
            return crate::views::accessibility_actions_view::AccessibilityActionsView::construct(
                context,Some(attributes),self.self_weak.clone()).map(Some);
        }
        if name.iter().copied().eq(crate::views::double_shadow_bubble_text_view::DoubleShadowBubbleTextView::NAME.encode_utf16()){
            return crate::views::double_shadow_bubble_text_view::DoubleShadowBubbleTextView::construct(
                context,Some(attributes),0,self.self_weak.clone()).map(Some);
        }
        if name.iter().copied().eq(BubbleTextView::NAME.encode_utf16()){
            return BubbleTextView::construct(context,Some(attributes),0,self.self_weak.clone()).map(Some);
        }
        if name.iter().copied().eq(crate::cell_layout::CellLayout::NAME.encode_utf16()){
            return unsafe { crate::cell_layout::CellLayout::construct(context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::hotseat::Hotseat::NAME.encode_utf16()){
            return unsafe { crate::hotseat::Hotseat::construct(context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::dragndrop::drag_layer::DragLayer::NAME.encode_utf16()){
            return unsafe { crate::dragndrop::drag_layer::DragLayer::construct(context,Some(attributes),self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::all_apps::launcher_all_apps_container_view::LauncherAllAppsContainerView::NAME.encode_utf16()){
            return unsafe { crate::all_apps::launcher_all_apps_container_view::LauncherAllAppsContainerView::construct(
                context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::all_apps::all_apps_recycler_view::AllAppsRecyclerView::NAME.encode_utf16()){
            return unsafe { crate::all_apps::all_apps_recycler_view::AllAppsRecyclerView::construct(
                context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::all_apps::all_apps_recycler_view::SearchRecyclerView::NAME.encode_utf16()){
            return unsafe { crate::all_apps::all_apps_recycler_view::SearchRecyclerView::construct(
                context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::all_apps::floating_header_view::FloatingHeaderView::NAME.encode_utf16()){
            return unsafe { crate::all_apps::floating_header_view::FloatingHeaderView::construct(
                context,Some(attributes),self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::appprediction::prediction_row_view::PredictionRowView::NAME.encode_utf16()){
            return unsafe { crate::appprediction::prediction_row_view::PredictionRowView::construct(
                context,Some(attributes),self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::appprediction::apps_divider_view::AppsDividerView::NAME.encode_utf16()){
            return crate::appprediction::apps_divider_view::AppsDividerView::construct(
                context,Some(attributes),0,self.self_weak.clone()).map(Some);
        }
        if name.iter().copied().eq(crate::workprofile::personal_work_sliding_tab_strip::PersonalWorkSlidingTabStrip::NAME.encode_utf16()){
            return crate::workprofile::personal_work_sliding_tab_strip::PersonalWorkSlidingTabStrip::construct(
                context,Some(attributes),self.self_weak.clone()).map(Some);
        }
        if name.iter().copied().eq(crate::views::recycler_view_fast_scroller::RecyclerViewFastScroller::NAME.encode_utf16()){
            return crate::views::recycler_view_fast_scroller::RecyclerViewFastScroller::construct(
                context,Some(attributes),0).map(Some);
        }
        if name.iter().copied().eq(crate::all_apps::search::apps_search_container_layout::AppsSearchContainerLayout::NAME.encode_utf16()){
            return unsafe { crate::all_apps::search::apps_search_container_layout::AppsSearchContainerLayout::construct(
                context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::workspace::Workspace::NAME.encode_utf16()){
            return crate::workspace::Workspace::construct(context,Some(attributes),0,self.self_weak.clone()).map(Some);
        }
        if name.iter().copied().eq(crate::drop_target_bar::DropTargetBar::NAME.encode_utf16()){
            return unsafe { crate::drop_target_bar::DropTargetBar::construct(context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::delete_drop_target::DeleteDropTarget::NAME.encode_utf16()){
            return unsafe { crate::delete_drop_target::DeleteDropTarget::construct(context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::secondary_drop_target::SecondaryDropTarget::NAME.encode_utf16()){
            return unsafe { crate::secondary_drop_target::SecondaryDropTarget::construct(context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::quickstep::views::recents_view::RecentsView::NAME.encode_utf16()){
            return unsafe { crate::quickstep::views::recents_view::RecentsView::construct(
                context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::quickstep::views::overview_actions_view::OverviewActionsView::NAME.encode_utf16()){
            return unsafe { crate::quickstep::views::overview_actions_view::OverviewActionsView::construct(
                context,Some(attributes),0,self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(crate::qsb::qsb_container_view::QsbContainerView::NAME.encode_utf16()){
            return crate::qsb::qsb_container_view::QsbContainerView::construct(context,Some(attributes)).map(Some);
        }
        if name.iter().copied().eq(crate::pageindicators::page_indicator_dots::PageIndicatorDots::NAME.encode_utf16()){
            return unsafe { crate::pageindicators::page_indicator_dots::PageIndicatorDots::construct(context,Some(attributes),self.self_weak.clone()) }.map(Some);
        }
        if name.iter().copied().eq(LauncherRootView::NAME.encode_utf16()){
            let owner:Rc<dyn StatefulActivity>=self.same_instance()?;
            return unsafe { LauncherRootView::construct(context,Some(attributes),Rc::downgrade(&owner)) }.map(Some);
        }
        if name.iter().copied().eq(ScrimView::NAME.encode_utf16()){
            let owner:Rc<dyn SystemUiControllerOwner>=self.same_instance()?;
            return unsafe { ScrimView::construct(context,Some(attributes),Rc::downgrade(&owner)) }.map(Some);
        }
        Ok(None)
    }
}
