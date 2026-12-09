// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLiteCursor issued as a shared public Cursor capability.
//! SQL, sessions and CursorWindow remain in this SQLite owner; no row snapshot is published.
use super::{cursor::Cursor, database::Database, error::Error};
use crate::native_database_cursor::{abstract_cursor::{AbstractCursor, report_finalizer_failure},
    contract::{CrossProcessCursor, CursorFailure, CursorNotificationResolver, CursorObserver, CursorWindow}};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

pub(super) struct SqlCursor {
    superclass: Arc<AbstractCursor>,
    query: Mutex<Cursor>,
    close_monitor: Monitor,
    edit_table: Option<Vec<u16>>,
}
impl SqlCursor {
    pub(super) fn query(database: Arc<Database>, table: &[u16], columns: &[Option<&[u16]>],
        selection: Option<&[u16]>, arguments: &[Option<&[u16]>], order: Option<&[u16]>)
        -> Result<Arc<Self>, CursorFailure> {
        Self::query_distinct(database, false, table, columns, selection, arguments, order)
    }
    pub(super) fn query_distinct(database: Arc<Database>, distinct: bool,
        table: &[u16], columns: &[Option<&[u16]>], selection: Option<&[u16]>,
        arguments: &[Option<&[u16]>], order: Option<&[u16]>) -> Result<Arc<Self>, CursorFailure> {
        // queryWithFactory holds its original Database reference while preparing the Query,
        // binding arguments and constructing the default SQLiteCursor. The superclass guard
        // is opened after the already-created SQLiteQuery, before publishing cursor fields.
        let query = database.with_reference(|| Cursor::query_distinct(database.clone(), distinct,
            table, columns, selection, arguments, order)).map_err(Error::into_cursor_failure)?;
        let space = table.iter().position(|unit| *unit == 32);
        let comma = table.iter().position(|unit| *unit == 44);
        let end = if space.map_or(false, |index| index > 0 && comma.map_or(true, |other| index < other)) {
            space.unwrap()
        } else if comma.map_or(false, |index| index > 0 && space.map_or(true, |other| index < other)) {
            comma.unwrap()
        } else { table.len() };
        Self::from_query(query, Some(table[..end].to_vec()))
    }
    pub(super) fn raw_query(database: Arc<Database>, sql: &[u16], arguments: &[Option<&[u16]>])
        -> Result<Arc<Self>, CursorFailure> {
        let query = database.with_reference(|| Cursor::raw_query(database.clone(), sql, arguments))
            .map_err(Error::into_cursor_failure)?;
        Self::from_query(query, None)
    }
    fn from_query(mut query: Cursor, edit_table: Option<Vec<u16>>) -> Result<Arc<Self>, CursorFailure> {
        let superclass = AbstractCursor::new_with_position(query.position_slot())?;
        query.finalize_in_public_owner();
        Ok(Arc::new(Self { superclass, query: Mutex::new(query), close_monitor: Monitor::new(), edit_table }))
    }
    fn leak_warning(&self) -> Result<(), CursorFailure> {
        use crate::native_strictmode_runtime::NativeStrictMode;
        let detail = {
            let query = self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !query.has_window() || !NativeStrictMode::vm_sqlite_object_leaks_enabled() { return Ok(()); }
            query.leaked_description(self.edit_table.as_deref())
        };
        // This original UserDictionary SQL path supplies valid UTF-16 database/table/query
        // metadata. Do not replace malformed metadata with lossy text in the policy owner.
        let detail = String::from_utf16(&detail).map_err(|error| CursorFailure::original(
            native_handler_runtime::CallbackFailure::new(error)))?;
        NativeStrictMode::note_sqlite_object_leaked(detail, None)
            .map_err(|error| CursorFailure::original(error.into_callback_failure()))
    }
}
impl CrossProcessCursor for SqlCursor {
    fn extras(&self) -> Result<Option<crate::native_bundle_object::BundleReference>, CursorFailure> {
        Ok(Some(self.superclass.extras()))
    }
    fn set_extras(&self, extras: Option<crate::native_bundle_object::BundleReference>) -> Result<(), CursorFailure> {
        self.superclass.set_extras(extras); Ok(())
    }
    fn count(&self) -> Result<i32, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count()
            .map_err(Error::into_cursor_failure)
    }
    fn position(&self) -> i32 {
        self.superclass.position()
    }
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).move_to(position)
            .map_err(Error::into_cursor_failure)
    }
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure> {
        Ok(self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).columns())
    }
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        Ok(self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).column_index_or_missing(name))
    }
    fn null_column_index(&self) -> Result<i32, CursorFailure> {
        // SQLiteCursor initializes mColumnNameMap before columnName.lastIndexOf.
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).column_index_or_missing(&[]);
        Err(CursorFailure::original(native_throwable_sdk::null_pointer_failure()))
    }
    fn long(&self, column: i32) -> Result<i64, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long(column)
            .map_err(Error::into_cursor_failure)
    }
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).string(column)
            .map_err(Error::into_cursor_failure)
    }
    fn double(&self, column: i32) -> Result<f64, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).double(column)
            .map_err(Error::into_cursor_failure)
    }
    fn cell(&self, column: i32) -> Result<crate::native_database_cursor::contract::Cell, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cell(column)
            .map_err(Error::into_cursor_failure)
    }
    fn field_type(&self, column: i32) -> Result<i32, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).field_type(column)
            .map_err(Error::into_cursor_failure)
    }
    fn blob(&self, column: i32) -> Result<Option<Vec<u8>>, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blob(column)
            .map_err(Error::into_cursor_failure)
    }
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> {
        Ok(self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).acquired_window()
            .map(|window| window.acquired_object()))
    }
    fn wants_all_on_move(&self) -> bool { false }
    fn on_move(&self, old_position: i32, new_position: i32) -> Result<bool, CursorFailure> {
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_move(old_position, new_position)
            .map_err(Error::into_cursor_failure)
    }
    fn close(&self) -> Result<(), CursorFailure> {
        // Observer unregister may synchronously reenter: never hold the SQL-state mutex there.
        self.superclass.close_with_deactivation_tail(|| {
            self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close_window();
            Ok(())
        })?;
        let _monitor = self.close_monitor.enter();
        self.query.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close_query();
        Ok(())
    }
    fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.superclass.register_observer(observer)
    }
    fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.superclass.unregister_observer(observer)
    }
    fn set_notification_uri(&self, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure> {
        self.superclass.set_notification_uri(resolver, uri)
    }
}
impl Drop for SqlCursor {
    fn drop(&mut self) {
        // SQLiteCursor.finalize's finally ALWAYS invokes the superclass finalizer. A
        // superclass failure overrides the earlier warning exactly as Java finally does.
        let warning = self.leak_warning();
        let superclass = self.superclass.finalize(|| self.close());
        report_finalizer_failure(match superclass { Err(error) => Err(error), Ok(()) => warning });
    }
}
