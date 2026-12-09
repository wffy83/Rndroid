// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WorkProfileManager's cold fields and work-list policy. Its matcher
//! evaluates real AppInfo user identity; work tabs are not forced absent.
use super::{adapter_item::{AdapterItem, AdapterItems, VIEW_TYPE_WORK_DISABLED_CARD},
    alphabetical_apps_list::WorkItems};
use native_context_sdk::UserManager;
use native_handler_runtime::CallbackFailure;
use super::launcher_all_apps_container_view::LauncherAllAppsContainerView;
use native_view_client::ViewWeak;
use std::{cell::{Cell,RefCell}, rc::Rc, sync::Arc};
pub struct WorkProfileManager {
    _user_manager: Option<UserManager>, all_apps: ViewWeak<LauncherAllAppsContainerView>,
    _stats: Arc<crate::logging::stats_log_manager::StatsLogManager>, state: Cell<i32>,
    work_mode_switch:RefCell<Option<ViewWeak>>,
    personal_user:i32,
}
impl WorkProfileManager {
    pub fn new(user_manager: Option<UserManager>, all_apps: ViewWeak<LauncherAllAppsContainerView>,
        stats: Arc<crate::logging::stats_log_manager::StatsLogManager>,personal_user:i32) -> Rc<Self> {
        Rc::new(Self { _user_manager: user_manager, all_apps, _stats: stats, state: Cell::new(0),work_mode_switch:RefCell::new(None),personal_user })
    }
    pub fn matches(&self, app: &Arc<std::sync::Mutex<crate::model::data::app_info::AppInfo>>) -> bool {
        app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user != self.personal_user
    }
    pub fn has_work_mode_switch(&self) -> bool { self.work_mode_switch.borrow().is_some() }
    pub fn detach_work_mode_switch(&self) -> Result<(), CallbackFailure> {
        if self.has_work_mode_switch() { return Err(crate::boundary("positive WorkModeSwitch detach outside cold no-work selection")); }
        Ok(())
    }
    pub fn reset(&self) -> Result<(), CallbackFailure> {
        Err(crate::boundary("actual work-profile list selected WorkProfileManager.reset; its positive UI is not paired"))
    }
    pub fn on_active_page_changed(&self, _page: i32) -> Result<(), CallbackFailure> {
        if self.has_work_mode_switch() { return Err(crate::boundary("positive work mode FAB visibility animation")); } Ok(())
    }
}
impl WorkItems for WorkProfileManager {
    fn should_show_work_apps(&self) -> bool { self.state.get() != 2 }
    fn add_work_items(&self, items: &AdapterItems) -> Result<i32, CallbackFailure> {
        if self.state.get() == 2 { items.borrow_mut().push(AdapterItem::new(VIEW_TYPE_WORK_DISABLED_CARD)); }
        else if self.state.get() == 1 { let _same_context = &self.all_apps;
            return Err(crate::boundary("positive work education preference/card path not selected in cold initial state")); }
        Ok(items.borrow().len() as i32)
    }
}
