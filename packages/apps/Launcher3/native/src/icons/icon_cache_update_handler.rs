// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IconCacheUpdateHandler: one package snapshot, per-user DB filtering,
//! then the SAME SerializedIconUpdateTask posted at uptime+1 on mWorkerHandler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{base_icon_cache::{BaseIconCacheCallbacks,ComponentKey as CacheKey},
    caching_logic::CachingLogic,icon_cache::IconCache};
use crate::{util::component_key::ComponentKey,util::sqlite_cache_helper::CacheQueryFailure};
use native_context_sdk::PackageInfoObject;
use native_handler_runtime::{CallbackFailure,CallbackToken,ObjectToken, MessageObjectValue, RunnableAction, SharedMessageObject};
use std::{collections::{HashMap,HashSet},rc::{Rc,Weak},sync::{Arc,Mutex,MutexGuard}};

pub type UpdatedPackages=Arc<Mutex<HashSet<Vec<u16>>>>;
pub type OnUpdateCallback=Arc<dyn Fn(UpdatedPackages,i32)->Result<(),CallbackFailure>+Send+Sync>;

/// The original class-static new Object(), not an identity-only queue token.
/// Its allocation, Object.toString and Message.obj all remain the same object.
pub(crate) struct IconUpdateToken{identity:ObjectToken}
impl IconUpdateToken{
    pub(crate) fn new()->Arc<Self>{Arc::new(Self{identity:ObjectToken::new()})}
}
impl MessageObjectValue for IconUpdateToken {
    fn text(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        native_object_sdk::default_to_string("java.lang.Object", std::ptr::from_ref(self) as usize as u32 as i32)
            .map(Some).map_err(Into::into)
    }
}

pub struct IconCacheUpdateHandler{
    cache:Arc<IconCache>,
    packages:HashMap<Vec<u16>,PackageInfoObject>,
    state:Mutex<State>,
    items_to_delete:Mutex<Vec<(i32, bool)>>,
    token:Arc<IconUpdateToken>,
}
struct State{
    ignore:HashMap<i32,Arc<Mutex<HashSet<Vec<u16>>>>>,
    filter_mode:bool,
}
impl IconCacheUpdateHandler{
    pub(crate) fn new(cache:Arc<IconCache>)->Result<Arc<Self>,CallbackFailure>{
        // Class initialization precedes constructor/field initialization, but
        // BaseIconCache.getUpdateHandler updated its system state first.
        let token=crate::image::class_fields()?.icon_update_token();
        let items_to_delete = Mutex::new(Vec::new());
        let mut packages=HashMap::new();
        cache.base().worker_handler().remove_callbacks_and_messages(Some(token.identity))
            .map_err(|error|match error{native_handler_runtime::HandlerError::CallbackFailed(original)=>original,
                other=>CallbackFailure::new(other)})?;
        let manager=cache.base().package_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for package in manager.installed_package_infos(0x2000)?{packages.insert(package.package_name()?,package);}
        Ok(Arc::new(Self{cache,packages,token,items_to_delete,state:Mutex::new(State{ignore:HashMap::new(),
            filter_mode:true})}))
    }
    pub fn add_packages_to_ignore(&self,user:i32,package:&[u16]){
        let packages={lock(&self.state).ignore.entry(user).or_insert_with(||Arc::new(Mutex::new(HashSet::new()))).clone()};
        lock(&packages).insert(package.to_vec());
    }
    pub fn update_activities(self:&Arc<Self>,apps:&[native_context_sdk::LauncherActivityInfo],
        model:Arc<crate::launcher_model::LauncherModel>)->Result<(),CallbackFailure>{
        let logic=Arc::new(super::launcher_activity_caching_logic::LauncherActivityCachingLogic::new_instance(
            self.cache.base().application_context())?);
        self.update_icons(apps,logic,Arc::new(move|packages,user|model.on_package_icons_updated(packages,user)))
    }
    pub fn update_shortcuts(self:&Arc<Self>,apps:&[native_context_sdk::ShortcutInfo],
        model:Option<Arc<crate::launcher_model::LauncherModel>>)->Result<(),CallbackFailure>{
        let callback:OnUpdateCallback=match model{
            Some(model)=>Arc::new(move|packages,user|model.on_package_icons_updated(packages,user)),
            // Original LoaderTask's third-stage (pkgs,user)->{} lambda.
            None=>Arc::new(|_,_|Ok(())),
        };
        self.update_icons(apps,Arc::new(super::shortcut_caching_logic::ShortcutCachingLogic),callback)
    }
    pub fn update_widgets(self:&Arc<Self>,widgets:&[super::component_with_label_and_icon::ComponentWithLabelAndIcon],
        model:Arc<crate::launcher_model::LauncherModel>)->Result<(),CallbackFailure>{
        let logic=Arc::new(super::component_with_label_and_icon::ComponentWithIconCachingLogic::new(
            self.cache.base().application_context(),true)?);
        self.update_icons(widgets,logic,Arc::new(move|packages,user|model.on_widget_labels_updated(packages,user)))
    }
    pub fn update_icons<T:Clone+Send+Sync+'static>(self:&Arc<Self>,apps:&[T],
        logic:Arc<dyn CachingLogic<T>>,callback:OnUpdateCallback)->Result<(),CallbackFailure>{
        let mut users:HashMap<i32,HashMap<ComponentKey,T>>=HashMap::new();
        for object in apps{
            let user=logic.user(object)?;
            let components=users.entry(user).or_default();
            let component=logic.component(object)?;
            components.insert(ComponentKey::new(Some(component),Some(user))?,object.clone());
        }
        for (user,components) in users{self.update_icons_per_user(user,components,logic.clone(),callback.clone())?;}
        lock(&self.state).filter_mode=false;
        Ok(())
    }
    fn update_icons_per_user<T:Clone+Send+Sync+'static>(self:&Arc<Self>,user:i32,
        mut components:HashMap<ComponentKey,T>,logic:Arc<dyn CachingLogic<T>>,callback:OnUpdateCallback)
        ->Result<(),CallbackFailure>{
        let ignore=lock(&self.state).ignore.get(&user).cloned();
        let serial=self.cache.serial_number_for_user(user)?;
        let mut updates=Vec::new();
        let reading=(||{
            let columns=["rowid","componentName","lastUpdated","version","system_state"]
                .iter().map(|value|units(value)).collect::<Vec<_>>();
            let argument=units(&serial.to_string());
            let cursor=self.cache.base().icon_db().query(
                &columns.iter().map(|value|Some(value.as_slice())).collect::<Vec<_>>(),
                Some(&units("profileId = ? ")),&[Some(&argument)])?;
            let body=(||{
                let component_index=cursor.column_index(&units("componentName")).map_err(CacheQueryFailure::from_cursor)?;
                let updated_index=cursor.column_index(&units("lastUpdated")).map_err(CacheQueryFailure::from_cursor)?;
                let version_index=cursor.column_index(&units("version")).map_err(CacheQueryFailure::from_cursor)?;
                let row_index=cursor.column_index(&units("rowid")).map_err(CacheQueryFailure::from_cursor)?;
                let state_index=cursor.column_index(&units("system_state")).map_err(CacheQueryFailure::from_cursor)?;
                while cursor.move_to_next().map_err(CacheQueryFailure::from_cursor)?{
                    let text=cursor.string(component_index).map_err(CacheQueryFailure::from_cursor)?;
                    let component=native_component_name_sdk::ComponentName::unflatten(text.as_deref())
                        .map_err(CacheQueryFailure::from_original)?
                        .ok_or_else(||CacheQueryFailure::from_original(native_throwable_sdk::null_pointer_failure()))?;
                    let package=component.package_name().map_err(CacheQueryFailure::from_original)?;
                    let info=self.packages.get(&package);
                    let row=cursor.int(row_index).map_err(CacheQueryFailure::from_cursor)?;
                    let Some(info)=info else{
                        let ignored=ignore.as_ref().map_or(false,|set|lock(set).contains(&package));
                        if !ignored&&lock(&self.state).filter_mode{
                            let class=component.class_name().map_err(CacheQueryFailure::from_original)?;
                            self.cache.base().remove(&CacheKey{package:package.clone(),class,user});
                            self.set_row_for_deletion(row, true).map_err(CacheQueryFailure::from_original)?;
                        }
                        continue;
                    };
                    let application=info.application_info().ok_or_else(||CacheQueryFailure::from_original(
                        native_throwable_sdk::null_pointer_failure()))?;
                    if application.flags()&(1<<24)!=0{continue;}
                    let update_time=cursor.long(updated_index).map_err(CacheQueryFailure::from_cursor)?;
                    let version=cursor.int(version_index).map_err(CacheQueryFailure::from_cursor)?;
                    let key=ComponentKey::new(Some(component.clone()),Some(user)).map_err(CacheQueryFailure::from_original)?;
                    let app=components.remove(&key);
                    let valid=version==info.version_code()&&update_time==logic.last_updated(app.as_ref(),info)
                        &&cursor.string(state_index).map_err(CacheQueryFailure::from_cursor)?==Some(
                            self.cache.icon_system_state_for_package(&info.package_name().map_err(CacheQueryFailure::from_original)?)
                                .map_err(CacheQueryFailure::from_original)?);
                    if valid{
                        if !lock(&self.state).filter_mode{self.set_row_for_deletion(row, false).map_err(CacheQueryFailure::from_original)?;}
                        continue;
                    }
                    match app{
                        None=>{if lock(&self.state).filter_mode{
                            let class=component.class_name().map_err(CacheQueryFailure::from_original)?;
                            self.cache.base().remove(&CacheKey{package,class,user});
                            self.set_row_for_deletion(row, true).map_err(CacheQueryFailure::from_original)?;
                        }},
                        Some(app)=>updates.push(app),
                    }
                }
                Ok(())
            })();
            close_cursor(body,cursor.close().map_err(CacheQueryFailure::from_cursor))
        })();
        match reading{
            Err(original) if original.is_sqlite()=>{
                let original=original.into_callback_failure();
                let readout=native_throwable_sdk::failure_throwable(&original).ok_or_else(||original.clone())?;
                native_log_output::write_failure_throwable(native_log_output::MAIN, 3, &units("IconCacheUpdateHandler"),
                    &units("Error reading icon cache"), &readout)?;
            },
            Err(original)=>return Err(original.into_callback_failure()),
            Ok(())=>{},
        }
        if !components.is_empty()||!updates.is_empty(){
            let additions=components.into_values().collect();
            Rc::new_cyclic(|same| SerializedIconUpdateTask{same: same.clone(),handler:self.clone(),serial,user,logic,callback,
                lists:Mutex::new(TaskLists{additions,updates}),updated:Arc::new(Mutex::new(HashSet::new())),
                callback_token:CallbackToken::new()}).schedule_next()?;
        }
        Ok(())
    }
    fn set_row_for_deletion(&self, row: i32, remove: bool) -> Result<(), CallbackFailure> {
        let mut entries = lock(&self.items_to_delete);
        match entries.binary_search_by_key(&row, |&(id, _)| id) {
            Ok(index) => entries[index].1 = remove,
            Err(index) => {
                entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                entries.insert(index, (row, remove));
            }
        }
        Ok(())
    }

    pub fn finish(&self) -> Result<(), CallbackFailure> {
        let mut delete_count = 0;
        let mut query = "rowid IN (".to_owned();
        {
            let entries = lock(&self.items_to_delete);
            for &(row, remove) in entries.iter() {
                if !remove { continue; }
                if delete_count > 0 { query.push_str(", "); }
                query.push_str(&row.to_string());
                delete_count += 1;
            }
        }
        query.push(')');
        if delete_count > 0 { self.cache.base().icon_db().delete(Some(&units(&query)), &[])?; }
        Ok(())
    }
}
struct TaskLists<T>{additions:Vec<T>,updates:Vec<T>}
struct SerializedIconUpdateTask<T>{
    same: Weak<Self>,
    handler:Arc<IconCacheUpdateHandler>,serial:i64,user:i32,logic:Arc<dyn CachingLogic<T>>,
    callback:OnUpdateCallback,lists:Mutex<TaskLists<T>>,updated:UpdatedPackages,callback_token:CallbackToken,
}
impl<T:Clone+Send+Sync+'static> SerializedIconUpdateTask<T>{
    fn run(self:&Rc<Self>)->Result<(),CallbackFailure>{
        let update=lock(&self.lists).updates.pop();
        if let Some(app)=update{
            let package=self.logic.component(&app)?.package_name()?;
            let info=self.handler.packages.get(&package).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.handler.cache.base().add_icon_to_db_and_mem_cache(self.handler.cache.as_ref(),&app,
                self.logic.as_ref(),info,self.serial,true)?;
            lock(&self.updated).insert(package);
            if lock(&self.lists).updates.is_empty()&&!lock(&self.updated).is_empty(){
                (self.callback)(self.updated.clone(),self.user)?;
            }
            self.schedule_next()?;
        }else{
            let app=lock(&self.lists).additions.pop();
            if let Some(app)=app{
                let package=self.logic.component(&app)?.package_name()?;
                if let Some(info)=self.handler.packages.get(&package){
                    self.handler.cache.base().add_icon_to_db_and_mem_cache(self.handler.cache.as_ref(),&app,
                        self.logic.as_ref(),info,self.serial,false)?;
                }
                if !lock(&self.lists).additions.is_empty(){self.schedule_next()?;}
            }
        }
        Ok(())
    }
    fn schedule_next(self:&Rc<Self>)->Result<(),CallbackFailure>{
        let application=self.handler.cache.base().application_context().rooted()?;
        let source = application.shared_application_reference();
        let name = units("com.android.launcher3.icons.cache.IconCacheUpdateHandler$SerializedIconUpdateTask");
        let object = SharedMessageObject::new(self.handler.token.clone(), self.handler.token.identity, &source);
        let when = native_handler_runtime::uptime_millis().wrapping_add(1);
        let _accepted = self.handler.cache.base().worker_handler()
            .post_local_at_time(self.clone(), self.callback_token, &name, &object, when, &source)?;
        Ok(())
    }
}
impl<T: Clone + Send + Sync + 'static> RunnableAction for SerializedIconUpdateTask<T> {
    fn run(&self) -> Result<(), CallbackFailure> {
        let task = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SerializedIconUpdateTask::run(&task)
    }
}
fn close_cursor(body:Result<(),CacheQueryFailure>,close:Result<(),CacheQueryFailure>)->Result<(),CacheQueryFailure>{
    match (body,close){
        (Ok(()),result)|(result,Ok(()))=>result,
        (Err(primary),Err(close))=>crate::util::io_utils::finish_resource::<()>(
            Err(primary.into_callback_failure()),Err(close.into_callback_failure())).map_err(CacheQueryFailure::from_original),
    }
}
fn units(text:&str)->Vec<u16>{text.to_utf16_vec()}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
