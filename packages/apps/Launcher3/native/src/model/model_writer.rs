// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ModelWriter constructor and its selected Launcher-owned fields.
//! DB mutations stay in this original model owner; the UI does not duplicate
//! a writer or eagerly enqueue writes while selecting its DeviceProfile.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{bg_data_model::{BgDataModel, Callbacks},
    data::{item_info_ref::ItemInfoRef, workspace_item_info::WorkspaceItemInfo}};
use crate::{celllayout::cell_pos_mapper::CellPosMapper, launcher_model::LauncherModel,
    util::looper_executor::{LooperExecutor, Runnable}};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

pub struct ModelWriter {
    context: InwardApplicationContext,
    // The owning Launcher/task supplies the original external Application root.
    // The model's inward mApp relation must not become an APP-static ARC cycle.
    model: Weak<LauncherModel>,
    data_model: Arc<BgDataModel>,
    ui_executor: LooperExecutor,
    owner: Option<Arc<dyn Callbacks>>,
    has_vertical_hotseat: bool,
    verify_changes: bool,
    delete_runnables: Mutex<Vec<Runnable>>,
    preparing_to_undo: Mutex<bool>,
    cell_pos_mapper: Arc<CellPosMapper>,
}
impl ModelWriter {
    pub(crate) fn new(context: InwardApplicationContext, model: &Arc<LauncherModel>,
        data_model: Arc<BgDataModel>, has_vertical_hotseat: bool, verify_changes: bool,
        cell_pos_mapper: Arc<CellPosMapper>, owner: Option<Arc<dyn Callbacks>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let ui_executor = crate::image::class_fields()?.executors(&context)?.main.clone();
        Ok(Arc::new(Self { context, model: Arc::downgrade(model), data_model,
            ui_executor, owner, has_vertical_hotseat, verify_changes,
            delete_runnables: Mutex::new(Vec::new()), preparing_to_undo: Mutex::new(false),
            cell_pos_mapper }))
    }

    /// Original updateItemInfoProps stores the mapped position on the SAME
    /// ItemInfo. Only hotseat screen numbering uses the selected orientation.
    pub(crate) fn update_item_info_props(&self, item: &ItemInfoRef, container: i32,
        screen_id: i32, cell_x: i32, cell_y: i32) -> Result<(), CallbackFailure> {
        let position = self.cell_pos_mapper.map_presenter_to_model(
            cell_x, cell_y, screen_id, container);
        item.write(|item| {
            item.container = container;
            item.cell_x = position.cell_x;
            item.cell_y = position.cell_y;
        });
        let mapped_screen = if container == crate::launcher_settings::CONTAINER_HOTSEAT {
            if self.has_vertical_hotseat {
                crate::image::class_fields()?.invariant_device_profile(&self.context)?
                    .fields().num_database_hotseat_icons.wrapping_sub(cell_y).wrapping_sub(1)
            } else { cell_x }
        } else { position.screen_id };
        item.write(|item| item.screen_id = mapped_screen);
        Ok(())
    }

    pub(crate) fn drop_shortcut(&self, item: &Arc<Mutex<WorkspaceItemInfo>>, add: bool,
        screen: i32, x: i32, y: i32) -> Result<(), CallbackFailure> {
        use crate::launcher_settings::{CONTAINER_DESKTOP, TABLE};
        use native_content_values_client::ContentValues;
        use native_sqlite_runtime_client::DatabaseError;

        let position = self.cell_pos_mapper.map_presenter_to_model(x, y, screen, CONTAINER_DESKTOP);
        let (info, intent) = {
            let item = item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (item.icon_info.info.clone(), item.intent.clone())
        };
        let source = self.task_source()?;
        let model = self.model.clone();
        let runnable = Runnable::new(move || {
            let model = original_model(&model)?;
            let controller = model.model_db_controller();
            let transaction = controller.new_transaction()?;
            let body = (|| {
                let table = TABLE.to_utf16_vec();
                let screen = position.screen_id;
                let x = position.cell_x;
                let y = position.cell_y;
                // Recheck on the MODEL thread before writing. A drop cannot
                // overwrite an item placed after the UI checked the grid.
                let query = format!("SELECT count(*) FROM {TABLE} WHERE container={CONTAINER_DESKTOP} \
                    AND screen={screen} AND cellX<={x} AND cellX+spanX>{x} \
                    AND cellY<={y} AND cellY+spanY>{y}").to_utf16_vec();
                if transaction.database().long_for_query(&query, &[])
                    .map_err(DatabaseError::into_callback_failure)? != 0
                {
                    return Ok(false);
                }
                let values = ContentValues::new()?;
                for (key, value) in [("container", CONTAINER_DESKTOP), ("screen", screen),
                    ("cellX", x), ("cellY", y)]
                {
                    values.put_integer(Some(&key.to_utf16_vec()), Some(value))?;
                }
                let changed = if add {
                    let id = controller.generate_new_item_id()?;
                    for (key, value) in [("_id", id), ("itemType", info.item_type),
                        ("spanX", info.span_x), ("spanY", info.span_y), ("rank", 0)]
                    {
                        values.put_integer(Some(&key.to_utf16_vec()), Some(value))?;
                    }
                    values.put_long(Some(&"profileId".to_utf16_vec()),
                        Some(controller.serial_number_for_user(info.user)?))?;
                    values.put_string(Some(&"title".to_utf16_vec()), info.title.as_deref())?;
                    let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    values.put_string(Some(&"intent".to_utf16_vec()), Some(&intent.to_uri(0)?))?;
                    controller.insert(&table, Some(&values))? >= 0
                } else {
                    let selection = format!("_id={} AND container={} AND screen={} AND cellX={} AND cellY={}",
                        info.id, info.container, info.screen_id, info.cell_x, info.cell_y).to_utf16_vec();
                    controller.update(&table, Some(&values), Some(&selection), &[])? == 1
                };
                if changed { transaction.commit()?; }
                Ok(changed)
            })();
            if crate::util::io_utils::finish_resource(body, transaction.close())? {
                model.force_reload()?;
            }
            Ok(())
        });
        crate::image::class_fields()?.executors(&self.context)?.model.execute(runnable, &source)
    }

    /// Original collision-deletion sender. The model controller owns the row deletion.
    pub fn delete_item_from_database(&self, item: &ItemInfoRef, reason: &[u16])
        -> Result<(), CallbackFailure> {
        let start_id = self.data_model.last_bind_id_unmonitored();
        let mut text = "removing items from db ".to_utf16_vec();
        if item.target_component()?.is_some() {
            let component = item.target_component()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            text.extend(component.package_name()?);
        }
        text.extend(". Reason: [".encode_utf16());
        if reason.is_empty() { text.extend("unknown".encode_utf16()); }
        else { text.extend_from_slice(reason); }
        text.push(b']' as u16);
        crate::logging::file_log::FileLog::d_units(&self.context,"ModelWriter",&text)?;

        if let Some(owner) = self.owner.as_ref() {
            let source = owner.activity_source()?;
            let owner = owner.clone();
            let model = self.model.clone();
            let matcher = crate::util::item_info_matcher::ItemInfoMatcher::of_items(&[item.clone()]);
            self.ui_executor.execute(Runnable::new(move || {
                let model = original_model(&model)?;
                let callbacks = model.get_callbacks()?;
                for callback in callbacks.iter() {
                    if !std::ptr::eq(Arc::as_ptr(callback).cast::<()>(),Arc::as_ptr(&owner).cast::<()>()) {
                        callback.bind_workspace_components_removed(&matcher)?;
                    }
                }
                Ok(())
            }), &source)?;
        }

        let source = self.task_source()?;
        let context = self.context.clone();
        let item = item.clone();
        let data = self.data_model.clone();
        let model = self.model.clone();
        let ui = self.ui_executor.clone();
        let verify = self.verify_changes;
        // Pending undo closures retain the original inward owner, not an
        // outward Activity source that would root Writer -> pending Runnable
        // -> Activity -> Writer. Accepted executor work owns its source outside
        // the fields, through Runtime retirement/release RETURN.
        let verify_owner = self.owner.clone();
        let runnable = Runnable::new(move || {
            let application = context.rooted()?;
            let model_object = original_model(&model)?;
            let selection = format!("_id={}", item.id()).to_utf16_vec();
            model_object.model_db_controller().delete(
                &crate::launcher_settings::TABLE.to_utf16_vec(), Some(&selection), &[])?;
            data.remove_item(&item)?;
            if !verify { return Ok(()); }
            if !model_object.has_callbacks() { return Ok(()); }
            let execute_id = data.last_bind_id_unmonitored();
            let data = data.clone();
            let model = model.clone();
            let verify_source = match verify_owner.as_ref() {
                Some(owner) => owner.activity_source()?,
                None => application.shared_application_reference(),
            };
            ui.post(Runnable::new(move || {
                let current_id = data.last_bind_id_unmonitored();
                if current_id > execute_id || execute_id == start_id { return Ok(()); }
                original_model(&model)?.rebind_callbacks()
            }), &verify_source)
        });
        if *self.preparing_to_undo.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            self.delete_runnables.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(runnable);
            Ok(())
        } else {
            crate::image::class_fields()?.executors(&self.context)?.model.execute(runnable,&source)
        }
    }
    fn task_source(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        match self.owner.as_ref() {
            Some(owner) => owner.activity_source(),
            None => Ok(self.context.rooted()?.shared_application_reference()),
        }
    }
}
fn original_model(model: &Weak<LauncherModel>) -> Result<Arc<LauncherModel>,CallbackFailure> {
    model.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedModelRoot))
}
#[derive(Debug)]
struct UnpairedModelRoot;
impl std::fmt::Display for UnpairedModelRoot {
    fn fmt(&self, out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        out.write_str("NativeBoundary: ModelWriter's original Application/model root retired")
    }
}
impl std::error::Error for UnpairedModelRoot {}
