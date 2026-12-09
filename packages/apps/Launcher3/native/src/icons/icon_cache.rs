// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher IconCache, sharing BaseIconCache's monitor, DB and entries.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{base_icon_cache::{BaseIconCache, BaseIconCacheCallbacks, CacheEntry, ComponentKey, EMPTY_CLASS_NAME},
    bitmap_info::BitmapInfo, handler_runnable::HandlerRunnable,
    launcher_activity_caching_logic::LauncherActivityCachingLogic,
    shortcut_caching_logic::ShortcutCachingLogic,
    launcher_icon_provider::LauncherIconProvider, launcher_icons::LauncherIcons};
use crate::{invariant_device_profile::InvariantDeviceProfile,
    model::data::{app_info::AppInfo, item_info_ref::ItemInfoRef},
    pm::user_cache::UserCache, util::instant_app_resolver::InstantAppResolver};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, LauncherActivityInfo, LauncherApps, PackageManager};
use native_handler_runtime::CallbackFailure;
use std::{collections::HashMap, sync::{Arc, Mutex, MutexGuard}};
#[path = "icon_cache_bulk.rs"]
mod bulk;
#[path = "icon_cache_widgets.rs"]
mod widgets;

pub struct IconCache {
    base: BaseIconCache,
    // Original ComponentCachingLogic(context,false) construction obtains its
    // PackageManager even before the activity-logic override resource is read.
    component_package_manager: Option<PackageManager>,
    activity_logic: LauncherActivityCachingLogic,
    // ShortcutCachingLogic has no initialized fields or constructor effects.
    shortcut_logic: ShortcutCachingLogic,
    launcher_apps: LauncherApps,
    user_manager: Arc<UserCache>,
    instant_app_resolver: InstantAppResolver,
    icon_provider: Arc<LauncherIconProvider>,
    widget_category_bitmap_infos: Mutex<HashMap<i32, Arc<BitmapInfo>>>,
    canceled_runnable: Arc<IconLoadRequest>,
    pending_icon_request_count: Mutex<i32>,
}
/// Original HandlerRunnable request stored by BubbleTextView. Clones retain
/// this SAME request and cancellation identity; the row is never copied.
pub type IconLoadRequest=HandlerRunnable<Option<ItemInfoRef>>;
/// Original ItemInfoUpdateReceiver. Its implementation carries inward View
/// metadata; queue publications independently root that exact View/source.
pub trait ItemInfoUpdateReceiver:Send+Sync{
    fn original_source(&self)->Result<native_application_abi::SharedReference,CallbackFailure>;
    fn reapply_item_info(&self,info:&ItemInfoRef)->Result<(),CallbackFailure>;
}
impl IconCache {
    pub fn new(context: InwardApplicationContext, idp: &InvariantDeviceProfile,
        db_file_name: Option<&[u16]>, icon_provider: Arc<LauncherIconProvider>)
        -> Result<Arc<Self>, CallbackFailure> {
        let executors = crate::image::class_fields()?.executors(&context)?;
        let base = BaseIconCache::new(context.clone(), db_file_name.map(<[u16]>::to_vec),
            executors.model.queue(), idp.fields().fill_res_icon_dpi, idp.fields().icon_bitmap_size, true)?;
        let application = context.rooted()?;
        let sdk = Context::from(&application);
        let component_package_manager = sdk.package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let activity_logic = LauncherActivityCachingLogic::new_instance(&context)?;
        let shortcut_logic = ShortcutCachingLogic;
        let launcher_apps = sdk.launcher_apps()?;
        let user_manager = crate::image::class_fields()?.user_cache(&context)?;
        let instant_app_resolver = InstantAppResolver::new_instance(&context)?;
        let widget_category_bitmap_infos = Mutex::new(HashMap::new());
        let canceled_runnable = Arc::new(HandlerRunnable::new(base.worker_handler().clone(), || Ok(None),
            executors.main.clone(), |_| Ok(()), context));
        canceled_runnable.cancel()?;
        Ok(Arc::new(Self { base, component_package_manager, activity_logic, shortcut_logic,
            launcher_apps, user_manager, instant_app_resolver, icon_provider,
            widget_category_bitmap_infos, canceled_runnable,
            pending_icon_request_count: Mutex::new(0) }))
    }
    pub fn base(&self) -> &BaseIconCache { &self.base }

    /// PackageUpdatedTask refreshes the same per-user memory and database rows.
    pub(crate) fn refresh_package(&self, package: &[u16], user: i32)
        -> Result<Vec<LauncherActivityInfo>, CallbackFailure> {
        self.base.assert_worker_thread()?;
        let serial = self.serial_number_for_user(user)?;
        self.base.remove_package_from_memory(package, user);
        let mut pattern = package.to_vec();
        pattern.extend("/%".encode_utf16());
        let profile = serial.to_string().to_utf16_vec();
        let selection = "componentName LIKE ? AND profileId = ?".to_utf16_vec();
        self.base.icon_db().delete(Some(&selection), &[Some(&pattern), Some(&profile)])?;

        let manager = self.base.package_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = match manager.package_info_original(Some(package), 0x2000) {
            Ok(info) => Some(info),
            Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::NameNotFound) => None,
            Err(failure) => return Err(failure),
        };
        let activities = self.launcher_apps.activity_list(Some(package), Some(user))?;
        if let Some(info) = &info {
            for activity in &activities {
                self.base.add_icon_to_db_and_mem_cache(self, activity, &self.activity_logic, info,
                    serial, false)?;
            }
        }
        Ok(activities)
    }
    pub fn get_update_handler(self:&Arc<Self>)
        ->Result<Arc<super::icon_cache_update_handler::IconCacheUpdateHandler>,CallbackFailure>{
        self.base.update_system_state()?;
        super::icon_cache_update_handler::IconCacheUpdateHandler::new(self.clone())
    }
    /// Original ordinary post to mWorkerHandler, not the distinct MODEL
    /// executor Handler and not an async callback. The accepted Message owns
    /// this same cache and full original Application until recycle returns.
    pub fn update_icon_params(self:&Arc<Self>,dpi:i32,pixel_size:i32)->Result<(),CallbackFailure>{
        let application=self.base.application_context().rooted()?;
        let cache=self.clone();
        crate::util::looper_executor::Runnable::new(move||cache.base.update_icon_params_bg(dpi,pixel_size))
            .post_to(self.base.worker_handler(),&application.shared_application_reference())
    }
    pub fn update_icon_in_background(self:&Arc<Self>,caller:Arc<dyn ItemInfoUpdateReceiver>,info:ItemInfoRef)
        ->Result<Arc<IconLoadRequest>,CallbackFailure>{
        // Original release assertUIThread has no active branch in this product.
        // PackageItemInfo is a distinct, still-unpaired widget/category caller,
        // not a fabricated application row or a silently successful fallback.
        if !matches!(&info,ItemInfoRef::App(_)|ItemInfoRef::Workspace(_)){
            let class=match &info{ItemInfoRef::Folder(_)=>"com.android.launcher3.model.data.FolderInfo",
                ItemInfoRef::Widget(_)=>"com.android.launcher3.model.data.LauncherAppWidgetInfo",_=>unreachable!()};
            // The original + / == / ?: precedence prints ONLY the actual
            // class name for a nonnull unsupported argument, not the prefix.
            native_log_output::info_nullable(native_log_output::MAIN,
                Some(&"Launcher.IconCache".to_utf16_vec()),Some(&class.to_utf16_vec()))?;
            return Ok(self.canceled_runnable.clone());
        }
        let executors=crate::image::class_fields()?.executors(self.base.application_context())?;
        if *lock(&self.pending_icon_request_count)<=0{executors.model.set_thread_priority(-2)?;}
        {let mut count=lock(&self.pending_icon_request_count);*count=count.wrapping_add(1);}
        let cache=self.clone();
        let end_cache=self.clone();
        let callback=caller.clone();
        let callback_source=caller.clone();
        let request=Arc::new(HandlerRunnable::with_end_and_callback_source(
            self.base.worker_handler().clone(),move||{
                cache.get_title_and_icon(&info,false)?;
                Ok(Some(info.clone()))
            },executors.main.clone(),move|item:&Option<ItemInfoRef>|{
                callback.reapply_item_info(item.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
            },move||end_cache.on_icon_request_end(),self.base.application_context().clone(),
            move||callback_source.original_source()));
        // The active caller source is held OUTSIDE the request's inward
        // callback fields and through Runtime's actual Message retirement.
        let source=caller.original_source()?;
        crate::utilities::Utilities::post_async_callback(self.base.worker_handler(),request.runnable(),&source)?;
        Ok(request)
    }
    fn on_icon_request_end(&self)->Result<(),CallbackFailure>{
        {let mut count=lock(&self.pending_icon_request_count);*count=count.wrapping_sub(1);}
        if *lock(&self.pending_icon_request_count)<=0{
            crate::image::class_fields()?.executors(self.base.application_context())?
                .model.set_thread_priority(10)?;
        }
        Ok(())
    }
    pub fn default_icon(&self, user: i32) -> Result<Arc<BitmapInfo>, CallbackFailure> {
        self.base.get_default_icon(self, user)
    }
    pub fn is_default_icon(&self, bitmap: &BitmapInfo, user: i32) -> Result<bool, CallbackFailure> {
        self.base.is_default_icon(self, bitmap, user)
    }
    pub fn user_badged_label(&self, label: Option<&[u16]>, user: i32)
        -> Result<Option<Vec<u16>>, CallbackFailure> { self.base.get_user_badged_label(label, user) }
    /// Original overload with an already resolved nullable LauncherActivityInfo.
    /// In particular a null supplied object does not trigger a second resolve.
    pub fn get_title_and_icon_for_workspace_activity(&self,
        workspace: &Arc<Mutex<crate::model::data::workspace_item_info::WorkspaceItemInfo>>,
        activity: Option<&LauncherActivityInfo>, low_res: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.base.monitor().enter();
        let item = ItemInfoRef::Workspace(workspace.clone());
        let component = target_component(&item)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = item.read(|info| info.user);
        let key = ComponentKey { package: component.package_name()?, class: component.class_name()?, user };
        let entry = self.cache_locked(&key, || Ok(activity.cloned()), None, false, low_res)?;
        self.apply_cache_entry(&entry, &item)
    }
    pub fn full_res_icon(&self, activity: &LauncherActivityInfo)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        self.icon_provider.icon(activity, self.base.icon_dpi())
    }
    pub fn get_title_and_icon_for_activity(&self, app: &Arc<Mutex<AppInfo>>,
        activity: &LauncherActivityInfo, low_res: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.base.monitor().enter();
        let component = lock(app).component_name.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = lock(app).icon_info.info.user;
        let key = ComponentKey { package: component.package_name()?, class: component.class_name()?, user };
        let entry = self.cache_locked(&key, || Ok(Some(activity.clone())), None, false, low_res)?;
        self.apply_cache_entry(&entry, &ItemInfoRef::App(app.clone()))
    }
    /// Original updateTitleAndIcon only applies a valid non-default cache hit.
    pub fn update_title_and_icon(&self, app:&Arc<Mutex<AppInfo>>)->Result<(),CallbackFailure>{
        let _monitor=self.base.monitor().enter();
        let component=lock(app).component_name.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user=lock(app).icon_info.info.user;
        let low_res={let bitmap=lock(app).icon_info.bitmap.clone();bitmap.is_low_res()?};
        let key=ComponentKey{package:component.package_name()?,class:component.class_name()?,user};
        let entry=self.cache_locked(&key,||Ok(None),None,false,low_res)?;
        let bitmap=lock(&entry).bitmap.clone();
        if !self.is_default_icon(&bitmap,lock(app).icon_info.info.user)?{
            self.apply_cache_entry(&entry,&ItemInfoRef::App(app.clone()))?;
        }
        Ok(())
    }
    /// Original synchronized getTitleAndIcon(ItemInfoWithIcon,boolean). The
    /// target/Intent belong to this SAME subtype, not a regenerated launch intent.
    pub fn get_title_and_icon(&self, item: &ItemInfoRef, low_res: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.base.monitor().enter();
        let component = target_component(item)?;
        if component.is_none() {
            let user = item.read(|info| info.user);
            let bitmap = self.default_icon(user)?;
            replace_bitmap(item, bitmap);
            item.write(|info| info.title = Some(Vec::new()));
            item.write(|info| info.content_description = Some(Vec::new()));
            return Ok(());
        }
        let intent = match item {
            ItemInfoRef::Workspace(item) => lock(item).intent.clone(),
            ItemInfoRef::App(item) => lock(item).intent.clone(),
            _ => return Err(CallbackFailure::new(UnpairedIconItem)),
        };
        let component = component.expect("same original nonnull target");
        let user = item.read(|info| info.user);
        let key = ComponentKey { package: component.package_name()?, class: component.class_name()?, user };
        let entry = self.cache_locked(&key, || self.launcher_apps
            .resolve_activity(intent.as_ref(), Some(user)), None, true, low_res)?;
        self.apply_cache_entry(&entry, item)
    }
    /// The original cacheLocked transaction; an accepted entry is inserted
    /// BEFORE DB/provider work, and failures preserve that original prefix.
    fn cache_locked(&self, key: &ComponentKey,
        provider: impl Fn() -> Result<Option<LauncherActivityInfo>, CallbackFailure>,
        cursor: Option<&native_database_cursor_client::Cursor>, use_package_icon: bool, low_res: bool)
        -> Result<Arc<Mutex<CacheEntry>>, CallbackFailure> {
        self.base.assert_worker_thread()?;
        let old = self.base.cached_entry(key);
        let needs_entry = match &old {
            None => true,
            Some(entry) => { let bitmap = lock(entry).bitmap.clone(); bitmap.is_low_res()? && !low_res },
        };
        if !needs_entry { return Ok(old.expect("original existing cache entry")); }
        let entry = Arc::new(Mutex::new(CacheEntry::new()?));
        let retired = self.base.put_entry(key.clone(), entry.clone());
        drop(retired);
        let mut object = None;
        let mut provider_fetched = false;
        let updated = match cursor {
            None => self.base.get_entry_from_db_locked(self, key, &entry, low_res)?,
            Some(cursor) => self.base.update_title_and_icon_locked(self, key, &entry, cursor, low_res)
                .map_err(crate::util::sqlite_cache_helper::CacheQueryFailure::into_callback_failure)?,
        };
        if !updated {
            object = provider()?;
            provider_fetched = true;
            self.load_fallback_icon(object.as_ref(), &entry, use_package_icon, true, key)?;
        }
        if lock(&entry).title.as_ref().map_or(true, Vec::is_empty) {
            if object.is_none() && !provider_fetched { object = provider()?; }
            if let Some(object) = object { self.load_fallback_title(&object, &entry, key.user)?; }
        }
        Ok(entry)
    }
    fn load_fallback_icon(&self, activity: Option<&LauncherActivityInfo>, entry: &Arc<Mutex<CacheEntry>>,
        use_package_icon: bool, use_package_title: bool, key: &ComponentKey)
        -> Result<(), CallbackFailure> {
        if let Some(activity) = activity {
            let bitmap = self.activity_logic.load_icon(self.base.application_context(), activity)?;
            replace_entry_bitmap(entry, bitmap);
        } else if use_package_icon {
            let package = self.entry_for_package_locked(&key.package, key.user, false)?;
            let bitmap = lock(&package).bitmap.clone();
            replace_entry_bitmap(entry, bitmap);
            let description = lock(&package).content_description.clone();
            let retired = std::mem::replace(&mut lock(entry).content_description, description);
            drop(retired);
            if use_package_title {
                let title = lock(&package).title.clone();
                let retired = std::mem::replace(&mut lock(entry).title, title);
                drop(retired);
            }
        }
        // CacheEntry.bitmap is nonnull throughout its actual constructors and
        // selected loads. Do not turn LOW_RES_INFO into the unreachable null arm.
        Ok(())
    }
    fn load_fallback_title(&self, activity: &LauncherActivityInfo,
        entry: &Arc<Mutex<CacheEntry>>, user: i32) -> Result<(), CallbackFailure> {
        let title = self.activity_logic.label(activity)?;
        let retired = std::mem::replace(&mut lock(entry).title, title);
        drop(retired);
        let title = lock(entry).title.clone();
        let description = self.base.get_user_badged_label(title.as_deref(), user)?;
        let retired = std::mem::replace(&mut lock(entry).content_description, description);
        drop(retired);
        Ok(())
    }
    fn apply_cache_entry(&self, entry: &Arc<Mutex<CacheEntry>>, item: &ItemInfoRef)
        -> Result<(), CallbackFailure> {
        let title = lock(entry).title.clone();
        let title = crate::utilities::Utilities::trim(title.as_deref())?;
        item.write(|info| info.title = Some(title));
        let description = lock(entry).content_description.clone();
        let retired = item.write(|info| std::mem::replace(&mut info.content_description, description));
        drop(retired);
        let bitmap = lock(entry).bitmap.clone();
        replace_bitmap(item, bitmap);
        Ok(())
    }
    fn entry_for_package_locked(&self, package: &[u16], user: i32, low_res: bool)
        -> Result<Arc<Mutex<CacheEntry>>, CallbackFailure> {
        self.base.assert_worker_thread()?;
        let mut class=package.to_vec();class.extend(EMPTY_CLASS_NAME.encode_utf16());
        let component=native_component_name_sdk::ComponentName::new(Some(package),Some(&class))?;
        let key=ComponentKey{package:component.package_name()?,class:component.class_name()?,user};
        let old=self.base.cached_entry(&key);
        if let Some(entry)=old.as_ref(){let bitmap=lock(entry).bitmap.clone();
            if !bitmap.is_low_res()?||low_res{return Ok(entry.clone());}}
        let entry=Arc::new(Mutex::new(CacheEntry::new()?));
        let mut updated=true;
        if !self.base.get_entry_from_db_locked(self,&key,&entry,low_res)?{
            let body=(||{
                let flags=if native_process_priority_client::my_user_handle()==user{0}else{0x2000};
                let manager=self.base.package_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let package_info=manager.package_info_original(Some(package),flags)?;
                let application=package_info.application_info().ok_or_else(||name_not_found("ApplicationInfo is null"))?;
                let factory=self.icon_factory()?;
                let icon=application.load_icon(Some(manager))?;
                let options=super::base_icon_factory::IconOptions::default().with_user(Some(user))
                    .with_instant_app(self.instant_app_resolver.is_instant_app(&application));
                let bitmap=unsafe{factory.create_badged_icon_bitmap(icon.as_ref(),Some(&options))}?;
                // This original branch is not TWR: a failure above does not
                // close the factory or roll back the already created prefix.
                factory.close();
                let title=application.load_label(Some(manager))?;
                let retired=std::mem::replace(&mut lock(&entry).title,title);drop(retired);
                let title=lock(&entry).title.clone();
                let description=self.base.get_user_badged_label(title.as_deref(),user)?;
                let retired=std::mem::replace(&mut lock(&entry).content_description,description);drop(retired);
                let icon=if low_res{BitmapInfo::low_res_info()?.icon.clone()}else{bitmap.icon.clone()};
                replace_entry_bitmap(&entry,Arc::new(BitmapInfo::new(icon,bitmap.color)?));
                let title=lock(&entry).title.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let values=self.base.new_content_values(self,&bitmap,&title,package,None)?;
                let serial=self.serial_number_for_user(user)?;
                self.base.add_icon_to_db(&values,&component,&package_info,serial,package_info.last_update_time())
            })();
            match body{
                Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                    native_throwable_sdk::CatchMembership::NameNotFound)=>updated=false,
                result=>result?,
            }
        }
        if updated{let retired=self.base.put_entry(key,entry.clone());drop(retired);}
        Ok(entry)
    }
    pub fn close(self:&Arc<Self>) -> Result<(), CallbackFailure> {
        // Original getUpdateHandler refreshes system state, removes this SAME
        // ICON_UPDATE_TOKEN and queries installed PackageInfo BEFORE close.
        self.get_update_handler()?;
        self.base.icon_db().close()
    }
}
impl BaseIconCacheCallbacks for IconCache {
    fn serial_number_for_user(&self, user: i32) -> Result<i64, CallbackFailure> {
        self.user_manager.serial_number_for_user(user)
    }
    fn icon_factory(&self) -> Result<LauncherIcons, CallbackFailure> {
        LauncherIcons::obtain(self.base.application_context())
    }
    fn icon_system_state_for_package(&self,package:&[u16])->Result<Vec<u16>,CallbackFailure>{
        self.icon_provider.base().system_state_for_package(self.base.icon_system_state(),package)
    }
}
fn target_component(item: &ItemInfoRef)
    -> Result<Option<native_component_name_sdk::ComponentName>, CallbackFailure> {
    match item {
        ItemInfoRef::App(item) => Ok(lock(item).component_name.clone()),
        ItemInfoRef::Workspace(item) => {
            // Project the actual fields before the Intent/API virtual call.
            let (info, intent, status) = { let item = lock(item);
                (item.icon_info.info.clone(), item.intent.clone(), item.status) };
            let component = info.target_component(intent.as_ref())?;
            if component.is_none() && (info.item_type == crate::launcher_settings::ITEM_TYPE_SHORTCUT
                || status & (crate::model::data::workspace_item_info::FLAG_SUPPORTS_WEB_UI
                    | crate::model::data::workspace_item_info::FLAG_AUTOINSTALL_ICON
                    | crate::model::data::workspace_item_info::FLAG_RESTORED_ICON) != 0) {
                let package = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_package()?;
                return package.map(|package| native_component_name_sdk::ComponentName::new(Some(&package),
                    Some(&super::base_icon_cache::EMPTY_CLASS_NAME.to_utf16_vec()))).transpose();
            }
            Ok(component)
        },
        _ => Err(CallbackFailure::new(UnpairedIconItem)),
    }
}
fn replace_bitmap(item: &ItemInfoRef, bitmap: Arc<BitmapInfo>) {
    let retired = match item {
        ItemInfoRef::App(item) => std::mem::replace(&mut lock(item).icon_info.bitmap, bitmap),
        ItemInfoRef::Workspace(item) => std::mem::replace(&mut lock(item).icon_info.bitmap, bitmap),
        _ => unreachable!("only original ItemInfoWithIcon allocations enter icon-cache methods"),
    };
    drop(retired);
}
fn replace_entry_bitmap(entry: &Mutex<CacheEntry>, bitmap: Arc<BitmapInfo>) {
    let retired = std::mem::replace(&mut lock(entry).bitmap, bitmap);
    drop(retired);
}
#[derive(Debug)]
struct UnpairedIconItem;
impl std::fmt::Display for UnpairedIconItem {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: non-ItemInfoWithIcon passed to IconCache")
    }
}
impl std::error::Error for UnpairedIconItem {}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn name_not_found(message:&str)->CallbackFailure{
    extern "C"{fn native_package_manager_name_not_found_exception_sdk_new_message(message:*const u16,
        length:usize)->native_throwable_sdk::ConstructorResult;}
    let message=message.to_utf16_vec();
    unsafe{native_throwable_sdk::constructor_failure(native_package_manager_name_not_found_exception_sdk_new_message(
        message.as_ptr(),message.len()))}
}
