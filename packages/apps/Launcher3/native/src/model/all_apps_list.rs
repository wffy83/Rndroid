// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AllAppsList values and initial locale-sensitive section index.
use crate::{app_filter::AppFilter, compat::alphabetic_index_compat::AlphabeticIndexCompat,
    icons::icon_cache::IconCache, model::data::app_info::AppInfo};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub const DEFAULT_APPLICATIONS_NUMBER: usize = 42;
pub struct AllAppsList {
    data: Vec<Arc<Mutex<AppInfo>>>,
    modification_count: u64,
    icon_cache: Arc<IconCache>,
    app_filter: Arc<AppFilter>,
    data_changed: bool,
    index: Arc<AlphabeticIndexCompat>,
    flags: i32,
}
impl AllAppsList {
    pub fn new(icon_cache: Arc<IconCache>, app_filter: AppFilter) -> Result<Self, CallbackFailure> {
        let mut data = Vec::new();
        data.try_reserve_exact(DEFAULT_APPLICATIONS_NUMBER)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let locales = native_locale_list_client::LocaleList::default_list(false)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let index = Arc::new(AlphabeticIndexCompat::new(&locales)?);
        Ok(Self { data, modification_count: 0, icon_cache,
            app_filter: Arc::new(app_filter), data_changed: false, index, flags: 0 })
    }
    pub fn get_and_reset_change_flag(&mut self) -> bool {
        let result = self.data_changed;
        self.data_changed = false;
        result
    }
    pub fn has_shortcut_host_permission(&self) -> bool { self.flags & 1 != 0 }
    pub fn set_flags(&mut self, mask: i32, enabled: bool) {
        if enabled { self.flags |= mask; } else { self.flags &= !mask; }
        self.data_changed = true;
    }
    pub fn flags(&self) -> i32 { self.flags }
    pub fn clear(list: &Arc<Mutex<Self>>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.modification_count = fields.modification_count.wrapping_add(1);
            std::mem::take(&mut fields.data)
        };
        drop(retired);
        list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data_changed = false;
        // LocaleList/ICU construction can fail AFTER the original clear prefix.
        // Keep the old index until the replacement constructor has succeeded.
        let locales = native_locale_list_client::LocaleList::default_list(false)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let next = Arc::new(AlphabeticIndexCompat::new(&locales)?);
        let retired = std::mem::replace(&mut list.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).index, next);
        drop(retired);
        Ok(())
    }
    /// Original add(info, activityInfo, loadIcon), on MODEL. No list storage
    /// borrow crosses resource/Drawable/ICU calls or final app-code release.
    pub fn add(list: &Arc<Mutex<Self>>, app: Arc<Mutex<AppInfo>>,
        activity: &native_context_sdk::LauncherActivityInfo, load_icon: bool)
        -> Result<(), CallbackFailure> {
        let filter = {
            let fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.app_filter.clone()
        };
        let (component, user) = {
            let app = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (app.component_name.clone(), app.icon_info.info.user)
        };
        if !filter.should_show_app(component.as_ref())? { return Ok(()); }
        if Self::find_app_info(list, component.as_ref(), user)?.is_some() { return Ok(()); }
        if load_icon {
            let cache = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_cache.clone();
            cache.get_title_and_icon_for_activity(&app, activity, false)?;
            let index = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).index.clone();
            let title = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .icon_info.info.title.clone();
            let section = index.compute_section_name(title.as_deref().unwrap_or(&[]))?;
            app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).section_name = section;
        } else {
            app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title = Some(Vec::new());
        }
        let mut fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.data.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        fields.data.push(app);
        fields.modification_count = fields.modification_count.wrapping_add(1);
        fields.data_changed = true;
        Ok(())
    }
    pub fn find_app_info(list: &Arc<Mutex<Self>>,
        component: Option<&native_component_name_sdk::ComponentName>, user: i32)
        -> Result<Option<Arc<Mutex<AppInfo>>>, CallbackFailure> {
        Self::visit_data(list, |app| {
            let candidate = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).component_name.clone();
            let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if component.equals(candidate.as_ref())? {
                let candidate_user = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user;
                if user == candidate_user { return Ok(Some(app)); }
            }
            Ok(None)
        })
    }

    /// Reconciles the existing AllAppsList entries for one updated package and user.
    pub(crate) fn update_package(list: &Arc<Mutex<Self>>, package: &[u16], user: i32,
        activities: &[native_context_sdk::LauncherActivityInfo], quiet: bool) -> Result<(), CallbackFailure> {
        let (count, cache) = {
            let fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.data.len(), fields.icon_cache.clone())
        };
        let mut current = std::collections::BTreeMap::new();
        for activity in activities {
            current.insert(activity.component_name().class_name()?, activity);
        }
        let mut changed = false;
        for index in (0..count).rev() {
            let app = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .data.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let component = {
                let app = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if app.icon_info.info.user != user { continue; }
                app.component_name.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            };
            if component.package_name()? != package { continue; }
            if let Some(activity) = current.remove(&component.class_name()?) {
                cache.get_title_and_icon_for_activity(&app, activity, false)?;
                Self::update_section_name(list, &app)?;
            } else {
                let retired = {
                    let mut fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if index >= fields.data.len() {
                        return Err(native_throwable_sdk::index_out_of_bounds_failure());
                    }
                    fields.modification_count = fields.modification_count.wrapping_add(1);
                    fields.data.remove(index)
                };
                drop(retired);
            }
            changed = true;
        }
        if changed {
            list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data_changed = true;
        }
        let user = native_user_handle_sdk::UserHandle::of(user)?;
        for activity in activities {
            if current.remove(&activity.component_name().class_name()?).is_some() {
                let app = AppInfo::from_activity(activity, &user, quiet)?;
                Self::add(list, Arc::new(Mutex::new(app)), activity, true)?;
            }
        }
        Ok(())
    }
    pub fn update_icons_and_labels(list: &Arc<Mutex<Self>>,
        packages: &crate::icons::icon_cache_update_handler::UpdatedPackages, user: i32) -> Result<(), CallbackFailure> {
        Self::visit_data::<()>(list, |info| {
            if info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user != user { return Ok(None); }
            let component = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).component_name.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let package = component.package_name()?;
            if !packages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&package) { return Ok(None); }
            let cache = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_cache.clone();
            cache.update_title_and_icon(&info)?;
            Self::update_section_name(list, &info)?;
            list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).data_changed = true;
            Ok(None)
        }).map(|_| ())
    }

    fn visit_data<R>(list: &Arc<Mutex<Self>>,
        mut visit: impl FnMut(Arc<Mutex<AppInfo>>) -> Result<Option<R>, CallbackFailure>)
        -> Result<Option<R>, CallbackFailure> {
        let modification = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).modification_count;
        let mut cursor = 0;
        loop {
            let row = {
                let fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if cursor == fields.data.len() { return Ok(None); }
                (fields.modification_count == modification)
                    .then(|| fields.data.get(cursor).cloned()).flatten()
            }.ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
            if let Some(result) = visit(row)? { return Ok(Some(result)); }
            cursor += 1;
        }
    }
    pub fn update_section_name(list:&Arc<Mutex<Self>>, app: &Arc<Mutex<AppInfo>>) -> Result<(), CallbackFailure> {
        let index=list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).index.clone();
        let title = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .icon_info.info.title.clone();
        let section = index.compute_section_name(title.as_deref().unwrap_or(&[]))?;
        app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).section_name = section;
        Ok(())
    }
    pub fn copy_data(list: &Arc<Mutex<Self>>) -> Result<Vec<Arc<Mutex<AppInfo>>>, CallbackFailure> {
        let rows = {
            let fields = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut rows = Vec::new();
            rows.try_reserve_exact(fields.data.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            rows.extend(fields.data.iter().cloned());
            rows
        };
        Self::sort_data_copy(rows)
    }
    /// Comparator/Throwable creation outside any native storage borrow taken
    /// by a caller around the original MODEL-thread-only list.
    pub fn sort_data_copy(mut result:Vec<Arc<Mutex<AppInfo>>>)
        ->Result<Vec<Arc<Mutex<AppInfo>>>,CallbackFailure>{
        let mut order=Vec::new();
        order.try_reserve_exact(result.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        order.extend(0..result.len());
        struct Buffer<'a>(&'a mut Vec<Arc<Mutex<AppInfo>>>);
        impl native_arrays_client::SortBuffer for Buffer<'_>{
          fn compare(&mut self,left:usize,right:usize)->Result<i32,CallbackFailure>{
            let read=|item:&Arc<Mutex<AppInfo>>|{
                let item=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (item.icon_info.info.user,item.component_name.clone())
            };
            let (user_left,component_left)=read(&self.0[left]);
            let (user_right,component_right)=read(&self.0[right]);
            let difference=user_left.wrapping_sub(user_right);
            if difference!=0{return Ok(difference);}
            let left=component_left.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let right=component_right.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            left.compare_to(Some(&right))
          }
          fn exchange(&mut self,left:usize,right:usize){self.0.swap(left,right);}
        }
        native_arrays_client::sort_buffer(&mut order,&mut Buffer(&mut result))?;Ok(result)
    }
}
