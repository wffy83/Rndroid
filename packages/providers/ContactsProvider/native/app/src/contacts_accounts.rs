// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CP2's original account-listener task, real known-account comparison and
//! same-mode transaction. System accounts are always obtained from AccountManager.
use super::account_with_data_set::AccountWithDataSet;
use super::contacts_provider::{lock, required, ContactsProvider2};
use native_account_sdk::{Account, AccountsUpdateListener, OnAccountsUpdateListener};
use native_database_cursor_client::CursorError;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError};
use std::sync::{Arc, Weak};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
struct Listener(Weak<ContactsProvider2>);
impl OnAccountsUpdateListener for Listener {
    fn on_accounts_updated(&self, _accounts: Vec<Account>) -> Result<(), CallbackFailure> {
        required(self.0.upgrade())?.schedule(3, None)
    }
}

pub(crate) fn update(provider: &Arc<ContactsProvider2>) -> Result<(), CallbackFailure> {
    let context = provider.context()?;
    if !lock(&provider.fields).account_listener_registered {
        let manager = required(context.account_manager()?)?;
        // CP2 passes `this`, not a newly allocated listener on every retry.
        // A failed manager registration may already have retained this identity
        // in its map; preserve it so retry has the original already-added result.
        let listener = lock(&provider.fields)
            .account_listener
            .get_or_insert_with(|| {
                AccountsUpdateListener::new(Arc::new(Listener(Arc::downgrade(provider))))
            })
            .clone();
        manager.add_on_accounts_updated_listener(
            Some(&listener),
            None,
            false,
            None,
            &provider.reference(),
            &provider.source()?,
        )?;
        lock(&provider.fields).account_listener_registered = true;
    }
    // Original AccountManager.get(context) is evaluated again for getAccounts.
    let accounts = required(context.account_manager()?)?.get_accounts()?;
    provider.switch_to_contacts()?;
    let changed = update_mode(provider, &accounts)?;
    provider.switch_to_profile()?;
    let profile_changed = update_mode(provider, &accounts)?;
    provider.switch_to_contacts()?;
    update_count(provider, &accounts)?;
    super::contacts_directories::scan(provider, changed | profile_changed)
}

fn split(value: &[u16], separator: u16) -> Vec<&[u16]> {
    let mut result: Vec<_> = value.split(|unit| *unit == separator).collect();
    if !value.is_empty() {
        while result.last() == Some(&&[][..]) {
            result.pop();
        }
    }
    result
}
fn parsed_accounts(value: &[u16]) -> Result<Vec<Account>, CallbackFailure> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let result = (|| {
        let mut accounts = Vec::new();
        for account in split(value, 1) {
            let fields = split(account, 2);
            let name = fields.first().ok_or_else(|| {
                native_throwable_sdk::array_index_out_of_bounds_message(Some(&units(
                    "length=0; index=0",
                )))
            })?;
            let kind = fields.get(1).ok_or_else(|| {
                native_throwable_sdk::array_index_out_of_bounds_message(Some(&units(&format!(
                    "length={}; index=1",
                    fields.len()
                ))))
            })?;
            let account = Account::new(Some(name), Some(kind))?;
            if !accounts.contains(&account) {
                accounts.push(account);
            }
        }
        Ok(accounts)
    })();
    match result {
        Err(original)
            if native_throwable_sdk::borrowed_readout(&original)
                .map_or(false, |readout| readout.operations.runtime_exception) =>
        {
            let cause = native_throwable_sdk::retained_cause(&original)
                .expect("the same resolved original RuntimeException retains its cause");
            Err(native_throwable_sdk::illegal_argument_message_cause(
                Some(&units("Malformed string")),
                cause,
            ))
        }
        other => other,
    }
}
fn changed(
    provider: &Arc<ContactsProvider2>,
    accounts: &[Account],
) -> Result<bool, CallbackFailure> {
    let result = (|| {
        let value = provider
            .current_helper()?
            .property(Some(&units("known_accounts")), Some(&[]))?;
        parsed_accounts(&required(value)?)
    })();
    let known = match result {
        Err(original)
            if native_throwable_sdk::has_catch_membership(
                &original,
                native_throwable_sdk::CatchMembership::IllegalArgument,
            ) =>
        {
            return Ok(true)
        }
        result => result?,
    };
    let mut current = Vec::new();
    for account in accounts {
        if !current.contains(account) {
            current.push(account.clone());
        }
    }
    Ok(known.len() != current.len() || !known.iter().all(|account| current.contains(account)))
}
fn hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
fn serialized(accounts: &[Account]) -> Vec<u16> {
    // Guava Sets.newHashSet(Account[]) uses the original expected-size capacity.
    // Private, non-escaping HashMap iteration: unsigned spread-hash bucket order,
    // with stable insertion order for collisions and the actual Account equality.
    let capacity = if accounts.len() < 3 {
        accounts.len() + 1
    } else {
        ((accounts.len() as f32 / 0.75) + 1.0) as usize
    };
    let mut capacity = capacity.max(1).next_power_of_two();
    let mut values = Vec::new();
    for account in accounts {
        if !values.contains(account) {
            values.push(account.clone());
        }
    }
    while values.len() > capacity * 3 / 4 {
        capacity *= 2;
    }
    values.sort_by_key(|account| {
        let hash = 17_i32
            .wrapping_mul(31)
            .wrapping_add(hash(&account.name()))
            .wrapping_mul(31)
            .wrapping_add(hash(&account.account_type())) as u32;
        (hash ^ (hash >> 16)) as usize & (capacity - 1)
    });
    let mut result = Vec::new();
    for account in values {
        if !result.is_empty() {
            result.push(1);
        }
        result.extend(account.name());
        result.push(2);
        result.extend(account.account_type());
    }
    result
}

fn update_mode(
    provider: &Arc<ContactsProvider2>,
    accounts: &[Account],
) -> Result<bool, CallbackFailure> {
    if !changed(provider, accounts)? {
        return Ok(false);
    }
    if super::contacts_properties::keep_stale_account_data()?.unwrap_or(false) {
        super::contacts_provider::log(
            5,
            "Accounts changed, but not removing stale data for debug.contacts.ksad",
        )?;
        return Ok(true);
    }
    super::contacts_provider::log(4, "Accounts changed")?;
    required(lock(&provider.fields).fast_cache.clone())?.invalidate()?;
    let helper = provider.current_helper()?;
    let database = helper
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    database
        .begin_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    let result = (|| {
        let known = helper.all_accounts()?;
        // This apparently surprising base-helper call is in the original body,
        // including when the task currently selected Profile mode.
        let sim_accounts = provider.helper()?.all_sim_accounts()?;
        let mut to_delete = Vec::new();
        for account in known {
            if account.is_local(AccountWithDataSet::local()?)
                || account.in_system_accounts(accounts)
                || account.in_sim_accounts(&sim_accounts)
            {
                continue;
            }
            to_delete.push(account);
        }
        if !to_delete.is_empty() {
            for account in &to_delete {
                if let Some(id) =
                    super::account_queries::account_id_or_null(&helper, Some(account))?
                {
                    delete_account(provider, &database, id)?;
                }
            }
            let cursor = database.raw_query(&units(concat!(
                "SELECT _id FROM contacts WHERE (name_raw_contact_id NOT NULL AND name_raw_contact_id NOT IN ",
                "(SELECT _id FROM raw_contacts)) OR (photo_id NOT NULL AND photo_id NOT IN (SELECT _id FROM data))")), None)
                .map_err(CursorError::into_callback_failure)?;
            let mut orphaned = Vec::new();
            let body: Result<(), CallbackFailure> = (|| {
                while cursor
                    .move_to_next()
                    .map_err(CursorError::into_callback_failure)?
                {
                    let id = cursor.long(0).map_err(CursorError::into_callback_failure)?;
                    if !orphaned.contains(&id) {
                        orphaned.push(id);
                    }
                }
                Ok(())
            })();
            cursor.close().map_err(CursorError::into_callback_failure)?;
            body?;
            if !orphaned.is_empty() {
                return Err(unpaired(
                    "Contacts removed-account aggregate repair is not paired",
                ));
            }
            update_all_visible(&helper)?;
            if !*required(provider.in_profile_mode.get()?)? {
                let context = required(provider.transaction_context.get()?)?;
                // Original getters allocate their own empty sets lazily. They
                // are not inferred from the restored row counts.
                let contacts_empty = lock(&context.stale_search_contacts)
                    .get_or_insert_with(Vec::new)
                    .is_empty();
                let raw_empty = lock(&context.stale_search_raw_contacts)
                    .get_or_insert_with(Vec::new)
                    .is_empty();
                if !contacts_empty || !raw_empty {
                    return Err(unpaired(
                        "Contacts changed-row search-index update is not paired",
                    ));
                }
            }
        }
        remove_stale_directories(&database, accounts)?;
        helper
            .sync_state()
            .on_accounts_changed(&database, accounts)
            .map_err(DatabaseError::into_callback_failure)?;
        provider
            .current_helper()?
            .set_property(Some(&units("known_accounts")), Some(&serialized(accounts)))?;
        database
            .set_transaction_successful()
            .map_err(DatabaseError::into_callback_failure)
    })();
    database
        .end_transaction()
        .map_err(DatabaseError::into_callback_failure)?;
    result?;
    lock(&provider.fields).account_writability.clear();
    update_count(provider, accounts)?;
    super::contacts_status::update(provider)?;
    Ok(true)
}

fn delete_account(
    provider: &Arc<ContactsProvider2>,
    database: &Database,
    id: i64,
) -> Result<(), CallbackFailure> {
    use native_sqlite_runtime_client::BindValue;
    let argument = units(&id.to_string());
    let bind = [BindValue::Text(&argument)];
    for sql in ["DELETE FROM groups WHERE account_id = ?",
        "DELETE FROM presence WHERE presence_raw_contact_id IN (SELECT _id FROM raw_contacts WHERE account_id = ?)",
        "DELETE FROM stream_item_photos WHERE stream_item_id IN (SELECT _id FROM stream_items WHERE raw_contact_id IN (SELECT _id FROM raw_contacts WHERE account_id=?))",
        "DELETE FROM stream_items WHERE raw_contact_id IN (SELECT _id FROM raw_contacts WHERE account_id = ?)"] {
        database.exec_sql(&units(sql), &bind).map_err(DatabaseError::into_callback_failure)?;
    }
    if !*required(provider.in_profile_mode.get()?)? {
        for (sql, delete) in [
            (concat!("SELECT raw_contacts.contact_id FROM raw_contacts WHERE account_id = ?1 AND raw_contacts.contact_id IS NOT NULL",
                " AND raw_contacts.contact_id NOT IN (    SELECT raw_contacts.contact_id FROM raw_contacts WHERE account_id != ?1  AND raw_contacts.contact_id IS NOT NULL)"), true),
            (concat!("SELECT DISTINCT raw_contacts.contact_id FROM raw_contacts WHERE account_id = ?1 AND raw_contacts.contact_id IN",
                " (    SELECT raw_contacts.contact_id FROM raw_contacts WHERE account_id != ?1)"), false),
        ] {
            let cursor = database.raw_query(&units(sql), Some(&[Some(&argument)]))
                .map_err(CursorError::into_callback_failure)?;
            let body: Result<(), CallbackFailure> = (|| {
                while cursor.move_to_next().map_err(CursorError::into_callback_failure)? {
                    let contact = cursor.long(0).map_err(CursorError::into_callback_failure)?;
                    if delete { super::contacts_table_util::delete_contact(database, contact)?; }
                    else { super::contacts_table_util::update_last_by_contact_id(database, contact)?; }
                }
                Ok(())
            })();
            cursor.close().map_err(CursorError::into_callback_failure)?;
            body?;
        }
    }
    for sql in [
        "DELETE FROM raw_contacts WHERE account_id = ?",
        "DELETE FROM accounts WHERE _id=?",
    ] {
        database
            .exec_sql(&units(sql), &bind)
            .map_err(DatabaseError::into_callback_failure)?;
    }
    Ok(())
}
fn remove_stale_directories(
    database: &Database,
    accounts: &[Account],
) -> Result<(), CallbackFailure> {
    let cursor = database
        .raw_query(
            &units("SELECT DISTINCT accountName,accountType FROM directories"),
            None,
        )
        .map_err(CursorError::into_callback_failure)?;
    let body: Result<(), CallbackFailure> = (|| {
        cursor
            .move_to_position(-1)
            .map_err(CursorError::into_callback_failure)?;
        while cursor
            .move_to_next()
            .map_err(CursorError::into_callback_failure)?
        {
            let name = cursor
                .string(0)
                .map_err(CursorError::into_callback_failure)?;
            let kind = cursor
                .string(1)
                .map_err(CursorError::into_callback_failure)?;
            let account = AccountWithDataSet::new(name.as_deref(), kind.as_deref(), None)?;
            if account.is_local(AccountWithDataSet::local()?)
                || account.in_system_accounts(accounts)
            {
                continue;
            }
            database
                .exec_sql(
                    &units("DELETE FROM directories WHERE accountName=? AND accountType=?"),
                    &[
                        account.name().map_or(
                            native_sqlite_runtime_client::BindValue::Null,
                            native_sqlite_runtime_client::BindValue::Text,
                        ),
                        account.account_type().map_or(
                            native_sqlite_runtime_client::BindValue::Null,
                            native_sqlite_runtime_client::BindValue::Text,
                        ),
                    ],
                )
                .map_err(DatabaseError::into_callback_failure)?;
        }
        Ok(())
    })();
    cursor.close().map_err(CursorError::into_callback_failure)?;
    body
}
fn update_all_visible(
    helper: &super::contacts_database::ContactsDatabaseHelper,
) -> Result<(), CallbackFailure> {
    // Original updateAllVisible first obtains the same helper writable DB, then
    // updateCustomContactVisibility independently resolves GroupMembership MIME.
    let database = helper
        .writable()
        .map_err(DatabaseError::into_callback_failure)?;
    let mime = helper.mime_type_id(Some(&units("vnd.android.cursor.item/group_membership")))?;
    let argument = units(&mime.to_string());
    let visible = concat!("SELECT MAX((SELECT (CASE WHEN (CASE WHEN COUNT(groups._id)=0 THEN ungrouped_visible",
        " ELSE MAX(group_visible)END)=1 THEN 1 ELSE 0 END) FROM raw_contacts JOIN accounts ON (raw_contacts.account_id=accounts._id)",
        "LEFT OUTER JOIN data ON (data.mimetype_id=? AND data.raw_contact_id = raw_contacts._id) ",
        "LEFT OUTER JOIN groups ON (groups._id = data.data1) WHERE raw_contacts._id=outer_raw_contacts._id))",
        " FROM raw_contacts AS outer_raw_contacts WHERE contact_id=contacts._id GROUP BY contact_id");
    for sql in [
        format!("DELETE FROM visible_contacts WHERE _id IN(SELECT _id FROM contacts WHERE ({visible})=0) "),
        format!("INSERT INTO visible_contacts SELECT _id FROM contacts WHERE _id NOT IN visible_contacts AND ({visible})=1 "),
    ] {
        database.exec_sql(&units(&sql), &[native_sqlite_runtime_client::BindValue::Text(&argument)])
            .map_err(DatabaseError::into_callback_failure)?;
    }
    Ok(())
}
fn update_count(
    provider: &Arc<ContactsProvider2>,
    accounts: &[Account],
) -> Result<(), CallbackFailure> {
    let mut count = 0_i32;
    for account in accounts {
        match native_content_resolver_sdk::get_is_syncable(account, &units("com.android.contacts"))
        {
            Ok(value) if value > 0 => count = count.wrapping_add(1),
            Ok(_) => {}
            Err(original) if native_binder_failure_sdk::is_remote_callback_failure(&original) => {
                let readout = native_throwable_sdk::borrowed_readout(&original)
                    .expect("same original RemoteException readout");
                unsafe {
                    native_log_output::write_exception_utf16(
                        native_log_output::MAIN,
                        6,
                        &units("ContactsProvider"),
                        &units("Cannot obtain sync flag for account"),
                        readout,
                    )?;
                }
            }
            Err(original) => return Err(original),
        }
    }
    lock(&provider.fields).contacts_account_count = count;
    Ok(())
}
