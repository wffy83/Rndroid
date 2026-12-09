// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppInfoComparator, retaining the same UserCache singleton and the
//! original per-comparison getter order. No row lock spans an Android API call.
use crate::{model::data::app_info::AppInfo, pm::user_cache::UserCache,
    util::label_comparator::LabelComparator};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub struct AppInfoComparator { users: Arc<UserCache>, my_user: i32, labels: LabelComparator }
impl AppInfoComparator {
    pub fn new(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let users = crate::image::class_fields()?.user_cache(context)?;
        let my_user = native_process_priority_client::my_user_handle();
        let labels = LabelComparator::new()?;
        Ok(Self { users, my_user, labels })
    }
    pub fn compare(&self, left: &Arc<Mutex<AppInfo>>, right: &Arc<Mutex<AppInfo>>)
        -> Result<i32, CallbackFailure> {
        let title = |row: &Arc<Mutex<AppInfo>>| row.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).icon_info.info.title.clone().unwrap_or_default();
        let left_title = title(left);
        let right_title = title(right);
        let result = self.labels.compare(&left_title, &right_title)?;
        if result != 0 { return Ok(result); }
        let component = |row: &Arc<Mutex<AppInfo>>| row.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).component_name.clone();
        let left_component = component(left);
        let right_component = component(right);
        let result = left_component.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .compare_to(right_component.as_ref())?;
        if result != 0 { return Ok(result); }
        let user = |row: &Arc<Mutex<AppInfo>>| row.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).icon_info.info.user;
        if self.my_user == user(left) { return Ok(-1); }
        let left_serial = self.users.serial_number_for_user(user(left))?;
        let right_serial = self.users.serial_number_for_user(user(right))?;
        Ok(match left_serial.cmp(&right_serial) {
            std::cmp::Ordering::Less => -1, std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        })
    }
}
