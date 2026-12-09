// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HotseatRestoreHelper.restoreBackup on the Launcher model executor.
use crate::{launcher::Launcher, launcher_app_state::LauncherAppState};
use native_handler_runtime::CallbackFailure;
use crate::util::looper_executor::Runnable;
use std::rc::Rc;
type Result<T>=std::result::Result<T,CallbackFailure>;

pub fn restore_backup(launcher: &Rc<Launcher>) -> Result<()> {
    let source = launcher.activity_source()?.rooted_shared()?;
    let fields = crate::image::class_fields()?;
    let context = launcher.application_context();
    let executor = fields.executors(context)?.model.clone();
    let app = fields.launcher_app_state(context)?;
    executor.execute(Runnable::new(move || restore_on_model(&app)), &source)
}

fn restore_on_model(app: &LauncherAppState) -> Result<()> {
    use crate::launcher_settings::HYBRID_HOTSEAT_BACKUP_TABLE;
    use crate::model::grid_backup_table::restore_hotseat_backup;
    use crate::provider::launcher_db_utils::table_exists;

    // LauncherProvider delegates this transaction to the same controller.
    let model = app.model();
    let controller = model.model_db_controller();
    let transaction = controller.new_transaction()?;
    let body = (|| {
        let database = transaction.database();
        if !table_exists(database, HYBRID_HOTSEAT_BACKUP_TABLE)? {
            return Ok(());
        }
        restore_hotseat_backup(database, controller)?;
        transaction.commit()?;
        model.force_reload()
    })();
    crate::util::io_utils::finish_resource(body, transaction.close())
}
