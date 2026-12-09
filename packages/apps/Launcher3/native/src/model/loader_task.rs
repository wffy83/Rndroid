// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LoaderTask, on the SAME MODEL executor. mStopped/wait/notify use
//! this exact task's monitor; native storage loans do not span Android calls.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{all_apps_list::AllAppsList,bg_data_model::BgDataModel,
    data::{app_info::AppInfo,icon_request_info::IconRequestInfo,item_info_ref::ItemInfoRef},
    launcher_binder::LauncherBinder,loader_memory_logger::LoaderMemoryLogger,
    model_delegate::ModelDelegate,user_manager_state::UserManagerState};
use crate::{launcher_app_state::LauncherAppState,pm::{user_cache::UserCache,
    install_session_helper::InstallSessionHelper}};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context,LauncherActivityInfo,LauncherApps,UserManager};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{sync::{Arc,Mutex,Weak,atomic::{AtomicBool,Ordering}}};
mod workspace;

#[derive(Default)]
struct WorkspaceState {
    db_name:Option<Vec<u16>>,
    items_deleted:bool,
    pending_packages:std::collections::HashSet<super::bg_data_model::PackageUserKey>,
    pinned:std::collections::HashMap<crate::shortcuts::shortcut_key::ShortcutKey,native_context_sdk::ShortcutInfo>,
    first_screen_broadcast:Option<Arc<super::first_screen_broadcast::FirstScreenBroadcast>>,
}

/// Holding table (all members retire with this task unless an original consumer escapes them):
/// - app / backedge / same LauncherAppState / outward queued Application source ends.
/// - context / backedge / same Application / task retirement.
/// - all_apps / member / shared original all-apps list / task retirement.
/// - data_model / member / shared original workspace model / task retirement.
/// - delegate / member / original model delegate / task retirement.
/// - binder / member / original binding callbacks / task retirement.
/// - launcher_apps / external lease / same Framework service client / task retirement.
/// - user_manager / external lease / same Framework service client / task retirement.
/// - user_cache / member / original profile cache / task retirement.
/// - session_helper / member / original installer helper / task retirement.
/// - icon_cache / member / original shared icon cache / task retirement.
/// - user_state / member / this load's profile state / task retirement.
/// - monitor / member / this task's stop/idle wait domain / final idle listener or task retirement.
/// - workspace.pinned / member / original ShortcutInfo results / reload clear or task retirement.
/// - workspace.first_screen_broadcast / member / original active-install snapshot / replacement or task retirement.
pub struct LoaderTask{
    // Same inward mApp; every posted loader has its complete Application
    // source in resident Runtime. Do not make Model→Task→AppState→Model leak.
    app:Weak<LauncherAppState>,
    context:InwardApplicationContext,
    all_apps:Arc<Mutex<AllAppsList>>,
    data_model:Arc<BgDataModel>,
    delegate:Arc<ModelDelegate>,
    binder:Arc<LauncherBinder>,
    launcher_apps:LauncherApps,
    user_manager:UserManager,
    user_cache:Arc<UserCache>,
    session_helper:Arc<InstallSessionHelper>,
    icon_cache:Arc<crate::icons::icon_cache::IconCache>,
    user_state:UserManagerState,
    monitor:Arc<Monitor>,
    stopped:AtomicBool,
    workspace:Mutex<WorkspaceState>,
}
impl LoaderTask{
    pub fn new(app:Arc<LauncherAppState>,all_apps:Arc<Mutex<AllAppsList>>,
        data_model:Arc<BgDataModel>,delegate:Arc<ModelDelegate>,binder:Arc<LauncherBinder>)
        ->Result<Arc<Self>,CallbackFailure>{
        let user_state=UserManagerState::new()?;
        let context=app.application_context().clone();
        let application=context.rooted()?;
        let sdk=Context::from(&application);
        let launcher_apps=sdk.launcher_apps()?;
        let user_manager=sdk.user_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user_cache=crate::image::class_fields()?.user_cache(&context)?;
        let session_helper=InstallSessionHelper::get(&context)?;
        let icon_cache=app.icon_cache();
        Ok(Arc::new(Self{app:Arc::downgrade(&app),context,all_apps,data_model,delegate,
            binder,launcher_apps,user_manager,user_cache,session_helper,icon_cache,user_state,
            monitor:Arc::new(Monitor::new()),stopped:AtomicBool::new(false),workspace:Mutex::new(WorkspaceState::default())}))
    }
    pub fn monitor(&self)->Arc<Monitor>{self.monitor.clone()}
    fn app(&self)->Arc<LauncherAppState>{
        self.app.upgrade().expect("same outward loader Application source holds original AppState")
    }
    pub fn stop_locked(&self){
        let monitor=self.monitor.enter();
        self.stopped.store(true,Ordering::Relaxed);
        monitor.notify_one();
    }
    fn verify_not_stopped(&self)->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        if self.stopped.load(Ordering::Relaxed){
            Err(native_throwable_sdk::cancellation_exception_message(Some(
                &"Loader stopped".to_utf16_vec())))
        }else{Ok(())}
    }
    fn wait_for_idle(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let monitor=self.monitor.enter();
        // Original newIdleLock is unconditional even if stop happened before
        // this wait. Its listener retains this SAME task and wait set.
        let idle=self.binder.new_idle_lock(self.clone())?;
        loop{
            if self.stopped.load(Ordering::Relaxed){break;}
            if !idle.await_locked(&monitor,1000)?{break;}
        }
        Ok(())
    }
    /// Original complete task order and explicit LoaderTransaction close. A
    /// caught cancellation ends the trace; other Exceptions print memory logs
    /// and escape BEFORE the final TraceHelper.endSection, as in Java.
    pub fn run(self:&Arc<Self>)->Result<(),CallbackFailure>{
        {let _monitor=self.monitor.enter();if self.stopped.load(Ordering::Relaxed){return Ok(());}}
        let _application=self.context.rooted()?;
        native_trace_client::trace_begin(1<<12,Some("LoaderTask"));
        let memory=LoaderMemoryLogger::new();
        let result=(||{
            let mut transaction=self.app().model().begin_loader(self)?;
            let body=(||{
                let mut shortcuts=Vec::new();
                self.load_workspace(&mut shortcuts,"",&memory)?;
                if self.app().invariant_device_profile().fields().db_file.as_deref()==self.database_name().as_deref(){
                    self.verify_not_stopped()?;
                    self.sanitize_folders()?;
                    self.sanitize_widgets_shortcuts_and_packages()?;
                    log_split("sanitizeData")?;
                }
                self.verify_not_stopped()?;
                self.binder.bind_workspace(true,false)?;
                log_split("bindWorkspace")?;
                self.delegate.workspace_load_complete()?;
                self.send_first_screen_active_installs_broadcast()?;
                log_split("sendFirstScreenActiveInstallsBroadcast")?;
                self.wait_for_idle()?;
                log_split("step 1 complete")?;
                self.verify_not_stopped()?;

                native_trace_client::trace_begin(1<<12,Some("LoadAllApps"));
                let activities=self.load_all_apps();
                native_trace_client::trace_end(1<<12);
                let activities=activities?;
                log_split("loadAllApps")?;
                if self.changed_delegate_order()?{
                    self.load_delegate_all_apps()?;
                    log_split("allAppsDelegateItems")?;
                }
                self.verify_not_stopped()?;
                self.binder.bind_all_apps()?;
                log_split("bindAllApps")?;
                self.verify_not_stopped()?;
                let updates=self.icon_cache.get_update_handler()?;
                self.set_ignore_packages(&updates)?;
                updates.update_activities(&activities,self.app().model())?;
                log_split("update icon cache")?;
                self.verify_not_stopped()?;
                log_split("save shortcuts in icon cache")?;
                updates.update_shortcuts(&shortcuts,Some(self.app().model()))?;
                self.wait_for_idle()?;
                log_split("step 2 complete")?;
                self.verify_not_stopped()?;
                let deep=self.load_deep_shortcuts()?;
                log_split("loadDeepShortcuts")?;
                self.verify_not_stopped()?;
                self.binder.bind_deep_shortcuts()?;
                log_split("bindDeepShortcuts")?;
                self.verify_not_stopped()?;
                log_split("save deep shortcuts in icon cache")?;
                updates.update_shortcuts(&deep,None)?;
                self.wait_for_idle()?;
                log_split("step 3 complete")?;
                self.verify_not_stopped()?;
                let widgets=self.data_model.widgets_model().update(&self.app(),None)?;
                log_split("load widgets")?;
                self.verify_not_stopped()?;
                self.binder.bind_widgets()?;
                log_split("bindWidgets")?;
                self.verify_not_stopped()?;
                if self.changed_delegate_order()?{
                    self.delegate.load_and_bind_other_items(self.binder.callbacks())?;
                    log_split("otherDelegateItems")?;
                    self.verify_not_stopped()?;
                }
                updates.update_widgets(&widgets,self.app().model())?;
                log_split("save widgets in icon cache")?;
                self.load_folder_names()?;
                self.verify_not_stopped()?;
                updates.finish()?;
                log_split("finish icon update")?;
                self.delegate.model_load_complete()?;
                transaction.commit();
                memory.clear_logs();
                Ok::<_,CallbackFailure>(())
            })();
            transaction.close();
            body
        })();
        match result{
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::Cancellation)=>log_split("Cancelled")?,
            Err(original)=>{
                if native_throwable_sdk::is_exception(&original){memory.print_logs()?;}
                return Err(original);
            },
            Ok(())=>{},
        }
        native_trace_client::trace_end(1<<12);
        Ok(())
    }
    fn changed_delegate_order(&self)->Result<bool,CallbackFailure>{
        crate::config::feature_flags::FeatureFlags::change_model_delegate_loading_order(&self.context)
    }
    fn sanitize_folders(&self)->Result<(),CallbackFailure>{
        let deleted=self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).items_deleted;
        if !deleted{return Ok(());}
        let folders=self.app().model().model_db_controller().delete_empty_folders()?.to_array()?;
        let _monitor=self.data_model.monitor.enter();
        for id in folders{
            let retired={
                let mut state=self.data_model.state();
                let index=state.folders.get(&id).and_then(|folder|
                    state.workspace_items.iter().position(|item|match item{
                        ItemInfoRef::Folder(candidate)=>Arc::ptr_eq(candidate,folder),_=>false,
                    }));
                index.map(|index|state.workspace_items.remove(index))
            };
            drop(retired);
            let retired=self.data_model.state().folders.remove(&id);
            drop(retired);
            let retired=self.data_model.state().items_id_map.remove(&id);
            drop(retired);
        }
        Ok(())
    }
    fn sanitize_widgets_shortcuts_and_packages(&self)->Result<(),CallbackFailure>{
        self.app().model().model_db_controller().remove_ghost_widgets()?;
        self.data_model.update_shortcut_pinned_state(&self.context)?;
        if !crate::utilities::Utilities::is_boot_completed()?
            &&!self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_packages.is_empty(){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Unpaired: selected pending packages SdCardAvailableReceiver BOOT_COMPLETED registration")));
        }
        Ok(())
    }
    fn load_folder_names(&self)->Result<(),CallbackFailure>{
        let provider=crate::folder::folder_name_provider::FolderNameProvider::new_instance(
            &self.context,self.all_apps.clone(),self.data_model.clone())?;
        let _monitor=self.data_model.monitor.enter();
        let mut index=0;
        loop{
            if index>=self.data_model.state().folders.len(){break;}
            // Original allocation is before valueAt/get and occurs even when
            // that folder already has suggestions. Never precheck folder count
            // before the unconditional provider constructor above.
            let result=Arc::new(Mutex::new(crate::folder::folder_name_infos::FolderNameInfos::new()));
            let folder=self.data_model.state().folders.values().nth(index).cloned()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;index+=1;
            let missing=folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).suggested_folder_names.is_none();
            if missing{
                provider.get_suggested_folder_name(&self.context,&folder,&result)?;
                let retired=folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .suggested_folder_names.replace(result);drop(retired);
            }
        }
        Ok(())
    }
    fn send_first_screen_active_installs_broadcast(&self)->Result<(),CallbackFailure>{
        let mut items=self.data_model.all_workspace_items();
        let screens=self.data_model.collect_workspace_screens(crate::config::feature_flags::QSB_ON_FIRST_SCREEN);
        let first=*screens.first().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,"NativeBoundary: nonempty workspace screen invariant")))?;
        let mut first_screens=crate::util::int_set::IntSet::new();first_screens.add(first);
        let (first,_other)=super::model_utils::filter_current_workspace_items(&first_screens,&mut items);
        let broadcast=self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .first_screen_broadcast.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        broadcast.send_broadcasts(&first)
    }
    fn set_ignore_packages(&self,updates:&crate::icons::icon_cache_update_handler::IconCacheUpdateHandler)
        ->Result<(),CallbackFailure>{
        let _monitor=self.data_model.monitor.enter();
        let mut index=0;
        loop{
            let item={self.data_model.state().items_id_map.values().nth(index).cloned()};
            let Some(item)=item else{break;};index+=1;
            match &item{
                ItemInfoRef::Workspace(workspace)=>{
                    let promise={let item=workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        item.status&(super::data::workspace_item_info::FLAG_RESTORED_ICON|
                            super::data::workspace_item_info::FLAG_AUTOINSTALL_ICON)!=0};
                    if promise&&item.target_component()?.is_some(){
                        let user=item.read(|item|item.user);
                        let package=item.target_component()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.package_name()?;
                        updates.add_packages_to_ignore(user,&package);
                    }
                },
                ItemInfoRef::Widget(widget)=>{
                    let restore=widget.lock().unwrap_or_else(std::sync::PoisonError::into_inner).restore_status;
                    if restore&2!=0{
                        let user=item.read(|item|item.user);
                        let provider=widget.lock().unwrap_or_else(std::sync::PoisonError::into_inner).provider_name.clone()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        updates.add_packages_to_ignore(user,&provider.package_name()?);
                    }
                },
                _=>{},
            }
        }
        Ok(())
    }
    fn load_promise_apps(&self,_requests:&mut [Arc<IconRequestInfo>])->Result<(),CallbackFailure>{
        {
        let mut sessions=self.session_helper.all_verified_sessions()?.into_iter();
        if let Some(_session) = sessions.next(){
            // Actual recovered sessions are empty. Preserve the real bulk read
            // and loop, not a fabricated SessionInfo or fixed-null lazy icon.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Unpaired: PackageInstallInfo.fromInstallingState for a nonempty restored session")));
        }
        }
        Ok(())
    }
    fn load_delegate_all_apps(&self)->Result<(),CallbackFailure>{
        self.delegate.load_and_bind_all_apps_items(&self.user_state,self.binder.callbacks(),&self.pinned_snapshot())
    }
    fn load_all_apps(&self)->Result<Vec<LauncherActivityInfo>,CallbackFailure>{
        // TestProtocol.testLogD is guarded by this product's IS_STUDIO_BUILD.
        let profiles=self.user_cache.user_profile_objects()?;
        let mut all=Vec::new();
        AllAppsList::clear(&self.all_apps)?;
        let mut requests=Vec::new();
        for original_user in &profiles{
            let user=original_user.identifier()?;
            let activities=self.launcher_apps.activity_list(None,Some(user))?;
            if activities.is_empty(){return Ok(all);}
            let quiet=self.user_state.is_user_quiet(user)?;
            for activity in &activities{
                let info=Arc::new(Mutex::new(AppInfo::from_activity(activity,original_user,quiet)?));
                requests.push(Arc::new(IconRequestInfo::new(ItemInfoRef::App(info.clone()),Some(activity.clone()),None,false)));
                AllAppsList::add(&self.all_apps,info,activity,false)?;
            }
            all.extend(activities);
        }
        if crate::config::feature_flags::FeatureFlags::promise_apps_in_all_apps(&self.context)?{
            self.load_promise_apps(&mut requests)?;
        }
        native_trace_client::trace_begin(1<<12,Some("LoadAllAppsIconsInBulk"));
        let icons=(||{
            self.icon_cache.titles_and_icons_in_bulk(&requests)?;
            for request in &requests{
                let ItemInfoRef::App(info)=&request.item_info else{unreachable!("original AppInfo request")};
                // Do not hold the list's native field loan over ICU operations.
                AllAppsList::update_section_name(&self.all_apps,info)?;
            }
            Ok::<_,CallbackFailure>(())
        })();
        native_trace_client::trace_end(1<<12);
        icons?;
        let any_quiet=self.user_state.is_any_profile_quiet_mode_enabled()?;
        self.all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_flags(2,any_quiet);
        let shortcuts=crate::util::package_manager_helper::has_shortcuts_permission(&self.context)?;
        self.all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_flags(1,shortcuts);
        let application=self.context.rooted()?;
        let context=Context::from(&application);
        let permission=context.check_permission(Some("android.permission.MODIFY_QUIET_MODE"),
            unsafe{libc::getpid()},unsafe{libc::getuid()} as i32).map_err(native_context_sdk::Error::into_callback_failure)?;
        self.all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_flags(4,permission==0);
        self.all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_and_reset_change_flag();
        Ok(all)
    }
    fn load_deep_shortcuts(&self)->Result<Vec<native_context_sdk::ShortcutInfo>,CallbackFailure>{
        let mut all=Vec::new();
        self.data_model.deep_shortcut_map.clear();
        if self.all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_shortcut_host_permission(){
            for original_user in self.user_cache.user_profile_objects()?{
                let user=original_user.identifier()?;
                if self.user_manager.is_user_unlocked_for_user(Some(user))
                    .map_err(native_context_sdk::Error::into_callback_failure)?{
                    let result=crate::shortcuts::shortcut_request::ShortcutRequest::new(&self.context,user)
                        .query(crate::shortcuts::shortcut_request::ALL)?;
                    all.extend(result.shortcuts.iter().cloned());
                    self.data_model.update_deep_shortcut_counts(None,user,&result.shortcuts)?;
                }
            }
        }
        Ok(all)
    }
}
fn log_split(text:&str)->Result<(),CallbackFailure>{
    native_log_output::debug_nullable(native_log_output::MAIN,
        Some(&"LoaderTask".to_utf16_vec()),Some(&text.to_utf16_vec())).map(|_|())
}
