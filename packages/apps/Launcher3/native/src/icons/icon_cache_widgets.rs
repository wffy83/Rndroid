// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IconCache metadata-title and BaseIconCache full-resolution icon
//! overloads, sharing its existing monitor/DB/memory map and fallback policy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{IconCache, lock};
use crate::icons::{base_icon_cache::{CacheEntry, ComponentKey}, bitmap_info::BitmapInfo,
    component_with_label_and_icon::ComponentWithLabel};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

impl IconCache {
    pub fn get_title_and_icon_for_app(&self,
        info: &Arc<Mutex<crate::model::data::package_item_info::PackageItemInfo>>, low_res: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.base.monitor().enter();
        let (package, user) = { let info = lock(info); (info.package_name.clone(), info.icon_info.info.user) };
        let entry = self.entry_for_package_locked(&package, user, low_res)?;
        let title = lock(&entry).title.clone();
        let title = crate::utilities::Utilities::trim(title.as_deref())?;
        lock(info).icon_info.info.title = Some(title);
        let description = lock(&entry).content_description.clone();
        let retired = std::mem::replace(&mut lock(info).icon_info.info.content_description, description); drop(retired);
        let bitmap = lock(&entry).bitmap.clone();
        let retired = std::mem::replace(&mut lock(info).icon_info.bitmap, bitmap); drop(retired);
        if lock(info).widget_category == crate::widget::widget_sections::NO_CATEGORY { return Ok(()); }
        let sections = crate::widget::widget_sections::WidgetSections::get(self.base.application_context())?;
        let category = lock(info).widget_category;
        let section = sections.section(category).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = self.base.application_context().rooted()?;
        let context = native_context_sdk::Context::from(&application);
        let title = context.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.text(section.title as u32)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        lock(info).icon_info.info.title = Some(title);
        let title = lock(info).icon_info.info.title.clone();
        let user = lock(info).icon_info.info.user;
        let description = self.base.get_user_badged_label(title.as_deref(), user)?;
        let retired = std::mem::replace(&mut lock(info).icon_info.info.content_description, description); drop(retired);
        let bitmap = lock(&self.widget_category_bitmap_infos).get(&category).cloned();
        if let Some(bitmap) = bitmap {
            let user = lock(info).icon_info.info.user;
            let operation = self.base.get_user_flag_op_locked(self, user)?;
            let bitmap = bitmap.with_flags(&operation);
            let retired = std::mem::replace(&mut lock(info).icon_info.bitmap, bitmap); drop(retired);
            return Ok(());
        }
        let result = (|| {
            let factory = crate::icons::launcher_icons::LauncherIcons::obtain(self.base.application_context())?;
            let result = (|| {
                let drawable = context.drawable(section.drawable as u32)?;
                let options = crate::icons::base_icon_factory::IconOptions::default().with_shrink_non_adaptive(false);
                let bitmap = unsafe { factory.create_badged_icon_bitmap(drawable.as_ref(), Some(&options))? };
                let retired = {
                    let mut icons = lock(&self.widget_category_bitmap_infos);
                    if !icons.contains_key(&category) {
                        icons.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    }
                    icons.insert(category, bitmap.clone())
                };
                drop(retired);
                let user = lock(info).icon_info.info.user;
                let operation = self.base.get_user_flag_op_locked(self, user)?;
                let bitmap = bitmap.with_flags(&operation);
                let retired = std::mem::replace(&mut lock(info).icon_info.bitmap, bitmap); drop(retired);
                Ok(())
            })();
            factory.close();
            result
        })();
        match result {
            Err(original) if native_throwable_sdk::is_exception(&original) => {
                let readout = native_throwable_sdk::failure_throwable(&original).ok_or_else(|| original.clone())?;
                native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                    &"Launcher.IconCache".to_utf16_vec(),
                    &"Error initializing bitmap for icons with widget category".to_utf16_vec(), &readout)
                    .map(|_| ())
            }
            result => result,
        }
    }
    pub fn get_title_no_cache(&self, info: &dyn ComponentWithLabel) -> Result<Vec<u16>, CallbackFailure> {
        let _monitor = self.base.monitor().enter();
        let component = info.component()?;
        let user = info.user()?;
        self.base.assert_worker_thread()?;
        let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let key = ComponentKey { package: component.package_name()?, class: component.class_name()?, user };
        // Original useLowRes=true accepts every existing nonnull cache entry.
        // ComponentCachingLogic(false) does NOT put a newly created entry.
        let entry = match self.base.cached_entry(&key) {
            Some(entry) => entry,
            None => {
                let entry = Arc::new(Mutex::new(CacheEntry::new()?));
                let updated = self.base.get_entry_from_db_locked(self, &key, &entry, true)?;
                if !updated {
                    let bitmap = BitmapInfo::low_res_info()?;
                    let retired = std::mem::replace(&mut lock(&entry).bitmap, bitmap);
                    drop(retired);
                }
                if lock(&entry).title.as_ref().map_or(true, Vec::is_empty) {
                    let title = info.label(self.component_package_manager.as_ref())?;
                    let retired = std::mem::replace(&mut lock(&entry).title, title);
                    drop(retired);
                    let title = lock(&entry).title.clone();
                    let description = self.base.get_user_badged_label(title.as_deref(), user)?;
                    let retired = std::mem::replace(&mut lock(&entry).content_description, description);
                    drop(retired);
                }
                entry
            }
        };
        let title = lock(&entry).title.clone();
        crate::utilities::Utilities::trim(title.as_deref())
    }
    pub fn full_res_icon_for_package(&self, package: &[u16], icon_id: i32)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let result = (|| {
            let manager = self.base.package_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // These callers use the actual manifest-defined provider package,
            // whose PackageParser grammar cannot contain unpaired surrogates.
            // No lossy conversion or surrogate-normalized lookup is performed.
            let package = String::from_utf16(package).expect("original parsed provider package");
            let resources = manager.resources_for_application(&package)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            if icon_id != 0 {
                match resources.drawable_for_density(icon_id as u32, self.base.icon_dpi(), None) {
                    Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                        native_throwable_sdk::CatchMembership::ResourcesNotFound) => {},
                    result => return result,
                }
            }
            Self::full_res_default_icon(self.base.icon_dpi())
        })();
        match result {
            Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::NameNotFound) =>
                    Self::full_res_default_icon(self.base.icon_dpi()),
            result => result,
        }
    }
    fn full_res_default_icon(density: i32)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        native_system_resources_client::Resources::system().drawable_for_density(
            crate::r::framework::SYM_DEF_APP_ICON, density, None)
    }
}
