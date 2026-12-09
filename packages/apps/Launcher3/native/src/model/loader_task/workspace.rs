// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LoaderTask workspace load/row prefix on its SAME MODEL task.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::{launcher_settings::*,model::{bg_data_model::PackageUserKey,
    data::{item_info_with_icon::*,workspace_item_info::*},loader_cursor::LoaderCursor},
    shortcuts::{shortcut_key::ShortcutKey,shortcut_request::{ShortcutRequest,PINNED}},
    util::package_manager_helper::PackageManagerHelper};
use native_database_cursor_client::CursorError;
use std::collections::HashMap;

impl LoaderTask {
    pub(super) fn database_name(&self)->Option<Vec<u16>>{
        self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).db_name.clone()
    }
    pub(super) fn load_workspace(&self,shortcuts:&mut [native_context_sdk::ShortcutInfo],selection:&str,
        memory:&LoaderMemoryLogger)->Result<(),CallbackFailure>{
        native_trace_client::trace_begin(1<<12,Some("LoadWorkspace"));
        let result=self.load_workspace_impl(shortcuts,selection,Some(memory));
        native_trace_client::trace_end(1<<12);
        result?;
        log_split("loadWorkspace")?;
        if self.changed_delegate_order()?{
            self.verify_not_stopped()?;
            self.delegate.load_and_bind_workspace_items(&self.user_state,self.binder.callbacks(),&self.pinned_snapshot())?;
            self.delegate.mark_active();
            log_split("workspaceDelegateItems")?;
        }
        Ok(())
    }
    pub(super) fn pinned_snapshot(&self)->HashMap<ShortcutKey,native_context_sdk::ShortcutInfo>{
        self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pinned.clone()
    }
    fn load_workspace_impl(&self,all_deep:&mut [native_context_sdk::ShortcutInfo],selection:&str,
        memory:Option<&LoaderMemoryLogger>)->Result<(),CallbackFailure>{
        let packages=PackageManagerHelper::new(&self.context)?;
        let safe_mode=packages.is_safe_mode()?;
        let sd_card_ready=crate::utilities::Utilities::is_boot_completed()?;
        let _widget_helper=crate::widget::widget_manager_helper::WidgetManagerHelper::new(&self.context)?;
        // LauncherProvider delegates these same-process calls to this controller.
        // Keep initialization on the loader thread as part of the one model load.
        let controller=self.app().model().model_db_controller().clone();
        if !controller.migrate_grid_if_needed()?{
            debug("loadWorkspace: resetting launcher database")?;
            controller.create_empty_db()?;
        }
        debug("loadWorkspace: loading default favorites")?;
        controller.load_default_favorites_if_necessary()?;
        let _monitor=self.data_model.monitor.enter();
        self.data_model.clear()?;
        {self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_packages.clear();}
        let installing=Arc::new(self.session_helper.active_sessions()?);
        // The actual recovered zero-session input reaches this original empty
        // forEach only after its live API read/verification. Do not turn future
        // lazy getAppIcon into null to claim a positive cache update succeeded.
        if !installing.is_empty() {
            return unpaired("IconCache.updateSessionCache nonempty SessionInfo lazy icon");
        }
        let broadcast=Arc::new(super::super::first_screen_broadcast::FirstScreenBroadcast::new(installing.clone()));
        let retired={self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .first_screen_broadcast.replace(broadcast)};drop(retired);
        let retired={std::mem::take(&mut self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pinned)};drop(retired);
        let query=controller.query(&TABLE.to_utf16_vec(),&[],
            Some(&selection.to_utf16_vec()),&[],None)?;
        let mut cursor=LoaderCursor::new(query,self.app(),&self.user_state)?;
        // getExtras/name is BEFORE the original try/finally close boundary.
        let extras=cursor.cursor().extras().map_err(CursorError::into_callback_failure)?;
        let name=extras.map(|extras|extras.get_string(Some("db_name"))).transpose()?.flatten();
        let retired={std::mem::replace(&mut self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).db_name,name)};drop(retired);
        let body=(||{
            let mut unlocked = HashMap::new();
            unlocked.try_reserve(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            self.user_state.init(&self.user_cache,&self.user_manager)?;
            for original_user in self.user_cache.user_profile_objects()?{
                let serial=self.user_cache.serial_number_for_user_object(&original_user)?;
                let user=original_user.identifier()?;
                let mut is_unlocked=self.user_manager.is_user_unlocked_for_user(Some(user))
                    .map_err(native_context_sdk::Error::into_callback_failure)?;
                if is_unlocked{
                    let pinned=ShortcutRequest::new(&self.context,user).query(PINNED)?;
                    if pinned.was_success{
                        for shortcut in pinned.shortcuts{
                            let key=ShortcutKey::from_info(&shortcut)?;
                            let retired={self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pinned.insert(key,shortcut)};drop(retired);
                        }
                    }else{is_unlocked=false;}
                }
                if !unlocked.contains_key(&serial) {
                    unlocked.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                }
                unlocked.insert(serial, is_unlocked);
            }
            let mut icons=Vec::new();
            while !self.stopped.load(Ordering::Relaxed)&&cursor.move_to_next()?{
                self.process_workspace_item(&mut cursor,memory,&installing,sd_card_ready,&packages,
                    &mut icons,&unlocked,safe_mode,all_deep)?;
            }
            self.try_load_workspace_icons_in_bulk(&icons)
        })();
        // This is IOUtils.closeSilently in a finally, NOT TWR suppression.
        // A Runtime close failure replaces the body; only IOException is ignored.
        match cursor.close(){
            Err(original) if native_throwable_sdk::has_catch_membership(&original,native_throwable_sdk::CatchMembership::IOException)=>{},
            result=>result?,
        }
        body?;
        if !self.changed_delegate_order()?{
            let pinned=self.pinned_snapshot();
            self.delegate.load_and_bind_workspace_items(&self.user_state,self.binder.callbacks(),&pinned)?;
            self.delegate.load_and_bind_all_apps_items(&self.user_state,self.binder.callbacks(),&pinned)?;
            self.delegate.load_and_bind_other_items(self.binder.callbacks())?;
            self.delegate.mark_active();
        }
        if self.stopped.load(Ordering::Relaxed){self.data_model.clear()?;return Ok(());}
        let deleted=cursor.commit_deleted()?;
        self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).items_deleted=deleted;
        // Original construction is unconditional, even for an empty folders map.
        let _verifier=crate::folder::folder_grid_organizer::FolderGridOrganizer::new(
            self.app().invariant_device_profile().as_ref())?;
        // A future selected folder
        // must supply its original organizer/rank/preview path, not skip it.
        if !self.data_model.state().folders.is_empty(){return unpaired("Loader folder rank/preview organizer");}
        cursor.commit_restored_items()
    }
    #[allow(clippy::too_many_arguments)]
    fn process_workspace_item(&self,cursor:&mut LoaderCursor,memory:Option<&LoaderMemoryLogger>,
        installing:&crate::pm::install_session_helper::SessionMap,sd_ready:bool,packages:&PackageManagerHelper,
        icons:&mut Vec<Arc<IconRequestInfo>>,unlocked:&HashMap<i64, bool>,safe:bool,
        all_deep:&mut [native_context_sdk::ShortcutInfo])->Result<(),CallbackFailure>{
        let result=self.process_workspace_item_inner(cursor,memory,installing,sd_ready,packages,icons,unlocked,safe,all_deep);
        match result{
            Err(original) if native_throwable_sdk::is_exception(&original)=>{
                crate::util::package_manager_helper::log_shortcut_failure("LoaderTask","Desktop items loading interrupted",&original)
            },
            result=>result,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn process_workspace_item_inner(&self,c:&mut LoaderCursor,memory:Option<&LoaderMemoryLogger>,
        installing:&crate::pm::install_session_helper::SessionMap,sd_ready:bool,packages:&PackageManagerHelper,
        icons:&mut Vec<Arc<IconRequestInfo>>,unlocked:&HashMap<i64, bool>,safe:bool,
        _all_deep:&mut [native_context_sdk::ShortcutInfo])->Result<(),CallbackFailure>{
        let Some(user)=c.user else{return c.mark_deleted("User has been deleted");};
        match c.item_type{
            ITEM_TYPE_APPLICATION|ITEM_TYPE_SHORTCUT|ITEM_TYPE_DEEP_SHORTCUT=>{
                let Some(mut intent)=c.parse_intent()? else{return c.mark_deleted("Invalid or null intent");};
                let mut disabled=if self.user_state.is_user_quiet_serial(c.serial_number)?{FLAG_DISABLED_QUIET_USER}else{0};
                let component=intent.get_component()?;
                let package=match component.as_ref(){None=>intent.get_package()?,Some(component)=>Some(component.package_name()?)};
                let package_empty=package.as_ref().map_or(true,Vec::is_empty);
                if package_empty&&c.item_type!=ITEM_TYPE_SHORTCUT{return c.mark_deleted("Only legacy shortcuts can have null package");}
                let mut valid=package_empty||self.launcher_apps.is_package_enabled(package.as_deref(),Some(user))?;
                if component.is_some()&&valid&&c.item_type!=ITEM_TYPE_DEEP_SHORTCUT{
                    if self.launcher_apps.is_activity_enabled(component.as_ref(),Some(user))?{c.mark_restored()?;}
                    else{
                        let Some(fallback)=packages.app_launch_intent(package.as_deref(),user)? else{return c.mark_deleted("Unable to find a launch target");};
                        intent=fallback;
                        c.restore_flag=0;
                        c.updater()?.put_intent("intent",Some(&intent))?.commit()?;
                        let _component=intent.get_component()?;
                    }
                }
                if !package_empty&&!valid{
                    let package=package.as_ref().expect("same original nonempty package");
                    if c.restore_flag!=0{
                        crate::logging::file_log::FileLog::d_units(&self.context,"LoaderTask",
                            &concat("package not yet restored: ",package))?;
                        let key=PackageUserKey{package_name:package.clone(),user};
                        if c.has_restore_flag(FLAG_RESTORE_STARTED){}
                        else if installing.contains_key(&key){c.restore_flag|=FLAG_RESTORE_STARTED;c.updater()?.put_integer("restored",c.restore_flag)?.commit()?;}
                        else{return c.mark_deleted_units(&concat("Unrestored app removed: ",package));}
                    }else if packages.is_app_on_sdcard(package,user)?{
                        disabled|=FLAG_DISABLED_NOT_AVAILABLE;
                    }else if !sd_ready{
                        debug_units(&concat("Missing pkg, will check later: ",package))?;
                        self.workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_packages
                            .insert(PackageUserKey{package_name:package.clone(),user});
                    }else{return c.mark_deleted_units(&concat("Invalid package removed: ",package));}
                }
                let allow_missing=!package_empty&&!valid&&c.restore_flag==0;
                if c.restore_flag&FLAG_SUPPORTS_WEB_UI!=0{valid=false;}
                if valid{c.mark_restored()?;}
                let low_res=!c.is_on_workspace_or_hotseat();
                let info=if c.restore_flag!=0{Some(c.get_restored_item_info(&intent)?)}
                    else if c.item_type==ITEM_TYPE_APPLICATION{c.get_app_shortcut_info(&intent,allow_missing,low_res,false)?}
                    else if c.item_type==ITEM_TYPE_DEEP_SHORTCUT{
                        let _key=ShortcutKey::from_intent(Some(&intent),user)?;
                        let enabled = unlocked.get(&c.serial_number).copied()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if enabled{return unpaired("Loader selected unlocked deep-shortcut row restore/icon");}
                        let info=c.load_simple_workspace_item()?;
                        info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.runtime_status_flags|=FLAG_DISABLED_LOCKED_USER;
                        Some(info)
                    }
                    else{
                        let info=c.load_simple_workspace_item()?;
                        if !package_empty&&packages.is_app_suspended(package.as_ref().unwrap(),user)?{disabled|=FLAG_DISABLED_SUSPENDED;}
                        let options=c.options()?;info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).options=options;
                        if intent.get_action()?.is_some()
                            &&intent.has_categories()?
                            &&intent.get_action()?.as_deref()==Some(&"android.intent.action.MAIN".to_utf16_vec())
                            &&intent.has_category(Some(&"android.intent.category.LAUNCHER".to_utf16_vec()))?{
                            intent.add_flags(0x1020_0000)?;
                        }
                        Some(info)
                    };
                let info=info.ok_or_else(||native_throwable_sdk::runtime_exception_message(Some(
                    &"Unexpected null WorkspaceItemInfo".to_utf16_vec())))?;
                if info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.item_type!=ITEM_TYPE_DEEP_SHORTCUT{
                    icons.push(c.create_icon_request_info(info.clone(),low_res)?);
                }
                let item=ItemInfoRef::Workspace(info.clone());
                c.apply_common_properties(&item)?;
                let retired={std::mem::replace(&mut info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent,Some(intent))};drop(retired);
                let rank=c.rank()?;
                {let mut info=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    info.icon_info.info.rank=rank;info.icon_info.info.span_x=1;info.icon_info.info.span_y=1;
                    info.icon_info.runtime_status_flags|=disabled;}
                if safe{
                    let intent=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if !crate::util::package_manager_helper::is_system_app(&self.context,&intent)?{
                        info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.runtime_status_flags|=FLAG_DISABLED_SAFEMODE;
                    }
                }
                let activity=c.launcher_activity_info();
                if let Some(activity)=activity.as_ref(){
                    let progress=crate::util::package_manager_helper::loading_progress(activity)?;
                    info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.set_progress_level(progress,2);
                }
                if c.restore_flag!=0&&!package_empty{
                    let key=PackageUserKey{package_name:package.unwrap(),user};
                    match installing.get(&key){
                        None=>info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.runtime_status_flags&=!FLAG_INSTALL_SESSION_ACTIVE,
                        Some(session) if activity.is_none()=>{let progress=(session.progress()*100.) as i32;
                            info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.set_progress_level(progress,1);},
                        _=>{},
                    }
                }
                c.check_and_add_item(item,&self.data_model,memory)
            },
            ITEM_TYPE_FOLDER=>{
                let folder=self.data_model.find_or_make_folder(c.id,native_process_priority_client::my_user_handle())?;
                let item=ItemInfoRef::Folder(folder.clone());
                c.apply_common_properties(&item)?;
                let title=c.untrimmed_title()?;
                {let mut folder=folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    folder.info.title=title;folder.info.span_x=1;folder.info.span_y=1;}
                let options=c.options()?;folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).options=options;
                c.mark_restored()?;
                c.check_and_add_item(item,&self.data_model,memory)
            },
            ITEM_TYPE_APPWIDGET|ITEM_TYPE_CUSTOM_APPWIDGET=>unpaired("Loader selected widget row restoration"),
            _=>Ok(()),
        }
    }
    fn try_load_workspace_icons_in_bulk(&self,icons:&[Arc<IconRequestInfo>])->Result<(),CallbackFailure>{
        native_trace_client::trace_begin(1<<12,Some("LoadWorkspaceIconsInBulk"));
        let result=(||{
            self.icon_cache.titles_and_icons_in_bulk(icons)?;
            for request in icons{
                let ItemInfoRef::Workspace(info)=&request.item_info else{unreachable!("workspace icon request");};
                let (bitmap,user)={let info=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (info.icon_info.bitmap.clone(),info.icon_info.info.user)};
                if self.icon_cache.is_default_icon(&bitmap,user)?{request.load_workspace_icon(&self.context)?;}
            }
            Ok(())
        })();
        native_trace_client::trace_end(1<<12);
        result
    }
}
fn debug(text:&str)->Result<(),CallbackFailure>{debug_units(&text.to_utf16_vec())}
fn debug_units(text:&[u16])->Result<(),CallbackFailure>{
    native_log_output::debug_nullable(native_log_output::MAIN,Some(&"LoaderTask".to_utf16_vec()),Some(text)).map(|_|())
}
fn concat(prefix:&str,text:&[u16])->Vec<u16>{let mut result=prefix.to_utf16_vec();result.extend_from_slice(text);result}
fn unpaired<T>(text:&'static str)->Result<T,CallbackFailure>{
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,text)))
}
