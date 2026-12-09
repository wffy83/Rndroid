// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarProvider2.removeStaleAccounts, including original SQL/close/notification order.
use crate::{database::CalendarDatabaseHelper, error::{finally, text, Result}};
use native_account_sdk::Account;
use native_database_cursor_client::Cursor;
use native_sqlite_runtime_client::{BindValue, Database};

/// Called only after the actual Provider stores getWritableDatabase into mDb.
/// The callback is the same Provider's sendUpdateNotification(false), after commit/finally.
pub(crate) fn remove_stale_accounts(database: &Database, helper: &CalendarDatabaseHelper,
    accounts: &[Account], notify: impl FnOnce() -> Result<()>) -> Result<()> {
    // This private nonescaping set is used only for contains; no hash/iteration
    // order escapes. All construction and Account.equals remain in their original
    // shared Account owner. Duplicate input still constructs the original Account.
    let mut valid = Vec::new();
    for account in accounts {
        let account = Account::new(Some(&account.name()), Some(&account.account_type()))?;
        if !valid.contains(&account) { valid.push(account); }
    }
    let mut deleted = Vec::new();
    database.begin_transaction()?;
    let mut cursor: Option<Cursor> = None;
    let result = (|| {
        for table in ["Calendars", "Colors"] {
            cursor = Some(database.raw_query(&text(&format!(
                "SELECT DISTINCT account_name,account_type FROM {table}")), None)?);
            let current = cursor.as_ref().expect("same rawQuery successful cursor");
            while current.move_to_next()? {
                // Original repeated getters and short-circuit order are retained.
                if current.string(0)?.is_some() && current.string(1)?.is_some()
                    && current.string(1)?.as_deref() != Some(text("LOCAL").as_slice()) {
                    let account = Account::new(current.string(0)?.as_deref(), current.string(1)?.as_deref())?;
                    if !valid.contains(&account) { deleted.push(account); }
                }
            }
            current.close()?;
            cursor = None;
        }
        for account in &deleted {
            if native_log_output::is_loggable("CalendarProvider2", 3) {
                let mut message = text("removing data for removed account Account {name=");
                message.extend(account.name());
                message.extend(text(", type=")); message.extend(account.account_type()); message.push(125);
                native_log_output::debug_nullable(native_log_output::MAIN,
                    Some(&text("CalendarProvider2")), Some(&message))?;
            }
            let name = account.name();
            let kind = account.account_type();
            let parameters = [BindValue::Text(&name), BindValue::Text(&kind)];
            database.exec_sql(&text("DELETE FROM Calendars WHERE account_name=? AND account_type=?"), &parameters)?;
            database.exec_sql(&text("DELETE FROM Colors WHERE account_name=? AND account_type=?"), &parameters)?;
        }
        helper.get_sync_state().on_accounts_changed(database, accounts)?;
        database.set_transaction_successful()?;
        Ok(())
    })();
    // Explicit Java finally, NOT TWR: a failed cursor close replaces the body
    // failure and prevents the following endTransaction. Do not add a second finally.
    finally(result, || {
        if let Some(cursor) = cursor { cursor.close()?; }
        database.end_transaction()?;
        Ok(())
    })?;
    if !deleted.is_empty() { notify()?; }
    Ok(())
}
