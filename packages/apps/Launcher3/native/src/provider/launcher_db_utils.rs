// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherDbUtils.SQLiteTransaction. Closing is the explicit original
//! try-with-resources action, never a hidden Drop commit/rollback.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};
use native_application_abi::Reference;
use std::{ffi::c_void,sync::Arc};

struct TransactionFields { database: Database }
/// Same Binder subclass. The facade holds the canonical Binder while that
/// Binder's original local holder owns these fields, never a reverse Binder.
pub struct SQLiteTransaction { fields:Arc<TransactionFields>,binder:native_binder_constructor_sdk::LogicalBinder }
impl SQLiteTransaction {
    pub fn new(database: Database) -> Result<Self, CallbackFailure> {
        let fields = Arc::new(TransactionFields { database });
        
        let object=reference(&fields);
        // Original implicit Binder() super precedes this constructor's
        // beginTransaction. Failure never auto-closes a transaction or fakes it.
        let binder=unsafe{native_binder_constructor_sdk::new_plain_declared(&object)?};
        fields.database.begin_transaction().map_err(DatabaseError::into_callback_failure)?;
        Ok(Self { fields,binder })
    }
    pub fn commit(&self) -> Result<(), CallbackFailure> {
        self.fields.database.set_transaction_successful().map_err(DatabaseError::into_callback_failure)
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        self.fields.database.end_transaction().map_err(DatabaseError::into_callback_failure)
    }
    pub fn database(&self) -> &Database { &self.fields.database }
    pub fn binder_value(&self)->native_content_types::BinderObject{unsafe{
        native_content_types::BinderObject::from_logical_parts(self.binder.as_reference().clone(),
            Some(native_binder_constructor_abi::Declaration{object:reference(&self.fields),source_root:None}))
    }}
}
fn reference(value:&Arc<TransactionFields>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::<TransactionFields>::increment_strong_count(data.cast()) };}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::<TransactionFields>::from_raw(data.cast()) });}

/// Original queryIntArray for the selected null-groupBy/null-orderBy consumer.
/// The actual Cursor closes before this same IntArray is returned or an error escapes.
pub fn query_int_array(distinct:bool,database:&Database,table:&[u16],column:&[u16],
    selection:Option<&[u16]>)->Result<crate::util::int_array::IntArray,CallbackFailure>{
    use native_database_cursor_client::CursorError;
    let mut values=crate::util::int_array::IntArray::new()?;
    let cursor=database.query_cursor_with_distinct(distinct,table,&[Some(column)],selection,&[],None)
        .map_err(CursorError::into_callback_failure)?;
    let body=(||{
        while cursor.move_to_next().map_err(CursorError::into_callback_failure)?{
            let value=cursor.int(0).map_err(CursorError::into_callback_failure)?;
            values.add(values.size(),value)?;
        }
        Ok(values)
    })();
    crate::util::io_utils::finish_resource(body,cursor.close().map_err(CursorError::into_callback_failure))
}

/// Original LauncherDbUtils.tableExists's query and explicit cursor close.
pub fn table_exists(database:&Database,table:&str)->Result<bool,CallbackFailure>{
    let name=table.to_utf16_vec();
    let column="tbl_name".to_utf16_vec();
    let cursor=database.query_cursor_with_distinct(true,&"sqlite_master".to_utf16_vec(),
        &[Some(&column)],Some(&"tbl_name = ?".to_utf16_vec()),&[Some(&name)],None)
        .map_err(native_database_cursor_client::CursorError::into_callback_failure)?;
    let body=cursor.count().map(|count|count>0)
        .map_err(native_database_cursor_client::CursorError::into_callback_failure);
    crate::util::io_utils::finish_resource(body,
        cursor.close().map_err(native_database_cursor_client::CursorError::into_callback_failure))
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
