// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ModelDbController's lazy, synchronized helper creation and query.
//! DB name comes from the same live IDP; no preflight name/grid is hardcoded.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::database_helper::DatabaseHelper;
use crate::launcher_prefs::{backed_up_item, Change, Item};
use native_application_client::InwardApplicationContext;
use native_database_cursor_client::Cursor;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_sqlite_runtime_client::{Database,DatabaseError};
use std::sync::{Arc,Mutex,MutexGuard};

/// Holding table:
/// - context / backedge / same Application and preferences / controller retirement.
/// - helper / member / the one original database helper / controller retirement or replacement.
/// The helper Mutex only protects publication; SQLite owns the transaction/session locks.
pub struct ModelDbController {
    context:InwardApplicationContext,
    monitor:Monitor,
    helper:Mutex<Option<Arc<DatabaseHelper>>>,
}
impl ModelDbController {
    pub fn new(context:InwardApplicationContext)->Arc<Self>{
        Arc::new(Self{context,monitor:Monitor::new(),helper:Mutex::new(None)})
    }
    fn create_db_if_not_exists(&self)->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        if lock(&self.helper).is_none(){
            let helper=self.create_database_helper(false)?;
            let previous=lock(&self.helper).replace(helper);
            drop(previous);
            // Assignment precedes restoreIfNeeded. A restore failure leaves
            // this exact helper published; the next call does not retry it.
            let prefs=crate::image::class_fields()?.launcher_prefs(&self.context)?;
            if prefs.has(&crate::launcher_prefs::RESTORE_DEVICE)? {
                return Err(CallbackFailure::new(UnpairedRestorePending));
            }
        }
        Ok(())
    }
    fn original_helper(&self)->Arc<DatabaseHelper>{
        lock(&self.helper).as_ref().expect("original successful createDbIfNotExists").clone()
    }
    fn create_database_helper(&self,for_migration:bool)->Result<Arc<DatabaseHelper>,CallbackFailure>{
        let idp=crate::image::class_fields()?.invariant_device_profile(&self.context)?;
        let name=idp.fields().db_file.clone();
        let on_empty:super::database_helper::EmptyDbCallback=if for_migration {Arc::new(||Ok(()))}
            else {
                let context=self.context.clone();let name=name.clone();
                Arc::new(move||{
                    let item=empty_database_created_key(name.as_deref())?;
                    crate::image::class_fields()?.launcher_prefs(&context)?
                        .put_sync(&[Change::Boolean(&item,true)])
                })
            };
        let context=self.context.clone();
        let user_serial=Arc::new(move|user|crate::image::class_fields()?.user_cache(&context)?
            .serial_number_for_user(user));
        let helper=DatabaseHelper::new(self.context.clone(),name,user_serial,on_empty)?;
        if !table_exists(&helper.readable()?,crate::launcher_settings::TABLE)? {
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&"LauncherProvider".to_utf16_vec()),
                Some(&"Tables are missing after onCreate has been called. Trying to recreate".to_utf16_vec()))?;
            crate::launcher_settings::add_table_to_db(&helper.writable()?,
                self.serial_number_for_user(native_process_priority_client::my_user_handle())?,true,
                crate::launcher_settings::TABLE).map_err(DatabaseError::into_callback_failure)?;
        }
        helper.set_hotseat_restore_table_exists(table_exists(&helper.readable()?,
            crate::launcher_settings::HYBRID_HOTSEAT_BACKUP_TABLE)?);
        helper.init_ids()?;
        Ok(helper)
    }
    pub fn db(&self)->Result<Database,CallbackFailure>{
        self.create_db_if_not_exists()?;
        self.original_helper().writable()
    }
    pub fn new_transaction(&self)
        ->Result<crate::provider::launcher_db_utils::SQLiteTransaction,CallbackFailure>{
        self.create_db_if_not_exists()?;
        crate::provider::launcher_db_utils::SQLiteTransaction::new(self.original_helper().writable()?)
    }
    pub fn generate_new_item_id(&self)->Result<i32,CallbackFailure>{
        self.create_db_if_not_exists()?;
        self.original_helper().generate_new_item_id()
    }
    pub fn new_screen_id(&self)->Result<i32,CallbackFailure>{
        self.create_db_if_not_exists()?;
        self.original_helper().new_screen_id()
    }
    pub fn insert(&self,table:&[u16],values:Option<&native_content_values_client::ContentValues>)
        ->Result<i32,CallbackFailure>{
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        let database=helper.writable()?;
        add_modified_time(values)?;
        let row_id=helper.db_insert_and_check(&database,table,values)?;
        if row_id>=0{helper.on_add_or_delete_op(&database)?;}
        Ok(row_id)
    }
    pub fn bulk_insert(&self,table:&[u16],values:Option<&[Option<native_content_values_client::ContentValues>]>)
        ->Result<i32,CallbackFailure>{
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        let database=helper.writable()?;
        let transaction=crate::provider::launcher_db_utils::SQLiteTransaction::new(database.clone())?;
        let body=(||{
            let values=values.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for value in values{
                add_modified_time(value.as_ref())?;
                if helper.db_insert_and_check(&database,table,value.as_ref())?<0{return Ok(0);}
            }
            helper.on_add_or_delete_op(&database)?;
            transaction.commit()?;
            Ok(values.len() as i32)
        })();
        crate::util::io_utils::finish_resource(body,transaction.close())
    }
    pub fn delete(&self,table:&[u16],selection:Option<&[u16]>,arguments:&[Option<&[u16]>])
        ->Result<i32,CallbackFailure>{
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        let database=helper.writable()?;
        // Same underlying IPCThreadState TLS as the original Binder native
        // getter. On the actual Loader worker this reports this process PID.
        if binder::ThreadState::get_calling_pid()!=unsafe{libc::getpid()}{
            // Only the selected same-process Loader consumer is paired here.
            // The external Provider path additionally needs the original
            // equalsIgnoreCase/ghost-Widget branch; it is not mapped to success
            // or made to silently skip that still-unpaired side effect.
            return Err(CallbackFailure::new(UnpairedExternalWidgetCleanup));
        }
        let count=database.delete(table,selection,arguments).map_err(DatabaseError::into_callback_failure)?;
        if count>0{helper.on_add_or_delete_op(&database)?;}
        Ok(count)
    }
    pub fn update(&self,table:&[u16],values:Option<&native_content_values_client::ContentValues>,
        selection:Option<&[u16]>,arguments:&[Option<&[u16]>])->Result<i32,CallbackFailure>{
        self.create_db_if_not_exists()?;
        add_modified_time(values)?;
        let database=self.original_helper().writable()?;
        database.update_content_values(table,values.expect("addModifiedTime checked same values"),selection,arguments)
            .map_err(DatabaseError::into_callback_failure)
    }
    pub fn migrate_grid_if_needed(&self)->Result<bool,CallbackFailure>{
        self.create_db_if_not_exists()?;
        let idp=crate::image::class_fields()?.invariant_device_profile(&self.context)?;
        let source=super::device_grid_state::DeviceGridState::from_context(&self.context)?;
        let destination=super::device_grid_state::DeviceGridState::from_idp(&idp);
        if destination.is_compatible(&source){return Ok(true);}
        let mut message="Migration is needed. destDeviceState: ".to_utf16_vec();
        message.extend(destination.diagnostic_text());
        message.extend(", srcDeviceState: ".encode_utf16());
        message.extend(source.diagnostic_text());
        native_log_output::info_nullable(native_log_output::MAIN,
            Some(&"GridSizeMigrationUtil".to_utf16_vec()),Some(&message))?;
        let helper=self.original_helper();
        if destination.db_file()==helper.database_name(){
            let mut message="migrateGridIfNeeded - target db is same as current: ".to_utf16_vec();
            match destination.db_file(){Some(name)=>message.extend_from_slice(name),None=>message.extend("null".encode_utf16())}
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&"LauncherProvider".to_utf16_vec()),Some(&message))?;
            return Ok(false);
        }
        // This is the original selected migration boundary, not a false
        // success or a forced current/preflight DB name. Full migration is
        // outside the restored schema32 path until its real predicate selects it.
        Err(CallbackFailure::new(UnpairedGridMigration))
    }
    /// Original deleteEmptyFolders: one query/delete transaction on the same
    /// database. It deliberately does not run onAddOrDeleteOp or notify/reload.
    /// The query Cursor closes before deletion; the transaction closes before
    /// the SQLException catch, including commit/endTransaction failures.
    pub fn delete_empty_folders(&self)->Result<crate::util::int_array::IntArray,CallbackFailure>{
        self.create_db_if_not_exists()?;
        let database=self.original_helper().writable()?;
        let result=(||{
            let transaction=crate::provider::launcher_db_utils::SQLiteTransaction::new(database.clone())?;
            let body=(||{
                let table=crate::launcher_settings::TABLE.to_utf16_vec();
                // Keep SQL NOT IN semantics, including NULL container values;
                // the in-memory model is not the database's authority.
                let selection=format!("itemType = {} AND _id NOT IN (SELECT container FROM {})",
                    crate::launcher_settings::ITEM_TYPE_FOLDER,crate::launcher_settings::TABLE).to_utf16_vec();
                let folders=crate::provider::launcher_db_utils::query_int_array(false,&database,
                    &table,&"_id".to_utf16_vec(),Some(&selection))?;
                if folders.size()!=0{
                    let selection=crate::utilities::Utilities::create_db_selection_query("_id",&folders)?;
                    database.delete(&table,Some(&selection),&[]).map_err(DatabaseError::into_callback_failure)?;
                }
                transaction.commit()?;
                Ok(folders)
            })();
            crate::util::io_utils::finish_resource(body,transaction.close())
        })();
        match result{
            Err(original) if matches!(native_throwable_sdk::catch_membership(&original),
                Some(native_throwable_sdk::CatchMembership::DatabaseException(class))
                    if native_sqlite_runtime_client::DatabaseExceptionClass::try_from_abi(i32::from(class))
                        .map_or(false,native_sqlite_runtime_client::DatabaseExceptionClass::is_sqlite_exception))=>{
                // Log.e(TAG, ex.getMessage(), ex): preserve a real nullable
                // message and this same exception, rather than its Display text.
                let throwable = native_throwable_sdk::failure_throwable(&original)
                    .ok_or_else(|| original.clone())?;
                throwable.with_message(|message| native_log_output::write_failure_throwable_nullable(
                    native_log_output::MAIN, 6, Some(&"LauncherProvider".to_utf16_vec()), message, &throwable,
                )).map_err(|error| match error {
                    native_throwable_sdk::ThrowableMessageError::ReadFailed(2) =>
                        native_throwable_sdk::out_of_memory_failure(),
                    _ => original.clone(),
                })??;
                crate::util::int_array::IntArray::new()
            },
            result=>result,
        }
    }
    pub fn load_default_favorites_if_necessary(&self)->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        let key=empty_database_created_key(helper.database_name())?;
        let fields = crate::image::class_fields()?;
        let prefs = fields.launcher_prefs(&self.context)?;
        let application = self.context.rooted()?;
        let context = native_context_sdk::Context::from(&application);
        let resources = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let demo_layout = resources.named_identifier("panther_demo_workspace", "xml", "com.android.launcher3")
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let demo_key = backed_up_item(format!("PANTHER_DEMO_WORKSPACE_SEEDED@{}",
            String::from_utf16_lossy(helper.database_name().unwrap_or_default())), false, false);
        if !prefs.get(&key)? {
            if demo_layout != 0 && !prefs.get(&demo_key)? {
                let db = helper.writable()?;
                let transaction = crate::provider::launcher_db_utils::SQLiteTransaction::new(db.clone())?;
                let body = (|| {
                    if db.long_for_query(&"SELECT EXISTS(SELECT 1 FROM favorites)".to_utf16_vec(), &[])
                        .map_err(DatabaseError::into_callback_failure)? == 0 {
                        let idp = fields.invariant_device_profile(&self.context)?;
                        let grid = idp.fields();
                        super::default_workspace::load(&context, &resources, demo_layout,
                            grid.num_columns, grid.num_rows, &helper, &db)?;
                    }
                    transaction.commit()
                })();
                crate::util::io_utils::finish_resource(body, transaction.close())?;
                prefs.put_sync(&[Change::Boolean(&demo_key, true)])?;
            }
            return Ok(());
        }
        native_log_output::debug_nullable(native_log_output::MAIN,
            Some(&"LauncherProvider".to_utf16_vec()),
            Some(&"loading default workspace".to_utf16_vec()))?;
        let holder = crate::widget::launcher_widget_holder::LauncherWidgetHolder::new_instance(&self.context)?;
        let body = (|| {
            use native_context_sdk::Error;
            let resolver = context.content_resolver().map_err(Error::into_callback_failure)?;
            let user = native_process_priority_client::my_user_handle();
            for name in ["launcher3.layout.provider.blob", "launcher3.layout.provider"] {
                if native_settings_app_sdk::secure_string_for_user(&resolver.resolver_client(), name, user)?
                    .is_some_and(|value| !value.is_empty()) {
                    return Err(CallbackFailure::new(UnpairedDefaultWorkspace));
                }
            }
            let manager = context.package_manager().map_err(Error::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let customization = native_intent_sdk::Intent::new_action(Some(
                &"android.autoinstalls.config.action.PLAY_AUTO_INSTALL".to_utf16_vec()))?;
            if !manager.query_broadcast_receiver_package_names(&customization, 0x0010_0000)?.is_empty() {
                return Err(CallbackFailure::new(UnpairedDefaultWorkspace));
            }
            let idp = fields.invariant_device_profile(&self.context)?;
            let grid = idp.fields();
            let partner = crate::util::partner::Partner::get(&context)?;
            let partner_layout = partner.as_ref().map(|partner| partner.xml_layout("partner_default_layout"))
                .transpose()?.flatten();
            let (source, layout) = partner_layout.unwrap_or((&resources, grid.default_layout_id as u32));
            let db = helper.writable()?;
            helper.create_empty_db(&db)?;
            super::default_workspace::load(&context, source, layout, grid.num_columns, grid.num_rows, &helper, &db)?;
            helper.init_ids()?;
            if demo_layout != 0 {
                prefs.put_sync(&[Change::Boolean(&demo_key, true)])?;
            }
            prefs.remove_sync(&key)
        })();
        match holder.destroy() { Ok(()) => body, Err(error) => Err(error) }
    }
    pub fn remove_ghost_widgets(&self)->Result<(),CallbackFailure>{
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        helper.remove_ghost_widgets(&helper.writable()?)
    }
    pub fn create_empty_db(&self)->Result<(),CallbackFailure>{
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        helper.create_empty_db(&helper.writable()?)
    }
    pub fn serial_number_for_user(&self,user:i32)->Result<i64,CallbackFailure>{
        crate::image::class_fields()?.user_cache(&self.context)?.serial_number_for_user(user)
    }
    pub fn query(&self,table:&[u16],projection:&[Option<&[u16]>],selection:Option<&[u16]>,
        arguments:&[Option<&[u16]>],sort_order:Option<&[u16]>)->Result<Cursor,CallbackFailure>{
        self.create_db_if_not_exists()?;
        let helper=self.original_helper();
        let database=helper.writable()?;
        let cursor=database.query_cursor(table,projection,selection,arguments,sort_order)
            .map_err(native_database_cursor_client::CursorError::into_callback_failure)?;
        let extras=native_bundle_object_client::Bundle::new();
        extras.put_string(Some("db_name"),helper.database_name())?;
        // No close on failure: original query doesn't own a TWR/finally.
        cursor.set_extras(Some(&extras))
            .map_err(native_database_cursor_client::CursorError::into_callback_failure)?;
        Ok(cursor)
    }
}
fn add_modified_time(values:Option<&native_content_values_client::ContentValues>)
    ->Result<(),CallbackFailure>{
    let values=values.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    values.put_long(Some(&"modified".to_utf16_vec()),
        Some(native_system_time_client::current_time_millis()))
}
fn empty_database_created_key(name:Option<&[u16]>)->Result<Item<bool>,CallbackFailure>{
    let name=match name {Some(name)=>String::from_utf16(name).map_err(CallbackFailure::new)?,None=>"null".into()};
    Ok(backed_up_item(if name=="launcher.db"{"EMPTY_DATABASE_CREATED".into()}
        else{format!("EMPTY_DATABASE_CREATED@{name}")},false,false))
}
fn table_exists(database:&Database,table:&str)->Result<bool,CallbackFailure>{
    crate::provider::launcher_db_utils::table_exists(database,table)
}
#[derive(Debug)]
struct UnpairedGridMigration;
impl std::fmt::Display for UnpairedGridMigration{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    f.write_str("Unpaired: selected Launcher cross-database grid migration")}}
impl std::error::Error for UnpairedGridMigration{}
#[derive(Debug)]
struct UnpairedDefaultWorkspace;
impl std::fmt::Display for UnpairedDefaultWorkspace{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    f.write_str("Unpaired: selected externally supplied Launcher workspace source")}}
impl std::error::Error for UnpairedDefaultWorkspace{}
#[derive(Debug)]struct UnpairedRestorePending;
impl std::fmt::Display for UnpairedRestorePending{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Unpaired: selected original RestoreDbTask.restoreIfNeeded positive pending branch")
    }
}
impl std::error::Error for UnpairedRestorePending{}
#[derive(Debug)]struct UnpairedExternalWidgetCleanup;
impl std::fmt::Display for UnpairedExternalWidgetCleanup{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Unpaired: external LauncherProvider deletion/ghost-Widget cleanup")
    }
}
impl std::error::Error for UnpairedExternalWidgetCleanup{}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
