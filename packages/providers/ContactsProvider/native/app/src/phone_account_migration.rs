// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneAccountHandleMigrationUtils's original persisted pending-status and
//! transactional update bodies, shared by the Contacts and CallLog helpers in
//! this one original APP. Subscription state remains the real Framework client.
use native_content_values_client::ContentValues;
use native_context_sdk::{Context, SubscriptionManager};
use native_database_cursor_client::CursorError;
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
use native_sqlite_runtime_client::{Database, DatabaseError};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
pub(crate) const TELEPHONY_COMPONENT: &str =
    "com.android.phone/com.android.services.telephony.TelephonyConnectionService";

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Contacts,
    CallLog,
}
impl Kind {
    fn fields(
        self,
    ) -> (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ) {
        match self {
            Self::Contacts => (
                "data",
                "is_preferred_phone_account_migration_pending",
                "preferred_phone_account_component_name",
                "preferred_phone_account_id",
                "PhoneAccountHandleMigrationUtils_ContactsDatabaseHelper",
            ),
            Self::CallLog => (
                "calls",
                "is_call_log_phone_account_migration_pending",
                "subscription_component_name",
                "subscription_id",
                "PhoneAccountHandleMigrationUtils_CallLogDatabaseHelper",
            ),
        }
    }
}

pub(crate) struct PhoneAccountMigration {
    kind: Kind,
    preferences: NativeSharedPreferences,
    subscriptions: SubscriptionManager,
}
impl PhoneAccountMigration {
    pub(crate) fn new(context: &Context, kind: Kind) -> Result<Self, CallbackFailure> {
        let preferences = context
            .default_shared_preferences()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let subscriptions = context
            .subscription_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Self {
            kind,
            preferences,
            subscriptions,
        })
    }

    fn log(&self, message: &[u16]) -> Result<(), CallbackFailure> {
        native_log_output::info_nullable(
            native_log_output::MAIN,
            Some(&units(self.kind.fields().4)),
            Some(message),
        )?;
        Ok(())
    }

    pub(crate) fn mark_all_telephony_pending(
        &self,
        database: &Database,
    ) -> Result<(), CallbackFailure> {
        let (table, pending, component, _, _) = self.kind.fields();
        let values = ContentValues::new()?;
        values.put_integer(Some(&units(pending)), Some(1))?;
        let selection = units(&format!("{component} = ?"));
        let telephony = units(TELEPHONY_COMPONENT);
        database
            .begin_transaction()
            .map_err(DatabaseError::into_callback_failure)?;
        let result = (|| {
            let count = database
                .update_content_values(
                    &units(table),
                    &values,
                    Some(&selection),
                    &[Some(&telephony)],
                )
                .map_err(DatabaseError::into_callback_failure)?;
            self.log(&units(&format!(
                "markAllTelephonyPhoneAccountsPendingMigration count: {count}"
            )))?;
            database
                .set_transaction_successful()
                .map_err(DatabaseError::into_callback_failure)
        })();
        database
            .end_transaction()
            .map_err(DatabaseError::into_callback_failure)?;
        result
    }

    pub(crate) fn set_pending(&self, status: bool) -> Result<(), CallbackFailure> {
        self.preferences
            .edit()?
            .put_boolean(self.kind.fields().1, status)?
            .apply()
    }

    pub(crate) fn is_pending(&self) -> Result<bool, CallbackFailure> {
        self.preferences.get_boolean(self.kind.fields().1, false)
    }

    pub(crate) fn update_pending(&self, database: &Database) -> Result<(), CallbackFailure> {
        let (table, pending, _, _, _) = self.kind.fields();
        let count = database
            .long_for_query(
                &units(&format!(
                    "SELECT COUNT(DISTINCT _id) FROM {table} WHERE {pending} == 1"
                )),
                &[],
            )
            .map_err(DatabaseError::into_callback_failure)?;
        if count > 0 {
            self.log(&units(
                "updatePhoneAccountHandleMigrationPendingStatus true",
            ))?;
            self.set_pending(true)
        } else {
            self.log(&units(
                "updatePhoneAccountHandleMigrationPendingStatus false",
            ))?;
            self.set_pending(false)
        }
    }

    pub(crate) fn migrate_pending(
        &self,
        icc_id: Option<&[u16]>,
        sub_id: Option<&[u16]>,
        database: &Database,
    ) -> Result<(), CallbackFailure> {
        let (table, pending, _, account_id, _) = self.kind.fields();
        let values = ContentValues::new()?;
        values.put_string(Some(&units(account_id)), sub_id)?;
        values.put_integer(Some(&units(pending)), Some(0))?;
        let selection = units(&format!("{account_id} LIKE ? AND {pending} = ?"));
        let one = units("1");
        database
            .begin_transaction()
            .map_err(DatabaseError::into_callback_failure)?;
        let result = (|| {
            let count = database
                .update_content_values(
                    &units(table),
                    &values,
                    Some(&selection),
                    &[icc_id, Some(&one)],
                )
                .map_err(DatabaseError::into_callback_failure)?;
            let mut message = units("migrated pending PhoneAccountHandle subId: ");
            message.extend_from_slice(sub_id.unwrap_or(&[110, 117, 108, 108]));
            message.extend(units(&format!(" count: {count}")));
            self.log(&message)?;
            database
                .set_transaction_successful()
                .map_err(DatabaseError::into_callback_failure)
        })();
        database
            .end_transaction()
            .map_err(DatabaseError::into_callback_failure)?;
        result?;
        self.update_pending(database)
    }

    pub(crate) fn migrate_icc_to_sub_id(&self, database: &Database) -> Result<(), CallbackFailure> {
        let (table, pending, _, account_id, _) = self.kind.fields();
        let cursor = database
            .raw_query(
                &units(&format!(
                    "SELECT DISTINCT {account_id} FROM {table} WHERE {pending} = 1"
                )),
                None,
            )
            .map_err(CursorError::into_callback_failure)?;
        // The real subscription call precedes the first Cursor position/read,
        // even when the database later proves to contain no pending rows.
        let mut migrate = Vec::<(Vec<u16>, Vec<u16>)>::new();
        let body: Result<(), CallbackFailure> = (|| {
            let subscriptions = self
                .subscriptions
                .all_subscription_info_list()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            cursor
                .move_to_position(-1)
                .map_err(CursorError::into_callback_failure)?;
            while cursor
                .move_to_next()
                .map_err(CursorError::into_callback_failure)?
            {
                if cursor
                    .is_null(0)
                    .map_err(CursorError::into_callback_failure)?
                {
                    continue;
                }
                let icc = cursor
                    .string(0)
                    .map_err(CursorError::into_callback_failure)?;
                let mut sub_id = None;
                for info in &subscriptions {
                    // Preserve true null elements and null ICC fields. Neither
                    // becomes an empty list/string or a guessed subscription id.
                    let info = info
                        .as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let prefix = info.icc_id.as_deref();
                    let icc = icc
                        .as_deref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let prefix = prefix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if icc.starts_with(prefix) {
                        self.log(&units(&format!(
                            "getSubIdForIccId: Found subscription ID to migrate: {}",
                            info.subscription_id
                        )))?;
                        sub_id = Some(units(&info.subscription_id.to_string()));
                        break;
                    }
                }
                if let (Some(icc), Some(sub_id)) = (icc.filter(|icc| !icc.is_empty()), sub_id) {
                    if let Some((_, previous)) =
                        migrate.iter_mut().find(|(stored, _)| *stored == icc)
                    {
                        *previous = sub_id.clone();
                    } else {
                        migrate.push((icc, sub_id.clone()));
                    }
                    let mut message = units("migrateIccIdToSubId(db): found subId: ");
                    message.extend(sub_id);
                    self.log(&message)?;
                }
            }
            Ok(())
        })();
        cursor.close().map_err(CursorError::into_callback_failure)?;
        body?;
        // Private original HashMap<String,String> iteration: spread hash bucket
        // order, stable equal-bucket insertion order after capacity growth.
        let mut capacity = 16_usize;
        while migrate.len() > capacity * 3 / 4 {
            capacity *= 2;
        }
        let bucket = |key: &[u16]| {
            let hash = key.iter().fold(0_u32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(u32::from(*unit))
            });
            ((hash ^ (hash >> 16)) as usize) & (capacity - 1)
        };
        migrate.sort_by_key(|(key, _)| bucket(key));
        for (icc, sub_id) in migrate {
            self.migrate_pending(Some(&icc), Some(&sub_id), database)?;
        }
        Ok(())
    }
}
