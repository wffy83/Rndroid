// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LoaderCursor row construction and placement on the same MODEL load.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use std::sync::Mutex;
impl LoaderCursor {
    /// Original nullable resolved-activity field of the current row.
    pub fn launcher_activity_info(&self) -> Option<native_context_sdk::LauncherActivityInfo> {
        self.activity_info.clone()
    }
    pub fn create_icon_request_info(&self,
        item: Arc<Mutex<super::super::data::workspace_item_info::WorkspaceItemInfo>>, low_res: bool)
        -> Result<Arc<super::super::data::icon_request_info::IconRequestInfo>, CallbackFailure> {
        let blob = if self.item_type == crate::launcher_settings::ITEM_TYPE_SHORTCUT
            || self.item_type == crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT || self.restore_flag != 0 {
            self.icon_blob()?
        } else { None };
        Ok(Arc::new(super::super::data::icon_request_info::IconRequestInfo::new(
            ItemInfoRef::Workspace(item), self.activity_info.clone(), blob, low_res)))
    }
    pub fn load_icon(&self, item: Arc<Mutex<super::super::data::workspace_item_info::WorkspaceItemInfo>>)
        -> Result<bool, CallbackFailure> {
        self.create_icon_request_info(item, false)?.load_workspace_icon(self.app.application_context())
    }
    pub fn load_simple_workspace_item(&self)
        -> Result<Arc<Mutex<super::super::data::workspace_item_info::WorkspaceItemInfo>>, CallbackFailure> {
        super::super::data::item_info::ItemInfo::initialize_class()?;
        let mut info = super::super::data::workspace_item_info::WorkspaceItemInfo::new_deferred(
            native_process_priority_client::my_user_handle(), crate::icons::bitmap_info::BitmapInfo::low_res_info)?;
        info.intent = Some(native_intent_sdk::Intent::new()?);
        let user=self.original_user.as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let retired=info.icon_info.info.set_user(super::super::data::item_info::ItemUser::new(user)?);drop(retired);
        info.icon_info.info.item_type = self.item_type;
        info.icon_info.info.title = Some(self.title()?);
        let info = Arc::new(Mutex::new(info));
        if !self.load_icon(info.clone())? {
            let user = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user;
            let bitmap = self.app.icon_cache().default_icon(user)?;
            let retired = std::mem::replace(&mut info.lock().unwrap_or_else(
                std::sync::PoisonError::into_inner).icon_info.bitmap, bitmap);
            drop(retired);
        }
        Ok(info)
    }
    pub fn get_app_shortcut_info(&mut self, intent: &native_intent_sdk::Intent,
        allow_missing_target: bool, low_res: bool, load_icon: bool)
        -> Result<Option<Arc<Mutex<super::super::data::workspace_item_info::WorkspaceItemInfo>>>, CallbackFailure> {
        let Some(user) = self.user else {
            debug("Null user found in getShortcutInfo")?;
            return Ok(None);
        };
        let Some(component) = intent.get_component()? else {
            debug("Missing component found in getShortcutInfo")?;
            return Ok(None);
        };
        // This is the original constructor/mutation order, not a factory with
        // launch flags or a resolver-side reconstruction of the stored Intent.
        let launch = native_intent_sdk::Intent::new_action_data(
            Some(&"android.intent.action.MAIN".to_utf16_vec()), None)?;
        launch.add_category(Some(&"android.intent.category.LAUNCHER".to_utf16_vec()))?;
        launch.set_component(Some(&component))?;
        let application = self.app.application_context().rooted()?;
        let manager = native_context_sdk::Context::from(&application).launcher_apps()?;
        self.activity_info = manager.resolve_activity(Some(&launch), Some(user))?;
        if self.activity_info.is_none() && !allow_missing_target {
            let mut message = "Missing activity found in getShortcutInfo: ".to_utf16_vec();
            message.extend(component.diagnostic_text()?);
            native_log_output::debug_nullable(native_log_output::MAIN,
                Some(&"LoaderCursor".to_utf16_vec()), Some(&message))?;
            return Ok(None);
        }
        super::super::data::item_info::ItemInfo::initialize_class()?;
        let mut info = super::super::data::workspace_item_info::WorkspaceItemInfo::new_deferred(
            native_process_priority_client::my_user_handle(), crate::icons::bitmap_info::BitmapInfo::low_res_info)?;
        info.icon_info.info.item_type = crate::launcher_settings::ITEM_TYPE_APPLICATION;
        let original_user=self.original_user.as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let retired=info.icon_info.info.set_user(super::super::data::item_info::ItemUser::new(original_user)?);drop(retired);
        info.intent = Some(launch);
        let info = Arc::new(Mutex::new(info));
        if load_icon {
            self.app.icon_cache().get_title_and_icon_for_workspace_activity(&info, self.activity_info.as_ref(), low_res)?;
            let bitmap = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.bitmap.clone();
            if self.app.icon_cache().is_default_icon(&bitmap, user)? { self.load_icon(info.clone())?; }
        }
        if let Some(activity) = self.activity_info.as_ref() {
            super::super::data::app_info::AppInfo::update_runtime_flags_for_workspace_item(&info,activity)?;
        }
        let empty = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title
            .as_ref().map_or(true, Vec::is_empty);
        if empty {
            let title = if load_icon { self.title()? } else { Vec::new() };
            info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title = Some(title);
        }
        let title = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title.clone();
        let description = self.app.icon_cache().user_badged_label(title.as_deref(), user)?;
        info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.content_description = description;
        Ok(Some(info))
    }
    pub fn updater(&self)->Result<crate::util::content_writer::ContentWriter,CallbackFailure>{
        let params=crate::util::content_writer::CommitParams{
            controller:self.app.model().model_db_controller().clone(),
            selection:"_id= ?".to_utf16_vec(),
            arguments:vec![self.id.to_string().to_utf16_vec()],
        };
        crate::util::content_writer::ContentWriter::new(Some(params))
    }
    pub fn get_restored_item_info(&self,intent:&native_intent_sdk::Intent)
        ->Result<Arc<Mutex<super::super::data::workspace_item_info::WorkspaceItemInfo>>,CallbackFailure>{
        use super::super::data::workspace_item_info::{WorkspaceItemInfo,FLAG_RESTORED_ICON,FLAG_AUTOINSTALL_ICON};
        super::super::data::item_info::ItemInfo::initialize_class()?;
        let mut info=WorkspaceItemInfo::new_deferred(native_process_priority_client::my_user_handle(),
            crate::icons::bitmap_info::BitmapInfo::low_res_info)?;
        let user=self.original_user.as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let retired=info.icon_info.info.set_user(super::super::data::item_info::ItemUser::new(user)?);drop(retired);
        info.intent=Some(intent.clone());
        let info=Arc::new(Mutex::new(info));
        if !self.load_icon(info.clone())?{
            self.app.icon_cache().get_title_and_icon(&ItemInfoRef::Workspace(info.clone()),false)?;
        }
        if self.has_restore_flag(FLAG_RESTORED_ICON){
            let title=self.title()?;
            if !title.is_empty(){
                let title=crate::utilities::Utilities::trim(Some(&title))?;
                info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title=Some(title);
            }
        }else if self.has_restore_flag(FLAG_AUTOINSTALL_ICON){
            let empty=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title.as_ref().map_or(true,Vec::is_empty);
            if empty{let title=self.title()?;info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.title=Some(title);}
        }else{
            return Err(native_throwable_sdk::illegal_argument_declared_message("java.security.InvalidParameterException",
                Some(&format!("Invalid restoreType {}",self.restore_flag).to_utf16_vec())));
        }
        let (title,user)={let info=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (info.icon_info.info.title.clone(),info.icon_info.info.user)};
        let description=self.app.icon_cache().user_badged_label(title.as_deref(),user)?;
        {let mut fields=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.icon_info.info.content_description=description;
            fields.icon_info.info.item_type=self.item_type;
            fields.status=self.restore_flag;}
        Ok(info)
    }
    pub fn check_and_add_item(&mut self, item: ItemInfoRef,
        data_model: &super::super::bg_data_model::BgDataModel,
        logger:Option<&super::super::loader_memory_logger::LoaderMemoryLogger>) -> Result<(), CallbackFailure> {
        if item.read(|item| item.item_type) == crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT {
            // Original ShortcutKey.fromItemInfo is evaluated BEFORE placement.
            // Its selected reader is paired with ShortcutRequest, not inferred
            // from the absence of widgets in the restored database.
            let intent=match &item {
                ItemInfoRef::Workspace(info)=>info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone(),
                ItemInfoRef::App(info)=>info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone(),
                _=>None,
            };
            crate::shortcuts::shortcut_key::ShortcutKey::from_intent(intent.as_ref(),item.read(|info|info.user))?;
        }
        if self.check_item_placement(&item)? {
            data_model.add_loaded_item(item, native_process_priority_client::my_user_handle(),logger)
        } else { self.mark_deleted("Item position overlap") }
    }
    pub fn check_item_placement(&mut self, item: &ItemInfoRef) -> Result<bool, CallbackFailure> {
        use crate::launcher_settings::{CONTAINER_DESKTOP, CONTAINER_HOTSEAT};
        let container_index = item.read(|item| item.screen_id);
        if item.read(|item| item.container) == CONTAINER_HOTSEAT {
            let occupancy = self.occupied.get_mut(&CONTAINER_HOTSEAT);
            let hotseat_count = self.app.invariant_device_profile().fields().num_database_hotseat_icons;
            let screen = item.read(|item| item.screen_id);
            if screen >= hotseat_count {
                let mut message = "Error loading shortcut ".to_utf16_vec();
                message.extend(item.diagnostic_text()?);
                message.extend(format!(" into hotseat position {}, position out of bounds: (0 to {})",
                    item.read(|item| item.screen_id), hotseat_count.wrapping_sub(1)).encode_utf16());
                placement_error(&message)?;
                return Ok(false);
            }
            if let Some(occupancy) = occupancy {
                if occupancy.cell(screen, 0)? {
                    let mut message = "Error loading shortcut into hotseat ".to_utf16_vec();
                    message.extend(item.diagnostic_text()?);
                    message.extend(format!(" into position ({}:{},{}) already occupied",
                        item.read(|item| item.screen_id), item.read(|item| item.cell_x),
                        item.read(|item| item.cell_y)).encode_utf16());
                    placement_error(&message)?;
                    return Ok(false);
                }
                occupancy
                    .set_cell(item.read(|item| item.screen_id), 0, true)?;
                return Ok(true);
            }
            let mut occupancy = GridOccupancy::new(hotseat_count, 1)?;
            occupancy.set_cell(item.read(|item| item.screen_id), 0, true)?;
            self.put_occupancy(CONTAINER_HOTSEAT,occupancy)?;
            return Ok(true);
        } else if item.read(|item| item.container) != CONTAINER_DESKTOP { return Ok(true); }
        let count_x = self.app.invariant_device_profile().fields().num_columns;
        let count_y = self.app.invariant_device_profile().fields().num_rows;
        if item.read(|item| item.container == CONTAINER_DESKTOP && item.cell_x < 0)
            || item.read(|item| item.cell_y < 0)
            || item.read(|item| item.cell_x.wrapping_add(item.span_x)) > count_x
            || item.read(|item| item.cell_y.wrapping_add(item.span_y)) > count_y {
            let mut message = "Error loading shortcut ".to_utf16_vec();
            message.extend(item.diagnostic_text()?);
            message.extend(format!(" into cell ({}-{}:{},{}) out of screen bounds ( {}x{})", container_index,
                item.read(|item| item.screen_id), item.read(|item| item.cell_x), item.read(|item| item.cell_y),
                count_x, count_y).encode_utf16());
            placement_error(&message)?;
            return Ok(false);
        }
        let screen_id = item.read(|item| item.screen_id);
        if !self.occupied.contains_key(&screen_id) {
            let mut screen = GridOccupancy::new(count_x.wrapping_add(1), count_y.wrapping_add(1))?;
            if screen_id == 0 && crate::config::feature_flags::QSB_ON_FIRST_SCREEN {
                screen.mark_cells(0, 0, self.app.invariant_device_profile().fields().num_search_container_columns, 1, true);
            }
            self.put_occupancy(screen_id,screen)?;
        }
        let occupancy=self.occupied.get_mut(&item.read(|item| item.screen_id))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (x, y, sx, sy) = item.read(|item| (item.cell_x, item.cell_y, item.span_x, item.span_y));
        if occupancy
            .is_region_vacant(x, y, sx, sy) {
            let (x, y, sx, sy) = item.read(|item| (item.cell_x, item.cell_y, item.span_x, item.span_y));
            occupancy
                .mark_cells(x, y, sx, sy, true);
            Ok(true)
        } else {
            let mut message = "Error loading shortcut ".to_utf16_vec();
            message.extend(item.diagnostic_text()?);
            // The second cellX (not cellY) is deliberate: original Java text.
            message.extend(format!(" into cell ({}-{}:{},{},{},{}) already occupied", container_index,
                item.read(|item| item.screen_id), item.read(|item| item.cell_x), item.read(|item| item.cell_x),
                item.read(|item| item.span_x), item.read(|item| item.span_y)).encode_utf16());
            placement_error(&message)?;
            Ok(false)
        }
    }
    fn put_occupancy(&mut self, index: i32, grid: GridOccupancy) -> Result<(), CallbackFailure> {
        if !self.occupied.contains_key(&index) {
            self.occupied.try_reserve(1)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        self.occupied.insert(index, grid);
        Ok(())
    }
}
fn placement_error(message: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"LoaderCursor".to_utf16_vec()), Some(message)).map(|_| ())
}
fn debug(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::debug_nullable(native_log_output::MAIN,
        Some(&"LoaderCursor".to_utf16_vec()),
        Some(&message.to_utf16_vec())).map(|_| ())
}
