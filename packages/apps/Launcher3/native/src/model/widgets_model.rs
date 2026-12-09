// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WidgetsModel metadata discovery/grouping. This is not a widget
//! host, RemoteViews renderer or a replacement Package/AppWidget authority.
use super::{bg_data_model::PackageUserKey, data::package_item_info::PackageItemInfo, widget_item::WidgetItem};
use crate::{app_filter::AppFilter, compat::alphabetic_index_compat::AlphabeticIndexCompat,
    icons::component_with_label_and_icon::ComponentWithLabelAndIcon, launcher_app_state::LauncherAppState,
    pm::shortcut_config_activity_info::ShortcutConfigActivityInfo,
    widget::{model::widgets_list_base_entry::WidgetsListBaseEntry, widget_manager_helper::WidgetManagerHelper,
        widget_sections::{WidgetSections, NO_CATEGORY}}};
use native_application_client::InwardApplicationContext;
use native_application_abi::{Reference, SharedReference};
use native_hash_map_sdk::{ObjectKey, ResidentHashMap};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ffi::c_void,sync::{Arc, Mutex, MutexGuard}};

#[derive(Clone)]
struct PackageKey {
    package: Vec<u16>, category: i32, user: i32,
    // SAME original PackageUserKey user, not a second UserHandle.of lookup.
    original_user: super::data::item_info::ItemUser,
}
impl PackageKey {
    fn new(package:Vec<u16>,category:i32,user:&super::data::item_info::ItemUser)->Self {
        Self{package,category,user:user.identifier(),original_user:user.clone()}
    }
}
impl PartialEq for PackageKey {
    fn eq(&self,other:&Self)->bool {
        self.package==other.package&&self.category==other.category&&self.user==other.user
    }
}
impl Eq for PackageKey {}
type ItemList = Arc<Mutex<Vec<Arc<WidgetItem>>>>;
type Group = (Arc<Mutex<PackageItemInfo>>, ItemList);
/// Same original returned ArrayList allocation carried to MAIN/Popup fields.
pub type WidgetsList=Arc<Vec<Arc<WidgetsListBaseEntry>>>;
// Original WidgetsModel.GO_DISABLE_WIDGETS in this product source, not a runtime flag.
pub const GO_DISABLE_WIDGETS:bool=false;
pub struct WidgetsModel { monitor: Monitor, widgets: ResidentHashMap }
impl WidgetsModel {
    pub fn new() -> Result<Self,CallbackFailure> {
        Ok(Self { monitor: Monitor::new(), widgets: ResidentHashMap::new()? })
    }
    pub fn update(&self, app: &Arc<LauncherAppState>, package: Option<&PackageUserKey>)
        -> Result<Vec<ComponentWithLabelAndIcon>, CallbackFailure> {
        // Original assertWorkerThread is the release studio-disabled Launcher
        // Preconditions helper here, unlike BaseIconCache's private assertion.
        let context = app.application_context();
        let application = context.rooted()?;
        let mut items = Vec::new();
        let mut updated = Vec::new();
        let result = (|| {
            let idp = app.invariant_device_profile();
            let manager = Context::from(&application).package_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let helper = WidgetManagerHelper::new(context)?;
            for provider in helper.get_all_providers(package)? {
                let provider = provider.launcher_info(context)?;
                items.push(WidgetItem::from_widget(provider.clone(), &idp, &app.icon_cache(), context)?);
                updated.push(ComponentWithLabelAndIcon::Widget(provider));
            }
            for activity in ShortcutConfigActivityInfo::query_list(context, package)? {
                items.push(WidgetItem::from_shortcut(activity.clone(), &app.icon_cache(), manager.as_ref())?);
                updated.push(ComponentWithLabelAndIcon::Shortcut(activity));
            }
            self.set_widgets_and_shortcuts(items, app, package)
        })();
        match result {
            Err(original) if native_throwable_sdk::is_exception(&original) => {
                if !crate::config::feature_flags::IS_STUDIO_BUILD
                    && crate::utilities::Utilities::is_binder_size_error(&original)? { Ok(updated) }
                else { Err(original) }
            }
            Err(original) => Err(original),
            Ok(()) => Ok(updated),
        }
    }
    fn set_widgets_and_shortcuts(&self, raw: Vec<Arc<WidgetItem>>, app: &Arc<LauncherAppState>,
        package: Option<&PackageUserKey>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let mut cache = PackageItemInfoCache::new();

        match package {
            None => self.widgets.clear_objects()?,
            Some(package) => {
                let users = crate::image::class_fields()?.user_cache(app.application_context())?;
                let mut original_user = None;
                for user in users.user_profile_objects()? {
                    if user.identifier()? == package.user {
                        original_user = Some(super::data::item_info::ItemUser::new(user)?);
                        break;
                    }
                }
                let user = original_user.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let key = PackageKey::new(package.package_name.clone(), NO_CATEGORY, &user);
                let info = cache.get_or_create(key)?;
                drop(self.widgets.remove_object(Some(&info_key(&info)))?);
            }
        }
        // Original stream constructs WidgetValidityCheck AFTER clearing, even
        // when the raw stream is empty. Failure preserves that cleared prefix.
        let _idp = app.invariant_device_profile();
        let filter = AppFilter::new(app.application_context())?;
        let grouped=ResidentHashMap::new()?;
        for item in raw {
            if let Some(info) = &item.widget_info {
                if info.widget_features()? & 2 != 0 || !info.is_min_size_fulfilled() { continue; }
            }
            if !filter.should_show_app(Some(&item.key.component_name))? { continue; }
            let sections = WidgetSections::get(app.application_context())?;
            let categories = sections.categories(&item.key.component_name)?;
            let categories = categories.filter(|categories| !lock(categories).is_empty());
            let keys = match categories {
                None => vec![PackageKey::new(item.key.component_name.package_name()?,
                    NO_CATEGORY,&item.original_user)],
                Some(categories) => {
                    let mut keys = Vec::new();
                    let values=lock(&categories).values().to_vec();
                    for category in values {
                        keys.push(PackageKey::new(if category == NO_CATEGORY {
                            item.key.component_name.package_name()? } else { Vec::new() },
                            category,&item.original_user));
                    }
                    keys
                }
            };
            for key in keys {
                let info = cache.get_or_create(key)?;
                // Original groupingBy computeIfAbsent uses PackageItemInfo's
                // ACTUAL key, not PackageUserKey's differently ordered hash.
                let key=info_key(&info);
                // The original PackageItemInfo key and list both retain
                // synchronized Arc allocations.
                let list = unsafe {
                    grouped.compute_if_absent_object(Some(&key), || {
                        let list = Arc::new(Mutex::new(Vec::new()));
                        Ok(Some(list_reference(&list)))
                    })
                }?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let list_object=list_from_reference(list.as_reference())?;
                lock(&list_object).push(item.clone());
            }
        }
        // Same Core HashMap.putMapEntries, including pre-sizing before the
        // source table/bin iteration; list values keep stream encounter order.
        self.widgets.put_all_objects(&grouped)?;
        let icons = app.icon_cache();
        // The actual temporary ArrayMap's signed-hash/collision order matters
        // for resource/DB failures, and is retained by PackageItemInfoCache.
        for info in cache.map.values() {
            icons.get_title_and_icon_for_app(info,true)?;
        }
        Ok(())
    }
    pub fn get_widgets_list_for_picker(&self, context: &InwardApplicationContext)
        -> Result<WidgetsList, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let mut result = Vec::new();
        // Original construction is unconditional, including an empty map.
        let application = context.rooted()?;
        let resources = Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let index = AlphabeticIndexCompat::new(&resources.configuration()?.locales()?)?;
        let entries=group_entries(&self.widgets)?;
        for (package, widgets) in entries {
            let title = lock(&package).icon_info.info.title.clone();
            let section = match title { None => Vec::new(), Some(title) => index.compute_section_name(&title)? };
            let header_items = lock(&widgets).clone();
            result.push(WidgetsListBaseEntry::header(package.clone(), section.clone(), header_items)?);
            let content_items = lock(&widgets).clone();
            result.push(WidgetsListBaseEntry::content(package, section, content_items)?);
        }
        Ok(Arc::new(result))
    }
    pub fn on_package_icons_updated(&self, packages: &crate::icons::icon_cache_update_handler::UpdatedPackages,
        user: i32, app: &Arc<LauncherAppState>) -> Result<(), CallbackFailure> {
        // Original MODEL-only method is not synchronized. The map itself is
        // not structurally changed here; retain its SAME list allocations
        // across label/resource calls, not a deep copy of widget metadata.
        let entries=group_entries(&self.widgets)?;
        for (package, list) in entries {
            let package = lock(&package).package_name.clone();
            if !lock(packages).contains(&package) { continue; }
            let count = lock(&list).len();
            for index in 0..count {
                let item = lock(&list)[index].clone();
                if item.key.user != user { continue; }
                let next = match &item.activity_info {
                    Some(activity) => {
                        let application = app.application_context().rooted()?;
                        let manager = Context::from(&application).package_manager()
                            .map_err(native_context_sdk::Error::into_callback_failure)?;
                        WidgetItem::from_shortcut(activity.clone(), &app.icon_cache(), manager.as_ref())?
                    }
                    None => WidgetItem::from_widget(item.widget_info.clone()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?, &app.invariant_device_profile(),
                        &app.icon_cache(), app.application_context())?,
                };
                let retired = std::mem::replace(&mut lock(&list)[index], next);
                drop(retired);
            }
        }
        Ok(())
    }
}

/// Original APP-library androidx.collection.ArrayMap, not android.util.ArrayMap.
/// Final scalar/String keys and SAME PackageItemInfo rows stay in that library.
struct PackageItemInfoCache{
    map:native_androidx_collection::ArrayMap<PackageKey,Arc<Mutex<PackageItemInfo>>>,
}
impl PackageItemInfoCache {
    fn new()->Self{Self{map:native_androidx_collection::ArrayMap::new()}}
    fn get_or_create(&mut self, key: PackageKey) -> Result<Arc<Mutex<PackageItemInfo>>, CallbackFailure> {
        if let Some(value)=self.map.get(&key){return Ok(value.clone());}
        let info = Arc::new(Mutex::new(PackageItemInfo::new(key.package.clone(), key.category, key.original_user.object())?));
        // Original redundant assignment occurs before ArrayMap.put too.
        let retired=lock(&info).icon_info.info.set_user(key.original_user.clone());
        drop(retired);
        self.map.put(key,info.clone()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        Ok(info)
    }
}
impl native_androidx_collection::Key for PackageKey{
    fn hash_code(&self)->i32{key_hash(self)}
}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn retain_info(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<Mutex<PackageItemInfo>>()) };}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn release_info(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<Mutex<PackageItemInfo>>()) });}
fn package_info_from_reference(value:&Reference)->Result<Arc<Mutex<PackageItemInfo>>,CallbackFailure>{
    if !value.has_class(INFO_REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "original PackageItemInfo HashMap key has another issuer")));}
    unsafe{Arc::increment_strong_count(value.as_ptr().cast::<Mutex<PackageItemInfo>>());
        Ok(Arc::from_raw(value.as_ptr().cast::<Mutex<PackageItemInfo>>()))}
}
fn info_values(info:&Arc<Mutex<PackageItemInfo>>)->(Vec<u16>,i32,i32){
    let info=lock(info);(info.package_name.clone(),info.icon_info.info.user,info.widget_category)
}
fn info_key(info:&Arc<Mutex<PackageItemInfo>>)->ObjectKey{
    let(package,user,category)=info_values(info);
    let package_hash=package.iter().fold(0i32,|h,u|h.wrapping_mul(31).wrapping_add(i32::from(*u)));
    // Original PackageItemInfo Objects.hash(packageName,user,widgetCategory).
    let hash=1i32.wrapping_mul(31).wrapping_add(package_hash).wrapping_mul(31)
        .wrapping_add(user).wrapping_mul(31).wrapping_add(category);
    ObjectKey{object:unsafe { Reference::from_class_parts(Arc::into_raw(info.clone()).cast(),retain_info,release_info, INFO_REFERENCE_CLASS.identity()) },
        hash,equals:equals_info}
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals_info(data:*const c_void,other:*const Reference,output:*mut bool)->*mut c_void{
    let result=(||{
        let Some(other)=(unsafe { other.as_ref() }) else{return Ok(false);};
        if !other.has_class(INFO_REFERENCE_CLASS.identity()){
            return Ok(false);
        }
        if data==other.as_ptr(){return Ok(true);}
        unsafe { Arc::increment_strong_count(data.cast::<Mutex<PackageItemInfo>>()) };
        let first=unsafe { Arc::from_raw(data.cast::<Mutex<PackageItemInfo>>()) };
        let second=package_info_from_reference(other)?;
        Ok(info_values(&first)==info_values(&second))
    })();
    match result{Ok(value)=>{unsafe { output.write(value) };std::ptr::null_mut()},
        Err(original)=>CallbackFailure::into_owned_handle(original)}
}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn retain_list(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<Mutex<Vec<Arc<WidgetItem>>>>()) };}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn release_list(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<Mutex<Vec<Arc<WidgetItem>>>>()) });}
fn list_reference(list: &ItemList) -> SharedReference {
    unsafe {
        SharedReference::from_owned(Reference::from_class_parts(
            Arc::into_raw(list.clone()).cast(), retain_list, release_list, LIST_REFERENCE_CLASS.identity()))
    }
}
fn list_from_reference(value:&Reference)->Result<ItemList,CallbackFailure>{
    if !value.has_class(LIST_REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "original WidgetsModel list has another declaring issuer")));}
    unsafe{Arc::increment_strong_count(value.as_ptr().cast::<Mutex<Vec<Arc<WidgetItem>>>>());
        Ok(Arc::from_raw(value.as_ptr().cast::<Mutex<Vec<Arc<WidgetItem>>>>()))}
}
fn group_entries(map:&ResidentHashMap)->Result<Vec<Group>,CallbackFailure>{
    // Original getter is under WidgetsModel's monitor; icon-update entry
    // traversal is MODEL-only without structural modifications, as in Java.
    unsafe{map.object_entries_serialized()?}.into_iter().map(|(key,value)|{
        let key=key.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok((package_info_from_reference(key.as_reference())?,list_from_reference(value.as_reference())?))
    }).collect()
}
fn key_hash(key: &PackageKey) -> i32 {
    let package = key.package.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)));
    // Original PackageUserKey Objects.hash(packageName,widgetCategory,user).
    1i32.wrapping_mul(31).wrapping_add(package).wrapping_mul(31).wrapping_add(key.category)
        .wrapping_mul(31).wrapping_add(key.user)
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

static INFO_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static LIST_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
