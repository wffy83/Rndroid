// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskIconCache cold cache and DisplayController listener. The live
//! mTaskVisualsChangeListener field is shared by every original published
//! entry, including entries made before RecentsModel assigns that field.
use super::{recents_executor::RecentsExecutor,recents_model::RecentsModel,util::task_key_lru_cache::TaskKeyLruCache};
use crate::{icons::{icon_provider::IconProvider,base_icon_factory::{BaseIconFactory,FactoryClass,IconOptions},
        bitmap_info::BitmapInfo},
    util::{display_controller::{DisplayInfoChangeListener,Info,CHANGE_DENSITY},looper_executor::{LooperExecutor,Runnable}}};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ActivityInfo,Context,PackageManager};
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_task_organizer_sdk::TaskInfo;
use std::{ops::Deref,
    sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}}};
use super::util::task_key_lru_cache::{CacheKey, TaskLoad};
type Result<T>=std::result::Result<T,CallbackFailure>;
type IconCallback = Arc<dyn Fn(&TaskIconData, &native_view_client::ViewOwner<'_>) -> Result<bool> + Send + Sync>;

pub(crate) struct TaskIconData {
    pub(crate) bitmap: Arc<BitmapInfo>,
    pub(crate) description: Vec<u16>,
}

pub(crate) struct IconRequest {
    task: Arc<TaskLoad>,
    cancelled: Arc<AtomicBool>,
}

impl IconRequest {
    pub(crate) fn is_pending(&self) -> bool {
        self.task.is_current() && !self.cancelled.load(Ordering::Acquire)
    }
}

impl Drop for IconRequest {
    fn drop(&mut self) { self.cancelled.store(true, Ordering::Release); }
}

struct DefaultIcons {
    base: Option<Arc<BitmapInfo>>,
    users: std::collections::HashMap<i32, Arc<BitmapInfo>>,
}
/// The one mutable original field. Its value is NOT copied into a registration
/// snapshot. As in the original QMD field-root direction, publication owns this
/// field and the enclosing object's inward member only borrows its binding.
struct VisualsField{value:Mutex<Option<Arc<RecentsModel>>>}
pub struct TaskIconCache{
    context:InwardApplicationContext,executor:Arc<RecentsExecutor>,
    main: LooperExecutor,
    accessibility:Option<native_accessibility_manager_client::AccessibilityManager>,
    provider:Arc<IconProvider>,cache:TaskKeyLruCache<TaskIconData>,
    default_icons: Mutex<DefaultIcons>,
    factory:Mutex<Option<Arc<BaseIconFactory>>>,visuals:Weak<VisualsField>,
}
/// An escaping original cache reference retains its actual mutable listener
/// field as well as the cache. Model's inward field stores only cache, avoiding
/// an Arc self-cycle without weakening the Android strong field.
#[derive(Clone)]
pub struct TaskIconCacheReference{cache:Arc<TaskIconCache>,visuals:Arc<VisualsField>}
impl Deref for TaskIconCacheReference{type Target=TaskIconCache;fn deref(&self)->&TaskIconCache{&self.cache}}
impl TaskIconCacheReference{
    pub(super) fn inward(&self)->Arc<TaskIconCache>{self.cache.clone()}
    pub fn register_task_visuals_change_listener(&self,listener:Option<Arc<RecentsModel>>){
        let old=std::mem::replace(&mut*self.visuals.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner),listener);drop(old);
    }

    /// Cancels delivery when the card drops its request on unbind or reuse.
    pub(crate) fn load(&self, task: &TaskInfo, apply: IconCallback) -> Result<IconRequest> {
        crate::util::preconditions::assert_ui_thread()?;
        let loading = self.cache.cache.begin_load(CacheKey::from_task(task), task.base_intent_package());
        let cancelled = Arc::new(AtomicBool::new(false));
        let request = IconRequest { task: loading.clone(), cancelled: cancelled.clone() };
        let cache = self.clone();
        let task = task.clone();
        let source = self.context.rooted()?.shared_application_reference();
        self.executor.execute(Box::new(move || {
            if !loading.is_current() || cancelled.load(Ordering::Acquire) { return Ok(()); }
            let icon = cache.get_task_icon(&task, &loading, &cancelled);
            if !loading.is_current() || cancelled.load(Ordering::Acquire) { return Ok(()); }
            let loading = loading.clone();
            let cancelled = cancelled.clone();
            let apply = apply.clone();
            let task_id = task.task_id();
            let publication = cache.clone();
            cache.main.execute(Runnable::new(move || {
                if !loading.is_current() || cancelled.load(Ordering::Acquire) { return Ok(()); }
                let Some(icon) = icon.as_ref().map_err(Clone::clone)? else { return Ok(()); };
                let owner = native_view_client::ViewOwner::on_handler(publication.main.handler())?;
                if apply(icon, &owner)? { publication.dispatch_icon_update(task_id)?; }
                Ok(())
            }), &source)
        }))?;
        Ok(request)
    }
}
impl TaskIconCache{
    pub fn new_reference(context:&InwardApplicationContext,executor:Arc<RecentsExecutor>,provider:Arc<IconProvider>)->Result<TaskIconCacheReference>{
        let default_icons = DefaultIcons { base: None, users: std::collections::HashMap::new() };
        let visuals=Arc::new(VisualsField{value:Mutex::new(None)});
        let application=context.rooted()?;let original=Context::from(&application);
        let accessibility=original.accessibility_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        let resources=original.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let cache_size=resources.integer(crate::r::RECENTS_ICON_CACHE_SIZE).map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let cache=TaskKeyLruCache::new(cache_size);
        let main = crate::image::class_fields()?.executors(context)?.main.clone();
        let cache=Arc::new(Self{context:context.clone(),executor,main,accessibility,provider,cache,
            default_icons:Mutex::new(default_icons),factory:Mutex::new(None),visuals:Arc::downgrade(&visuals)});
        let publication=TaskIconCacheReference{cache,visuals};
        crate::image::class_fields()?.display_controller(context)?.add_change_listener(Some(Arc::new(publication.clone())))?;
        Ok(publication)
    }

    fn get_task_icon(&self, task: &TaskInfo, loading: &TaskLoad, cancelled: &AtomicBool)
        -> Result<Option<Arc<TaskIconData>>> {
        let key = CacheKey::from_task(task);
        if let Some(icon) = self.cache.get_for_load(loading) {
            return Ok(Some(icon));
        }
        if !loading.is_current() || cancelled.load(Ordering::Acquire) { return Ok(None); }
        let custom_icon = match task.description_memory_icon()? {
            Some(icon) => Some(icon),
            None => native_task_organizer_sdk::load_task_description_icon(
                task.description_icon_filename().as_deref(), key.user)?,
        };
        let application = self.context.rooted()?;
        let context = Context::from(&application);
        let manager = context.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut info = None;
        let (drawable, instant) = if let Some(custom_icon) = &custom_icon {
            let view = context.resources_sdk_view()?;
            (Some(Drawable::new_bitmap(view.as_ref(), Some(custom_icon))?), false)
        } else {
            info = manager.task_activity_info(task.base_component().as_ref(), key.user)?;
            let density = resources.configuration()?.density_dpi()?;
            match info.as_ref() {
                Some(info) => (self.provider.task_icon(&manager, info, density)?,
                    info.application_info().is_instant_app()),
                None => (None, false),
            }
        };
        let bitmap = if custom_icon.is_some() || info.is_some() {
            let factory = self.icon_factory(&resources)?;
            let options = IconOptions::default().with_user(Some(key.user))
                .with_instant_app(instant).with_extracted_color(0);
            factory.set_wrapper_background_color(task.primary_color() as u32);
            let bitmap = unsafe { factory.create_badged_icon_bitmap(drawable.as_ref(), Some(&options)) };
            factory.clear();
            bitmap?
        } else {
            self.default_icon(&resources, key.user)?
        };
        let accessibility = self.accessibility.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // QuickstepLauncher.GO_LOW_RAM_RECENTS_ENABLED is false in the reference product.
        let description = if accessibility.is_enabled().map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            if info.is_none() {
                info = manager.task_activity_info(task.base_component().as_ref(), key.user)?;
            }
            match info {
                Some(info) => self.badged_description(task, &manager, &info, context.user_id() as i32)?,
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let result = Arc::new(TaskIconData { bitmap, description });
        if cancelled.load(Ordering::Acquire)
            || !self.cache.put_from_load(loading, result.clone())? {
            return Ok(None);
        }
        Ok(Some(result))
    }

    fn badged_description(&self, task: &TaskInfo, manager: &PackageManager, info: &ActivityInfo,
        current_user: i32) -> Result<Vec<u16>> {
        use crate::utilities::Utilities;
        let mut task_label = Utilities::trim(task.description_label().as_deref())?;
        if task_label.is_empty() { task_label = Utilities::trim(info.load_label(manager)?.as_deref())?; }
        let app = Utilities::trim(info.application_info().load_label(Some(manager))?.as_deref())?;
        let mut badged = if current_user == task.user_id() { app.clone() } else {
            manager.user_badged_label(Some(&app), Some(task.user_id()))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        if task_label != app {
            badged.push(u16::from(b' '));
            badged.extend(task_label);
        }
        Ok(badged)
    }

    fn default_icon(&self, resources: &native_system_resources_client::Resources, user: i32)
        -> Result<Arc<BitmapInfo>> {
        let mut icons = self.default_icons.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(info) = icons.users.get(&user) {
            return Ok(info.clone());
        }
        let factory = self.icon_factory(resources)?;
        if icons.base.is_none() {
            let base = factory.make_default_icon();
            factory.clear();
            icons.base = Some(base?);
        }
        let flags = factory.bitmap_flag_op(Some(&IconOptions::default().with_user(Some(user))));
        factory.clear();
        let info = icons.base.as_ref().expect("default base installed").with_flags(&flags?);
        icons.users.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        icons.users.insert(user, info.clone());
        Ok(info)
    }

    fn icon_factory(&self, resources: &native_system_resources_client::Resources) -> Result<Arc<BaseIconFactory>> {
        let mut slot = self.factory.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(factory) = &*slot { return Ok(factory.clone()); }
        let info = crate::image::class_fields()?.display_controller(&self.context)?.get_info()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = resources.dimension(crate::r::TASK_ICON_CACHE_DEFAULT_ICON_SIZE)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let factory = Arc::new(unsafe { BaseIconFactory::new(self.context.clone(), info.density_dpi(), size,
            false, FactoryClass::Base) }?);
        *slot = Some(factory.clone());
        Ok(factory)
    }
    pub fn outward(self:&Arc<Self>)->Result<TaskIconCacheReference>{Ok(TaskIconCacheReference{cache:self.clone(),
        visuals:self.visuals.upgrade().ok_or_else(||crate::boundary("TaskIconCache escaped its original mutable field root"))?})}
    pub fn clear_cache(self: &Arc<Self>) -> Result<()> {
        self.cache.discard_pending_loads();
        let this = self.clone();
        self.executor.execute(Box::new(move || this.reset_factory()))
    }
    fn reset_factory(&self)->Result<()>{
        // Original resetFactory: mIconFactory=null BEFORE evictAll. It does
        // not clear defaultIcons/defaultIconBase, nor call factory.close().
        let old=self.factory.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();drop(old);self.cache.clear_entries(); Ok(())
    }
    pub fn remove_task_id(&self,id:i32)->Result<()>{self.cache.remove_task_id(id); Ok(())}
    pub fn remove(&self,key:&native_systemui_shared::task::TaskKey)->Result<()>{self.cache.remove_task_id(key.id); Ok(())}
    pub fn invalidate_cache_entries(self:&Arc<Self>,package:&[u16],user:i32)->Result<()>{
        self.cache.discard_pending_package_loads(package, user);
        let package = package.to_vec();
        let this = self.clone();
        self.executor.execute(Box::new(move || {
            this.cache.remove_all_matching_package(&package, user);
            Ok(())
        }))
    }
    /// The actual original nullable field, including latest replacement. An
    /// escaped request holds its publication/source separately to RETURN.
    pub fn dispatch_icon_update(&self,id:i32)->Result<()>{
        let field=self.visuals.upgrade().ok_or_else(||crate::boundary("TaskIconCache field source retired"))?;
        let listener=field.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(listener)=listener{listener.on_task_icon_changed(id)?;}Ok(())
    }
}

impl DisplayInfoChangeListener for TaskIconCacheReference{
    fn on_display_info_changed(&self,_context:&Context,_info:Arc<Info>,flags:i32)->Result<()>{
        if flags&CHANGE_DENSITY!=0{self.cache.clear_cache()?;}Ok(())
    }
}
