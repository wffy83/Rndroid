// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher DatabaseHelper/NoLocaleSQLiteHelper selected schema-32
//! callbacks. The real shared SQLiteOpenHelper owns its monitor/open state;
//! this APP only owns the original schema and callback fields.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError, OpenHelper, OpenHelperCallbacks,
    OpenParamsBuilder, WalMode};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub type EmptyDbCallback = Arc<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>;
pub struct DatabaseHelper {
    context: InwardApplicationContext,
    database_name: Option<Vec<u16>>,
    user_serial: Arc<dyn Fn(i32)->Result<i64,CallbackFailure>+Send+Sync>,
    on_empty: EmptyDbCallback,
    helper: Mutex<Option<Arc<OpenHelper>>>,
    max_item_id: Mutex<i32>,
    hotseat_restore_table_exists: Mutex<bool>,
}
impl DatabaseHelper {
    pub fn new(context: InwardApplicationContext, database_name: Option<Vec<u16>>,
        user_serial: Arc<dyn Fn(i32)->Result<i64,CallbackFailure>+Send+Sync>,
        on_empty: EmptyDbCallback)->Result<Arc<Self>,CallbackFailure> {
        let this = Arc::new(Self { context:context.clone(), database_name,
            user_serial, on_empty, helper:Mutex::new(None), max_item_id:Mutex::new(-1),
            hotseat_restore_table_exists:Mutex::new(false) });
        // Sandbox/null-name construction is not the selected normal IDP path;
        // it must not silently turn into a named empty-string database.
        if this.database_name.is_none() {
            return Err(CallbackFailure::new(UnpairedInMemoryHelper));
        }
        let helper = OpenHelper::new_with_source(this.database_name.as_deref().unwrap(),
            crate::launcher_settings::SCHEMA_VERSION, WalMode::Default, -1,
            HelperCallbacks(Arc::downgrade(&this)), Some(context.source_binding().reference()))
            .map_err(DatabaseError::into_callback_failure)?;
        // Original NoLocaleSQLiteHelper's superclass constructor completes
        // before its post-constructor setter, without opening any database.
        if crate::utilities::Utilities::get()?.atleast_p {
            let mut builder=OpenParamsBuilder::new();
            builder.add_open_flags(0x10);
            helper.set_open_params(Some(&builder.build()))
                .map_err(DatabaseError::into_callback_failure)?;
        } else { return Err(CallbackFailure::new(UnpairedPrePHelper)); }
        *lock(&this.helper)=Some(Arc::new(helper));
        Ok(this.clone())
    }
    fn helper(&self)->Arc<OpenHelper>{lock(&self.helper).as_ref().expect("constructed superclass").clone()}
    pub fn database_name(&self)->Option<&[u16]>{self.database_name.as_deref()}
    pub fn writable(&self)->Result<Database,CallbackFailure>{
        self.helper().writable().map_err(|cause|cause.into_callback_failure())
    }
    pub fn readable(&self)->Result<Database,CallbackFailure>{
        self.helper().readable().map_err(|cause|cause.into_callback_failure())
    }
    pub fn close(&self)->Result<(),CallbackFailure>{
        self.helper().close().map_err(|cause|cause.into_callback_failure())
    }
    pub fn init_ids(&self)->Result<(),CallbackFailure>{
        if *lock(&self.max_item_id)==-1 {
            let value=Self::initialize_max_item_id(&self.writable()?)?;
            *lock(&self.max_item_id)=value;
        }
        Ok(())
    }
    pub fn set_hotseat_restore_table_exists(&self,value:bool){*lock(&self.hotseat_restore_table_exists)=value;}
    pub fn on_add_or_delete_op(&self,database:&Database)->Result<(),CallbackFailure>{
        if *lock(&self.hotseat_restore_table_exists){
            // Original drop succeeds before the flag becomes false. A failed
            // SQL operation therefore preserves the restore-table prefix.
            database.exec_sql(&format!("DROP TABLE IF EXISTS {}",
                crate::launcher_settings::HYBRID_HOTSEAT_BACKUP_TABLE).to_utf16_vec(),&[])
                .map_err(DatabaseError::into_callback_failure)?;
            *lock(&self.hotseat_restore_table_exists)=false;
        }
        Ok(())
    }
    pub fn db_insert_and_check(&self,database:&Database,table:&[u16],
        values:Option<&native_content_values_client::ContentValues>)->Result<i32,CallbackFailure>{
        let values=values.ok_or_else(||native_throwable_sdk::runtime_exception_message(Some(
            &"Error: attempting to insert null values".to_utf16_vec())))?;
        let id_key="_id".to_utf16_vec();
        if !values.contains_key(Some(&id_key))?{
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Error: attempting to add item without specifying an id".to_utf16_vec())));
        }
        // checkId is before insert, and an SQL -1/failure does not undo it.
        let id=values.get_as_integer(Some(&id_key))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut maximum=lock(&self.max_item_id);
            if id>*maximum{*maximum=id;}
        }
        database.insert_content_values(table,values).map(|value|value as i32)
            .map_err(DatabaseError::into_callback_failure)
    }
    pub fn new_screen_id(&self)->Result<i32,CallbackFailure>{
        Self::query_max_id(&self.writable()?,
            "SELECT MAX(screen) FROM favorites WHERE container = -100 AND screen >= 0")
            .map(|value|value.wrapping_add(1))
    }
    pub fn generate_new_item_id(&self)->Result<i32,CallbackFailure>{
        let mut id=lock(&self.max_item_id);
        if *id<0{
            drop(id);
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Error: max item id was not initialized".to_utf16_vec())));
        }
        *id=id.wrapping_add(1);
        Ok(*id)
    }
    pub fn default_user_serial(&self)->Result<i64,CallbackFailure>{
        (self.user_serial)(native_process_priority_client::my_user_handle())
    }
    pub fn create_empty_db(&self,database:&Database)->Result<(),CallbackFailure>{
        let transaction=crate::provider::launcher_db_utils::SQLiteTransaction::new(database.clone())?;
        let body=(||{
            for table in [crate::launcher_settings::TABLE,"workspaceScreens"]{
                database.exec_sql(&format!("DROP TABLE IF EXISTS {table}").to_utf16_vec(),&[])
                    .map_err(DatabaseError::into_callback_failure)?;
            }
            self.on_create(database)?;
            transaction.commit()
        })();
        crate::util::io_utils::finish_resource(body,transaction.close())
    }
    pub fn remove_ghost_widgets(&self,database:&Database)->Result<(),CallbackFailure>{
        // Construction is before the original try/finally; a failed factory has no destroy.
        let holder=crate::widget::launcher_widget_holder::LauncherWidgetHolder::new_instance(&self.context)?;
        let body=(||{
            // The API34 same-cohort Native Host has no Java class-linkage/ICCE producer.
            // Existing real CF (including Error/unknown) is never relabelled or swallowed.
            let all_widgets=holder.get_app_widget_ids()?;
            let ids=crate::provider::launcher_db_utils::query_int_array(false,database,
                &crate::launcher_settings::TABLE.to_utf16_vec(),
                &"appWidgetId".to_utf16_vec(),
                Some(&format!("itemType={}",crate::launcher_settings::ITEM_TYPE_APPWIDGET).to_utf16_vec()))?;
            let valid_widgets=crate::util::int_set::IntSet::wrap_int_array(&ids)?;
            // Original enhanced-for dereferences the nullable array only AFTER DB query/wrap.
            let all_widgets=all_widgets.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut removed=false;
            for &id in all_widgets{
                if !valid_widgets.contains(id){
                    let result=(||{
                        crate::logging::file_log::FileLog::d(&self.context,"DatabaseHelper",
                            &format!("Deleting invalid widget {id}"))?;
                        holder.delete_app_widget_id(id)?;
                        removed=true;
                        Ok::<_,CallbackFailure>(())
                    })();
                    if let Err(cause)=result{
                        let runtime=native_throwable_sdk::borrowed_readout(&cause).map_or(false,|value|
                            !value.context.is_null()&&!value.operations.java_error&&!value.operations.thread_death
                                &&value.operations.runtime_exception);
                        if !runtime{return Err(cause);}
                    }
                }
            }
            if removed{
                let all=format!("[{}]",all_widgets.iter().map(i32::to_string).collect::<Vec<_>>().join(","));
                let valid=format!("[{}]",valid_widgets.values().iter().map(i32::to_string).collect::<Vec<_>>().join(","));
                let mut message="One or more widgets was removed. db_path=".to_utf16_vec();
                message.extend(database.path().map_err(DatabaseError::into_callback_failure)?);
                message.extend(format!(" allWidgetsIds={all}, validWidgetsIds={valid}").encode_utf16());
                crate::logging::file_log::FileLog::d_units(&self.context,
                    "DatabaseHelper",&message)?;
            }
            Ok(())
        })();
        // Java finally, not TWR: a destroy failure replaces the body failure, without suppression.
        let result=match holder.destroy(){Ok(())=>body,Err(cause)=>Err(cause)};
        result
    }
    fn initialize_max_item_id(database:&Database)->Result<i32,CallbackFailure>{
        Self::query_max_id(database,"SELECT MAX(_id) FROM favorites")
    }
    fn query_max_id(database:&Database,query:&str)->Result<i32,CallbackFailure>{
        let mut max=0;
        let queried=(||{
            let statement=database.compile_statement(&query.to_utf16_vec())?;
            let result=statement.simple_query_for_long().and_then(|value|{
                max=value as i32;
                if max<0 {Err(DatabaseError::from_context(native_throwable_sdk::runtime_exception_message(Some(
                    &"Error: could not query max id".to_utf16_vec()))))}
                else {Ok(())}
            });
            statement.close();
            result
        })();
        match queried {
            Ok(())=>{},
            Err(cause) if cause.is_illegal_argument()=>{
                let message=cause.message();
                if !(message.contains("re-open")&&message.contains("already-closed")){
                    return Err(cause.into_callback_failure());
                }
            },
            Err(cause)=>return Err(cause.into_callback_failure()),
        }
        Ok(max)
    }
    fn on_create(&self,database:&Database)->Result<(),CallbackFailure>{
        *lock(&self.max_item_id)=1;
        crate::launcher_settings::add_table_to_db(database,self.default_user_serial()?,false,
            crate::launcher_settings::TABLE).map_err(DatabaseError::into_callback_failure)?;
        let id=Self::initialize_max_item_id(database)?;
        *lock(&self.max_item_id)=id;
        (self.on_empty)()
    }
    fn on_open(&self,database:&Database)->Result<(),CallbackFailure>{
        let application=self.context.rooted()?;
        let context=Context::from(&application);
        let file=context.file_stream_path(Some(&"downgrade_schema.json".to_utf16_vec()))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        if !file.exists().map_err(query_failure)? {
            let users=crate::image::class_fields()?.user_cache(&self.context)?;
            for user in users.user_profiles()? {
                let serial=users.serial_number_for_user(user)?;
                let sql=format!("update favorites set intent = replace(intent, ';l.profile={serial};', ';') where itemType = 0;");
                database.exec_sql(&sql.to_utf16_vec(),&[])
                    .map_err(DatabaseError::into_callback_failure)?;
            }
        }
        super::db_downgrade_helper::DbDowngradeHelper::update_schema_file(&self.context,&file,
            crate::launcher_settings::SCHEMA_VERSION)
    }
}
struct HelperCallbacks(Weak<DatabaseHelper>);
impl HelperCallbacks {
    fn call<T>(&self,run:impl FnOnce(&DatabaseHelper)->Result<T,CallbackFailure>)->Result<T,DatabaseError>{
        let this=self.0.upgrade().ok_or_else(||DatabaseError::from_context(
            CallbackFailure::new(UnpairedRetiredHelper)))?;
        let _application=this.context.rooted().map_err(DatabaseError::from_context)?;
        run(&this).map_err(|cause|DatabaseError::from_context(cause))
    }
}
impl OpenHelperCallbacks for HelperCallbacks {
    fn database_path(&self,name:&[u16])->Result<Vec<u16>,DatabaseError>{self.call(|this|{
        let application=this.context.rooted()?;
        Context::from(&application).database_path(name)
            .map(|path|path.as_utf16().to_vec()).map_err(native_context_sdk::Error::into_callback_failure)
    })}
    fn on_create(&self,database:&Database)->Result<(),DatabaseError>{self.call(|this|this.on_create(database))}
    fn on_open(&self,database:&Database)->Result<(),DatabaseError>{self.call(|this|this.on_open(database))}
    fn on_upgrade(&self,_:&Database,old:i32,new:i32)->Result<(),DatabaseError>{
        self.call(|_|if old==32{Ok(())}else{Err(CallbackFailure::new(UnpairedSchemaTransition{old,new}))})
    }
    fn on_downgrade(&self,_:&Database,old:i32,new:i32)->Result<(),DatabaseError>{
        self.call(|_|Err(CallbackFailure::new(UnpairedSchemaTransition{old,new})))
    }
}
fn query_failure(cause:native_file_path_client::QueryError)->CallbackFailure{
    match cause.into_policy_uncaught(){Ok(cause)=>unsafe{CallbackFailure::from_uncaught(cause)},
        Err(cause)=>CallbackFailure::new(cause)}
}
#[derive(Debug)]struct UnpairedSchemaTransition{old:i32,new:i32}
impl std::fmt::Display for UnpairedSchemaTransition{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    write!(f,"Unpaired: original Launcher DB schema transition {} -> {}",self.old,self.new)}}
impl std::error::Error for UnpairedSchemaTransition{}
#[derive(Debug)]struct UnpairedRetiredHelper;
impl std::fmt::Display for UnpairedRetiredHelper{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("Unpaired: Launcher DatabaseHelper callback without its original owner")}}
impl std::error::Error for UnpairedRetiredHelper{}
#[derive(Debug)]struct UnpairedInMemoryHelper;
impl std::fmt::Display for UnpairedInMemoryHelper{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("Unpaired: null-name Launcher DatabaseHelper")}}
impl std::error::Error for UnpairedInMemoryHelper{}
#[derive(Debug)]struct UnpairedPrePHelper;
impl std::fmt::Display for UnpairedPrePHelper{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("Unpaired: pre-P NoLocaleSQLiteHelper ContextWrapper")}}
impl std::error::Error for UnpairedPrePHelper{}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
