// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LoaderCursor's same cursor, per-row prefix and restore/delete sets.
//! All cursor calls remain on the original Framework SQLiteCursor. No row DTO
//! or eager scan substitutes for its move/get/close lifecycle.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{data::item_info_ref::ItemInfoRef, user_manager_state::UserManagerState};
use crate::{launcher_app_state::LauncherAppState, logging::file_log::FileLog,
    util::{grid_occupancy::GridOccupancy,int_array::IntArray}};
use native_database_cursor_client::{Cursor, CursorError};
use native_handler_runtime::CallbackFailure;
use std::{collections::HashMap, sync::Arc};
#[path="loader_cursor_loading.rs"] mod loading;

struct Columns {
    icon: i32, title: i32, id: i32, container: i32, item_type: i32,
    screen: i32, cell_x: i32, cell_y: i32, profile_id: i32, restored: i32,
    intent: i32, app_widget_id: i32, app_widget_provider: i32,
    span_x: i32, span_y: i32, rank: i32, options: i32, app_widget_source: i32,
}
pub struct LoaderCursor {
    cursor: Cursor,
    app: Arc<LauncherAppState>,
    all_users: Arc<std::sync::Mutex<HashMap<i64, native_user_handle_sdk::UserHandle>>>,
    columns: Columns,
    items_to_remove: IntArray,
    restored_rows: IntArray,
    occupied: HashMap<i32, GridOccupancy>,
    // Actual LauncherActivityInfo SDK object, reset only after a successful
    // move, before the original common field prefix is read.
    activity_info: Option<native_context_sdk::LauncherActivityInfo>,
    pub serial_number: i64,
    pub user: Option<i32>,
    // Same canonical LongSparseArray value as the original LoaderCursor.user.
    // The public integer above is only its existing immutable key projection.
    original_user: Option<native_user_handle_sdk::UserHandle>,
    pub id: i32,
    pub container: i32,
    pub item_type: i32,
    pub restore_flag: i32,
}
impl LoaderCursor {
    pub fn new(cursor: Cursor, app: Arc<LauncherAppState>, users: &UserManagerState)
        -> Result<Self, CallbackFailure> {
        // Original field initializers precede the constructor body/column reads.
        // Both IntArray allocations retain their original capacity/failure prefix.
        let items_to_remove=IntArray::new()?;
        let restored_rows=IntArray::new()?;
        let mut occupied = HashMap::new();
        occupied.try_reserve(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        // This retains the map before the caller populates it.
        let all_users = users.all_users.clone();
        let column = |name: &str| cursor.column_index_or_throw(
            &name.to_utf16_vec()).map_err(CursorError::into_callback_failure);
        let columns = Columns {
            icon: column("icon")?, title: column("title")?,
            id: column("_id")?, container: column("container")?,
            item_type: column("itemType")?, screen: column("screen")?,
            cell_x: column("cellX")?, cell_y: column("cellY")?,
            profile_id: column("profileId")?, restored: column("restored")?,
            intent: column("intent")?, app_widget_id: column("appWidgetId")?,
            app_widget_provider: column("appWidgetProvider")?, span_x: column("spanX")?,
            span_y: column("spanY")?, rank: column("rank")?, options: column("options")?,
            app_widget_source: column("appWidgetSource")?,
        };
        Ok(Self { cursor, app, all_users, columns, items_to_remove,
            restored_rows, occupied, activity_info: None,
            serial_number: 0, user: None, original_user: None, id: 0, container: 0, item_type: 0, restore_flag: 0 })
    }
    pub fn cursor(&self) -> &Cursor { &self.cursor }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        self.cursor.close().map_err(CursorError::into_callback_failure)
    }
    pub fn move_to_next(&mut self) -> Result<bool, CallbackFailure> {
        let result = self.cursor.move_to_next().map_err(CursorError::into_callback_failure)?;
        if result {
            self.activity_info = None;
            self.item_type = self.int(self.columns.item_type)?;
            self.container = self.int(self.columns.container)?;
            self.id = self.int(self.columns.id)?;
            // The original deliberately uses getInt, then widens to long.
            self.serial_number = i64::from(self.int(self.columns.profile_id)?);
            let original_user = self.all_users.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&self.serial_number).cloned();
            let identifier = original_user.as_ref().map(|user|user.identifier()).transpose()?;
            let retired = std::mem::replace(&mut self.original_user, original_user);
            self.user = identifier;
            drop(retired);
            self.restore_flag = self.int(self.columns.restored)?;
        }
        Ok(result)
    }
    fn int(&self, column: i32) -> Result<i32, CallbackFailure> {
        self.cursor.int(column).map_err(CursorError::into_callback_failure)
    }
    pub fn intent_description(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.cursor.string(self.columns.intent).map_err(CursorError::into_callback_failure)
    }
    pub fn parse_intent(&self) -> Result<Option<native_intent_sdk::Intent>, CallbackFailure> {
        let description = self.intent_description()?;
        let Some(description) = description.filter(|value| !value.is_empty()) else { return Ok(None); };
        match native_intent_sdk::Intent::parse_uri(Some(&description), 0) {
            Ok(intent) => Ok(Some(intent)),
            Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::UriSyntax) => {
                native_log_output::error_nullable(native_log_output::MAIN,
                    Some(&"LoaderCursor".to_utf16_vec()),
                    Some(&"Error parsing Intent".to_utf16_vec()))?;
                Ok(None)
            },
            Err(cause) => Err(cause),
        }
    }
    pub fn title(&self) -> Result<Vec<u16>, CallbackFailure> {
        let title = self.cursor.string(self.columns.title).map_err(CursorError::into_callback_failure)?;
        crate::utilities::Utilities::trim(title.as_deref())
    }
    pub fn untrimmed_title(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.cursor.string(self.columns.title).map_err(CursorError::into_callback_failure)
    }
    pub fn icon_blob(&self) -> Result<Option<Vec<u8>>, CallbackFailure> {
        self.cursor.blob(self.columns.icon).map_err(CursorError::into_callback_failure)
    }
    pub fn app_widget_id(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.app_widget_id) }
    pub fn app_widget_provider(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.cursor.string(self.columns.app_widget_provider).map_err(CursorError::into_callback_failure)
    }
    pub fn span_x(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.span_x) }
    pub fn span_y(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.span_y) }
    pub fn rank(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.rank) }
    pub fn options(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.options) }
    pub fn app_widget_source(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.app_widget_source) }
    pub fn screen(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.screen) }
    pub fn row_container(&self) -> Result<i32, CallbackFailure> { self.int(self.columns.container) }
    pub fn has_restore_flag(&self, mask: i32) -> bool { self.restore_flag & mask != 0 }
    pub fn is_on_workspace_or_hotseat(&self) -> bool {
        self.container == crate::launcher_settings::CONTAINER_DESKTOP
            || self.container == crate::launcher_settings::CONTAINER_HOTSEAT
    }
    pub fn mark_deleted(&mut self, reason: &str) -> Result<(), CallbackFailure> {
        self.mark_deleted_units(&reason.to_utf16_vec())
    }
    pub fn mark_deleted_units(&mut self,reason:&[u16])->Result<(),CallbackFailure>{
        FileLog::e_units(self.app.application_context(),"LoaderCursor",reason)?;
        self.items_to_remove.add(self.items_to_remove.size(),self.id)
    }
    pub fn mark_restored(&mut self)->Result<(),CallbackFailure> {
        if self.restore_flag != 0 {
            self.restored_rows.add(self.restored_rows.size(),self.id)?;
            self.restore_flag = 0;
        }
        Ok(())
    }
    pub fn commit_deleted(&self) -> Result<bool, CallbackFailure> {
        if self.items_to_remove.size()<=0 { return Ok(false); }
        let selection = crate::utilities::Utilities::create_db_selection_query("_id", &self.items_to_remove)?;
        self.app.model().model_db_controller().delete(
            &crate::launcher_settings::TABLE.to_utf16_vec(), Some(&selection), &[])?;
        Ok(true)
    }
    pub fn commit_restored_items(&self) -> Result<(), CallbackFailure> {
        if self.restored_rows.size()>0 {
            let values = native_content_values_client::ContentValues::new()?;
            values.put_integer(Some(&"restored".to_utf16_vec()), Some(0))?;
            let selection = crate::utilities::Utilities::create_db_selection_query("_id", &self.restored_rows)?;
            self.app.model().model_db_controller().update(
                &crate::launcher_settings::TABLE.to_utf16_vec(), Some(&values), Some(&selection), &[])?;
        }
        Ok(())
    }
    pub fn apply_common_properties(&self, item: &ItemInfoRef) -> Result<(), CallbackFailure> {
        item.write(|item| { item.id = self.id; item.container = self.container; });
        let screen = self.int(self.columns.screen)?;
        item.write(|item| item.screen_id = screen);
        let cell_x = self.int(self.columns.cell_x)?;
        item.write(|item| item.cell_x = cell_x);
        let cell_y = self.int(self.columns.cell_y)?;
        item.write(|item| item.cell_y = cell_y);
        Ok(())
    }
}
