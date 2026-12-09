// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical Native form of Android 14 `AccountsDb`.
//!
//! The DE database is the only open authority connection. After unlock, CE is attached as
//! `ceDb`, preserving AOSP's atomic transactions across account identity and secrets.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_account_state::model::{Account, AccountError, AccountKey, AccountRecord};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use native_core_oj::native_integer_hash_map::LinkedStringMap;

const PRE_N_DATABASE_VERSION: i32 = 9;
const CE_DATABASE_VERSION: i32 = 10;
const DE_DATABASE_VERSION: i32 = 3;
const MAX_DEBUG_DB_SIZE: i64 = 64;
const META_AUTH_UID_PREFIX: &str = "auth_uid_for_type:";

pub const DEBUG_ACTION_SET_PASSWORD: &str = "action_set_password";
pub const DEBUG_ACTION_CLEAR_PASSWORD: &str = "action_clear_password";
pub const DEBUG_ACTION_ACCOUNT_ADD: &str = "action_account_add";
pub const DEBUG_ACTION_ACCOUNT_REMOVE: &str = "action_account_remove";
pub const DEBUG_ACTION_ACCOUNT_REMOVE_DE: &str = "action_account_remove_de";
pub const DEBUG_ACTION_AUTHENTICATOR_REMOVE: &str = "action_authenticator_remove";
pub const DEBUG_ACTION_ACCOUNT_RENAME: &str = "action_account_rename";
pub const DEBUG_ACTION_CALLED_ACCOUNT_ADD: &str = "action_called_account_add";
pub const DEBUG_ACTION_CALLED_ACCOUNT_REMOVE: &str = "action_called_account_remove";
pub const DEBUG_ACTION_SYNC_DE_CE_ACCOUNTS: &str = "action_sync_de_ce_accounts";
pub const DEBUG_ACTION_CALLED_START_ACCOUNT_ADD: &str = "action_called_start_account_add";
pub const DEBUG_ACTION_CALLED_ACCOUNT_SESSION_FINISH: &str = "action_called_account_session_finish";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountsPaths {
    pub user_id: u32,
    pub pre_n: PathBuf,
    pub legacy_system_pre_n: Option<PathBuf>,
    pub de: PathBuf,
    pub ce: PathBuf,
}

impl AccountsPaths {
    pub fn under_data(data: impl AsRef<Path>, user_id: u32) -> Self {
        let data = data.as_ref();
        Self {
            user_id,
            pre_n: data
                .join("system")
                .join("users")
                .join(user_id.to_string())
                .join("accounts.db"),
            legacy_system_pre_n: (user_id == 0).then(|| data.join("system").join("accounts.db")),
            de: data
                .join("system_de")
                .join(user_id.to_string())
                .join("accounts_de.db"),
            ce: data
                .join("system_ce")
                .join(user_id.to_string())
                .join("accounts_ce.db"),
        }
    }
}

pub struct AccountsDb {
    connection: Connection,
    paths: AccountsPaths,
    ce_attached: bool,
    debug_insertion_point: Option<i64>,
}

/// Metadata parser outcome crossing only this DB's short Rust storage loan.
/// The original Integer constructor is invoked after that loan ends, while the
/// caller still holds dbLock -> cacheLock. No later SQL row is read on failure.
pub enum AuthenticatorUidError {
    Database(rusqlite::Error),
    InvalidUid(Vec<u16>),
}
impl From<rusqlite::Error> for AuthenticatorUidError {
    fn from(error: rusqlite::Error) -> Self { Self::Database(error) }
}
impl AuthenticatorUidError {
    pub fn into_account_error(self) -> AccountError {
        match self {
            Self::Database(error) => error.into(),
            Self::InvalidUid(input) => AccountError::from_callback_failure(
                native_core_oj::native_integer_sdk_owner::parse_int(Some(&input))
                    .expect_err("same original Integer parser rejected this metadata row")),
        }
    }
}

impl AccountsDb {
    /// Opens/creates DE and upgrades the pre-N database before copying its non-secret tables.
    pub fn open(
        paths: AccountsPaths,
        legacy_authenticator_uids: &BTreeMap<String, u32>,
    ) -> Result<Self, AccountError> {
        migrate_system_user_pre_n_if_needed(&paths)?;
        ensure_parent(&paths.de)?;
        let de_existed = paths.de.exists();
        let connection = match (|| -> Result<Connection, AccountError> {
            let mut connection = Connection::open(&paths.de)?;
            configure_connection(&connection)?;
            prepare_de_database(&mut connection, de_existed)?;

            if !de_existed && paths.pre_n.exists() {
                upgrade_pre_n_database(&paths.pre_n, legacy_authenticator_uids)?;
                migrate_pre_n_to_de(&mut connection, &paths.pre_n)?;
            }
            Ok(connection)
        })() {
            Ok(connection) => connection,
            Err(error) => {
                // A failed first migration must remain retryable. Leaving a freshly-created DE
                // file here would suppress the next pre-N migration and strand the account data.
                if !de_existed {
                    delete_sqlite_database(&paths.de);
                }
                return Err(error);
            }
        };

        Ok(Self {
            connection,
            paths,
            ce_attached: false,
            debug_insertion_point: None,
        })
    }

    pub fn is_ce_attached(&self) -> bool {
        self.ce_attached
    }

    /// Creates/upgrades CE, attaches it to DE, then removes the copied legacy database.
    pub fn attach_ce(&mut self) -> Result<Vec<Account>, AccountError> {
        if self.ce_attached {
            return Ok(Vec::new());
        }
        ensure_parent(&self.paths.ce)?;
        let mut remove_old = false;
        if !self.paths.ce.exists() && self.paths.pre_n.exists() {
            if let Err(error) = fs::copy(&self.paths.pre_n, &self.paths.ce) {
                delete_sqlite_database(&self.paths.ce);
                return Err(AccountError::Database(format!(
                    "cannot copy legacy account DB {} to CE {}: {error}",
                    self.paths.pre_n.display(),
                    self.paths.ce.display()
                )));
            }
            remove_old = true;
        }

        if let Err(error) = (|| -> Result<(), AccountError> {
            let mut ce = Connection::open(&self.paths.ce)?;
            configure_connection(&ce)?;
            prepare_ce_database(&mut ce)?;
            Ok(())
        })() {
            if remove_old {
                delete_sqlite_database(&self.paths.ce);
            }
            return Err(error);
        }

        if let Err(error) = self.connection.execute(
            "ATTACH DATABASE ?1 AS ceDb",
            params![self.paths.ce.to_string_lossy().as_ref()],
        ) {
            if remove_old {
                delete_sqlite_database(&self.paths.ce);
            }
            return Err(error.into());
        }
        self.ce_attached = true;

        if remove_old {
            delete_sqlite_database(&self.paths.pre_n);
        }

        self.find_ce_accounts_not_in_de()
    }

    pub fn all_de_accounts(&self) -> Result<Vec<AccountRecord>, AccountError> {
        let mut statement = self.connection.prepare(
            "SELECT _id,name,type,previous_name,last_password_entry_time_millis_epoch \
             FROM accounts ORDER BY _id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(AccountRecord {
                id: row.get(0)?,
                account: Account {
                    name: row.get(1)?,
                    account_type: row.get(2)?,
                    access_id: None,
                },
                previous_name: row.get(3)?,
                last_password_entry_time_millis: row.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn account_count(&self) -> Result<usize, AccountError> {
        let count: i64 = self
            .connection
            .query_row("SELECT COUNT(*) FROM accounts", [], |row| row.get(0))?;
        usize::try_from(count)
            .map_err(|_| AccountError::Database(format!("invalid account count {count}")))
    }

    pub fn find_de_account_id(&self, account: &Account) -> Result<Option<i64>, AccountError> {
        self.connection
            .query_row(
                "SELECT _id FROM accounts WHERE name=?1 AND type=?2",
                params![account.name, account.account_type],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_de_account_by_id(&self, account_id: i64) -> Result<Option<Account>, AccountError> {
        self.connection
            .query_row(
                "SELECT name,type FROM accounts WHERE _id=?1",
                params![account_id],
                |row| {
                    Ok(Account {
                        name: row.get(0)?,
                        account_type: row.get(1)?,
                        access_id: None,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn previous_name(&self, account: &Account) -> Result<Option<String>, AccountError> {
        self.connection
            .query_row(
                "SELECT previous_name FROM accounts WHERE name=?1 AND type=?2",
                params![account.name, account.account_type],
                |row| row.get(0),
            )
            .optional()
            .map(|value| value.flatten())
            .map_err(Into::into)
    }

    /// Atomically inserts CE secrets, the matching explicit DE id, extras, and visibility.
    pub fn add_account(
        &mut self,
        account: &Account,
        password: Option<&str>,
        extras: &BTreeMap<String, Option<String>>,
        visibility: &BTreeMap<String, i32>,
        now_epoch_millis: i64,
    ) -> Result<Option<i64>, AccountError> {
        self.require_ce()?;
        let transaction = self.connection.transaction()?;
        let inserted = transaction.execute(
            "INSERT OR IGNORE INTO ceDb.accounts(name,type,password) VALUES(?1,?2,?3)",
            params![account.name, account.account_type, password],
        )?;
        if inserted == 0 {
            transaction.rollback()?;
            return Ok(None);
        }
        let account_id = transaction.last_insert_rowid();
        let inserted_de = transaction.execute(
            "INSERT OR IGNORE INTO accounts(\
                 _id,name,type,last_password_entry_time_millis_epoch\
             ) VALUES(?1,?2,?3,?4)",
            params![
                account_id,
                account.name,
                account.account_type,
                now_epoch_millis
            ],
        )?;
        if inserted_de == 0 {
            transaction.rollback()?;
            return Ok(None);
        }
        for (key, value) in extras {
            transaction.execute(
                "INSERT INTO ceDb.extras(accounts_id,key,value) VALUES(?1,?2,?3)",
                params![account_id, key, value],
            )?;
        }
        for (package_name, value) in visibility {
            transaction.execute(
                "INSERT OR REPLACE INTO visibility(accounts_id,_package,value) \
                 VALUES(?1,?2,?3)",
                params![account_id, package_name, value],
            )?;
        }
        transaction.commit()?;
        Ok(Some(account_id))
    }

    /// removeAccountInternal always checks/deletes CE by name/type when attached, even after
    /// the DE account was deleted while the user was locked. Both mutations use one transaction.
    pub fn delete_account(&mut self, account: &Account) -> Result<Option<i64>, AccountError> {
        let account_id = self.find_de_account_id(account)?;
        let transaction = self.connection.transaction()?;
        let deleted = match account_id {
            Some(account_id) => transaction.execute("DELETE FROM accounts WHERE _id=?1", params![account_id])?,
            None => 0,
        };
        if self.ce_attached {
            transaction.execute("DELETE FROM ceDb.accounts WHERE name=?1 AND type=?2",
                params![account.name, account.account_type])?;
        }
        transaction.commit()?;
        Ok(account_id.filter(|_| deleted > 0))
    }

    /// validateAccountsInternal removes the CE row with the original DE ID, not the separate
    /// removeAccountInternal name/type lookup used by CE-orphan reconciliation.
    pub fn delete_account_for_authenticator_removal(&mut self, account_id: i64,
        user_unlocked: bool) -> Result<(), AccountError> {
        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM accounts WHERE _id=?1", params![account_id])?;
        if user_unlocked {
            transaction.execute(
                "DELETE FROM ceDb.accounts WHERE _id=?1",
                params![account_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn delete_ce_account(&mut self, account_id: i64) -> Result<bool, AccountError> {
        self.require_ce()?;
        Ok(self.connection.execute(
            "DELETE FROM ceDb.accounts WHERE _id=?1",
            params![account_id],
        )? > 0)
    }

    pub fn rename_account(
        &mut self,
        account: &Account,
        new_name: &str,
    ) -> Result<Option<Account>, AccountError> {
        self.require_ce()?;
        let Some(account_id) = self.find_de_account_id(account)? else {
            return Ok(None);
        };
        let transaction = self.connection.transaction()?;
        if transaction.execute(
            "UPDATE ceDb.accounts SET name=?1 WHERE _id=?2",
            params![new_name, account_id],
        )? == 0
        {
            transaction.rollback()?;
            return Ok(None);
        }
        if transaction.execute(
            "UPDATE accounts SET name=?1,previous_name=?2 WHERE _id=?3",
            params![new_name, account.name, account_id],
        )? == 0
        {
            transaction.rollback()?;
            return Ok(None);
        }
        transaction.commit()?;
        Ok(Some(Account {
            name: new_name.to_owned(),
            account_type: account.account_type.clone(),
            access_id: None,
        }))
    }

    pub fn password(&self, account: &Account) -> Result<Option<String>, AccountError> {
        self.require_ce()?;
        self.connection
            .query_row(
                "SELECT password FROM ceDb.accounts WHERE name=?1 AND type=?2",
                params![account.name, account.account_type],
                |row| row.get(0),
            )
            .optional()
            .map(|value| value.flatten())
            .map_err(Into::into)
    }

    /// Changes the password and clears every persisted auth token atomically.
    pub fn set_password(
        &mut self,
        account: &Account,
        password: Option<&str>,
    ) -> Result<bool, AccountError> {
        self.require_ce()?;
        let Some(account_id) = self.find_de_account_id(account)? else {
            return Ok(false);
        };
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE ceDb.accounts SET password=?1 WHERE _id=?2",
            params![password, account_id],
        )? > 0;
        if changed {
            transaction.execute(
                "DELETE FROM ceDb.authtokens WHERE accounts_id=?1",
                params![account_id],
            )?;
        }
        transaction.commit()?;
        Ok(changed)
    }

    pub fn user_data(&self, account: &Account, key: &str) -> Result<Option<String>, AccountError> {
        self.require_ce()?;
        self.connection
            .query_row(
                "SELECT value FROM ceDb.extras WHERE accounts_id=(\
                    SELECT _id FROM ceDb.accounts WHERE name=?1 AND type=?2\
                 ) AND key=?3",
                params![account.name, account.account_type, key],
                |row| row.get(0),
            )
            .optional()
            .map(|value| value.flatten())
            .map_err(Into::into)
    }

    pub fn all_user_data(
        &self,
        account: &Account,
    ) -> Result<BTreeMap<String, Option<String>>, AccountError> {
        self.require_ce()?;
        let mut statement = self.connection.prepare(
            "SELECT key,value FROM ceDb.extras WHERE accounts_id=(\
                 SELECT _id FROM ceDb.accounts WHERE name=?1 AND type=?2\
             )",
        )?;
        let rows = statement.query_map(params![account.name, account.account_type], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        let mut values = BTreeMap::new();
        for row in rows {
            let (key, value) = row?;
            values.insert(key, value);
        }
        Ok(values)
    }

    pub fn set_user_data(
        &mut self,
        account: &Account,
        key: &str,
        value: Option<&str>,
    ) -> Result<bool, AccountError> {
        self.require_ce()?;
        let Some(account_id) = self.find_de_account_id(account)? else {
            return Ok(false);
        };
        self.connection.execute(
            "INSERT INTO ceDb.extras(accounts_id,key,value) VALUES(?1,?2,?3) \
             ON CONFLICT(accounts_id,key) DO UPDATE SET value=excluded.value",
            params![account_id, key, value],
        )?;
        Ok(true)
    }

    pub fn auth_token(
        &self,
        account: &Account,
        token_type: &str,
    ) -> Result<Option<String>, AccountError> {
        self.require_ce()?;
        self.connection
            .query_row(
                "SELECT authtoken FROM ceDb.authtokens WHERE accounts_id=(\
                    SELECT _id FROM ceDb.accounts WHERE name=?1 AND type=?2\
                 ) AND type=?3",
                params![account.name, account.account_type, token_type],
                |row| row.get(0),
            )
            .optional()
            .map(|value| value.flatten())
            .map_err(Into::into)
    }

    pub fn all_auth_tokens(
        &self,
        account: &Account,
    ) -> Result<BTreeMap<String, Option<String>>, AccountError> {
        self.require_ce()?;
        let mut statement = self.connection.prepare(
            "SELECT type,authtoken FROM ceDb.authtokens WHERE accounts_id=(\
                 SELECT _id FROM ceDb.accounts WHERE name=?1 AND type=?2\
             )",
        )?;
        let rows = statement.query_map(params![account.name, account.account_type], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        let mut tokens = BTreeMap::new();
        for row in rows {
            let (token_type, token) = row?;
            tokens.insert(token_type, token);
        }
        Ok(tokens)
    }

    pub fn set_auth_token(
        &mut self,
        account: &Account,
        token_type: &str,
        auth_token: Option<&str>,
    ) -> Result<bool, AccountError> {
        self.require_ce()?;
        let Some(account_id) = self.find_de_account_id(account)? else {
            return Ok(false);
        };
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM ceDb.authtokens WHERE accounts_id=?1 AND type=?2",
            params![account_id, token_type],
        )?;
        transaction.execute(
            "INSERT INTO ceDb.authtokens(accounts_id,type,authtoken) VALUES(?1,?2,?3)",
            params![account_id, token_type, auth_token],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    /// Deletes every persisted token with the same value and account type.
    pub fn invalidate_auth_token(
        &mut self,
        account_type: &str,
        auth_token: &str,
    ) -> Result<Vec<(AccountKey, String)>, AccountError> {
        self.require_ce()?;
        let mut statement = self.connection.prepare(
            "SELECT a.name,a.type,t.type,t._id FROM ceDb.accounts a \
             JOIN ceDb.authtokens t ON a._id=t.accounts_id \
             WHERE t.authtoken=?1 AND a.type=?2",
        )?;
        let rows = statement.query_map(params![auth_token, account_type], |row| {
            Ok((
                AccountKey {
                    name: row.get(0)?,
                    account_type: row.get(1)?,
                },
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let matches = rows.collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let transaction = self.connection.transaction()?;
        for (_, _, token_id) in &matches {
            transaction.execute(
                "DELETE FROM ceDb.authtokens WHERE _id=?1",
                params![token_id],
            )?;
        }
        transaction.commit()?;
        Ok(matches
            .into_iter()
            .map(|(account, token_type, _)| (account, token_type))
            .collect())
    }

    pub fn visibility(
        &self,
        account: &Account,
        package_name: &str,
    ) -> Result<Option<i32>, AccountError> {
        self.connection
            .query_row(
                "SELECT value FROM visibility WHERE accounts_id=(\
                    SELECT _id FROM accounts WHERE name=?1 AND type=?2\
                 ) AND _package=?3",
                params![account.name, account.account_type, package_name],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn all_visibility_for_account(
        &self,
        account: &Account,
    ) -> Result<BTreeMap<String, i32>, AccountError> {
        let mut statement = self.connection.prepare(
            "SELECT _package,value FROM visibility WHERE accounts_id=(\
                 SELECT _id FROM accounts WHERE name=?1 AND type=?2\
             ) ORDER BY _package",
        )?;
        let rows = statement.query_map(params![account.name, account.account_type], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i32>(1)?))
        })?;
        rows.collect::<Result<BTreeMap<_, _>, _>>()
            .map_err(Into::into)
    }

    pub fn all_visibility(
        &self,
    ) -> Result<BTreeMap<AccountKey, BTreeMap<String, i32>>, AccountError> {
        let mut statement = self.connection.prepare(
            "SELECT a.name,a.type,v._package,v.value FROM visibility v \
             JOIN accounts a ON a._id=v.accounts_id ORDER BY a._id,v._package",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                AccountKey {
                    name: row.get(0)?,
                    account_type: row.get(1)?,
                },
                row.get::<_, String>(2)?,
                row.get::<_, i32>(3)?,
            ))
        })?;
        let mut values = BTreeMap::new();
        for row in rows {
            let (account, package, visibility) = row?;
            values
                .entry(account)
                .or_insert_with(BTreeMap::new)
                .insert(package, visibility);
        }
        Ok(values)
    }

    pub fn set_visibility(
        &mut self,
        account: &Account,
        package_name: &str,
        visibility: i32,
    ) -> Result<bool, AccountError> {
        let Some(account_id) = self.find_de_account_id(account)? else {
            return Ok(false);
        };
        self.connection.execute(
            "INSERT OR REPLACE INTO visibility(accounts_id,_package,value) VALUES(?1,?2,?3)",
            params![account_id, package_name, visibility],
        )?;
        Ok(true)
    }

    pub fn delete_visibility_for_package(
        &mut self,
        package_name: &str,
    ) -> Result<bool, AccountError> {
        Ok(self.connection.execute(
            "DELETE FROM visibility WHERE _package=?1",
            params![package_name],
        )? > 0)
    }

    pub fn has_grant(
        &self,
        account: &Account,
        token_type: Option<&str>,
        uid: u32,
    ) -> Result<bool, AccountError> {
        let count: i64 = if let Some(token_type) = token_type {
            self.connection.query_row(
                "SELECT COUNT(*) FROM grants g JOIN accounts a ON g.accounts_id=a._id \
                 WHERE g.uid=?1 AND g.auth_token_type=?2 AND a.name=?3 AND a.type=?4",
                params![uid, token_type, account.name, account.account_type],
                |row| row.get(0),
            )?
        } else {
            self.connection.query_row(
                "SELECT COUNT(*) FROM grants g JOIN accounts a ON g.accounts_id=a._id \
                 WHERE g.uid=?1 AND a.name=?2 AND a.type=?3",
                params![uid, account.name, account.account_type],
                |row| row.get(0),
            )?
        };
        Ok(count > 0)
    }

    pub fn set_grant(
        &mut self,
        account: &Account,
        token_type: &str,
        uid: u32,
        value: bool,
    ) -> Result<bool, AccountError> {
        let Some(account_id) = self.find_de_account_id(account)? else {
            return Ok(false);
        };
        let changed = if value {
            self.connection.execute(
                "INSERT OR IGNORE INTO grants(accounts_id,auth_token_type,uid) VALUES(?1,?2,?3)",
                params![account_id, token_type, uid],
            )?
        } else {
            self.connection.execute(
                "DELETE FROM grants WHERE accounts_id=?1 AND auth_token_type=?2 AND uid=?3",
                params![account_id, token_type, uid],
            )?
        };
        Ok(changed > 0)
    }

    pub fn all_grant_uids(&self) -> Result<BTreeSet<u32>, AccountError> {
        let mut statement = self
            .connection
            .prepare("SELECT uid FROM grants GROUP BY uid")?;
        let rows = statement.query_map([], |row| row.get::<_, u32>(0))?;
        rows.collect::<Result<BTreeSet<_>, _>>().map_err(Into::into)
    }

    pub fn delete_grants_by_uid(&mut self, uid: u32) -> Result<bool, AccountError> {
        Ok(self
            .connection
            .execute("DELETE FROM grants WHERE uid=?1", params![uid])?
            > 0)
    }

    pub fn all_account_grants(&self) -> Result<Vec<(String, u32)>, AccountError> {
        let mut statement = self
            .connection
            .prepare("SELECT a.name,g.uid FROM accounts a JOIN grants g ON g.accounts_id=a._id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn shared_accounts(&self) -> Result<Vec<Account>, AccountError> {
        let mut statement = self
            .connection
            .prepare("SELECT name,type FROM shared_accounts ORDER BY _id")?;
        let rows = statement.query_map([], |row| {
            Ok(Account {
                name: row.get(0)?,
                account_type: row.get(1)?,
                access_id: None,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn find_shared_account_id(&self, account: &Account) -> Result<Option<i64>, AccountError> {
        self.connection
            .query_row(
                "SELECT _id FROM shared_accounts WHERE name=?1 AND type=?2",
                params![account.name, account.account_type],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn add_shared_account(&mut self, account: &Account) -> Result<Option<i64>, AccountError> {
        let changed = self.connection.execute(
            "INSERT OR IGNORE INTO shared_accounts(name,type) VALUES(?1,?2)",
            params![account.name, account.account_type],
        )?;
        Ok((changed > 0).then(|| self.connection.last_insert_rowid()))
    }

    pub fn remove_shared_account(&mut self, account: &Account) -> Result<bool, AccountError> {
        Ok(self.connection.execute(
            "DELETE FROM shared_accounts WHERE name=?1 AND type=?2",
            params![account.name, account.account_type],
        )? > 0)
    }

    pub fn rename_shared_account(
        &mut self,
        account: &Account,
        new_name: &str,
    ) -> Result<bool, AccountError> {
        Ok(self.connection.execute(
            "UPDATE shared_accounts SET name=?1 WHERE name=?2 AND type=?3",
            params![new_name, account.name, account.account_type],
        )? > 0)
    }

    pub fn authenticator_uids(&self) -> Result<LinkedStringMap<u32>, AuthenticatorUidError> {
        let mut statement = self
            .connection
            .prepare("SELECT key,value FROM meta WHERE key LIKE ?1 ORDER BY key")?;
        let rows = statement.query_map(params![format!("{META_AUTH_UID_PREFIX}%")], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut result = LinkedStringMap::new();
        for row in rows {
            let (key, uid) = row?;
            let Some(account_type) = key.split(':').nth(1) else {
                continue;
            };
            if account_type.is_empty() || uid.is_empty() {
                continue;
            }
            let input: Vec<u16> = uid.to_utf16_vec();
            let uid = native_core_oj::native_decimal_parse::i32_from_utf16(&input)
                .ok_or(AuthenticatorUidError::InvalidUid(input))?;
            result.insert(account_type.to_owned(), uid as u32);
        }
        Ok(result)
    }

    pub fn set_authenticator_uid(
        &mut self,
        account_type: &str,
        uid: u32,
    ) -> Result<(), AccountError> {
        self.connection.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES(?1,?2)",
            params![
                format!("{META_AUTH_UID_PREFIX}{account_type}"),
                uid.to_string()
            ],
        )?;
        Ok(())
    }

    pub fn delete_authenticator_uid(
        &mut self,
        account_type: &str,
        uid: u32,
    ) -> Result<bool, AccountError> {
        Ok(self.connection.execute(
            "DELETE FROM meta WHERE key=?1 AND value=?2",
            params![
                format!("{META_AUTH_UID_PREFIX}{account_type}"),
                (uid as i32).to_string()
            ],
        )? > 0)
    }

    pub fn last_authenticated_time(&self, account: &Account) -> Result<Option<i64>, AccountError> {
        self.connection
            .query_row(
                "SELECT last_password_entry_time_millis_epoch FROM accounts \
                 WHERE name=?1 AND type=?2",
                params![account.name, account.account_type],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn update_last_authenticated_time(
        &mut self,
        account: &Account,
        now_epoch_millis: i64,
    ) -> Result<bool, AccountError> {
        Ok(self.connection.execute(
            "UPDATE accounts SET last_password_entry_time_millis_epoch=?1 \
             WHERE name=?2 AND type=?3",
            params![now_epoch_millis, account.name, account.account_type],
        )? > 0)
    }

    /// Writes one AOSP debug-table ring record. Timestamp formatting stays with the owner clock.
    pub fn record_debug(
        &mut self,
        account_id: i64,
        action: &str,
        timestamp: &str,
        caller_uid: u32,
        table_name: &str,
    ) -> Result<(), AccountError> {
        let insertion_point = match self.debug_insertion_point {
            Some(previous) => (previous + 1) % MAX_DEBUG_DB_SIZE,
            None => self.calculate_debug_insertion_point()?,
        };
        self.debug_insertion_point = Some(insertion_point);
        self.connection.execute(
            "INSERT OR REPLACE INTO debug_table \
             VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                account_id,
                action,
                timestamp,
                caller_uid,
                table_name,
                insertion_point
            ],
        )?;
        Ok(())
    }

    fn calculate_debug_insertion_point(&self) -> Result<i64, AccountError> {
        let count: i64 =
            self.connection
                .query_row("SELECT COUNT(*) FROM debug_table", [], |row| row.get(0))?;
        if count < MAX_DEBUG_DB_SIZE {
            return Ok(count);
        }
        self.connection
            .query_row(
                "SELECT primary_key FROM debug_table ORDER BY time,primary_key LIMIT 1",
                [],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    fn find_ce_accounts_not_in_de(&self) -> Result<Vec<Account>, AccountError> {
        self.require_ce()?;
        let mut statement = self.connection.prepare(
            "SELECT name,type FROM ceDb.accounts ce WHERE NOT EXISTS (\
                 SELECT _id FROM accounts de WHERE de._id=ce._id\
             )",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Account {
                name: row.get(0)?,
                account_type: row.get(1)?,
                access_id: None,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    fn require_ce(&self) -> Result<(), AccountError> {
        if self.ce_attached {
            Ok(())
        } else {
            Err(AccountError::UserLocked(self.paths.user_id))
        }
    }

    pub fn delete_ce_account_by_key(&mut self, account: &Account) -> Result<bool, AccountError> {
        self.require_ce()?;
        Ok(self.connection.execute(
            "DELETE FROM ceDb.accounts WHERE name=?1 AND type=?2",
            params![account.name, account.account_type],
        )? > 0)
    }
}

fn ensure_parent(path: &Path) -> Result<(), AccountError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

/// Android 14's Injector first moves the system user's pre-N database from
/// `/data/system/accounts.db` into `/data/system/users/0/accounts.db`. Do that before opening
/// DE so a failed later migration can be retried from the same source database.
fn migrate_system_user_pre_n_if_needed(paths: &AccountsPaths) -> Result<(), AccountError> {
    let Some(legacy) = &paths.legacy_system_pre_n else {
        return Ok(());
    };
    if paths.pre_n.exists() || !legacy.exists() {
        return Ok(());
    }
    ensure_parent(&paths.pre_n)?;
    fs::rename(legacy, &paths.pre_n).map_err(|error| {
        AccountError::Database(format!(
            "cannot migrate legacy account DB {} to {}: {error}",
            legacy.display(),
            paths.pre_n.display()
        ))
    })
}

fn configure_connection(connection: &Connection) -> Result<(), AccountError> {
    connection.busy_timeout(std::time::Duration::from_secs(30))?;
    Ok(())
}

fn user_version(connection: &Connection) -> Result<i32, AccountError> {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(Into::into)
}

fn prepare_de_database(connection: &mut Connection, existed: bool) -> Result<(), AccountError> {
    let version = user_version(connection)?;
    if !existed || version == 0 {
        let transaction = connection.transaction()?;
        if existed {
            // A previous interrupted Native/open attempt can leave version 0 with a partial
            // schema. SQLiteOpenHelper would have rolled its creation transaction back; reset
            // such residue inside this replacement transaction before recreating it.
            reset_database(&transaction)?;
        }
        create_de_schema(&transaction)?;
        transaction.pragma_update(None, "user_version", DE_DATABASE_VERSION)?;
        transaction.commit()?;
        return Ok(());
    }
    match version {
        DE_DATABASE_VERSION => Ok(()),
        1 => {
            let transaction = connection.transaction()?;
            create_visibility_schema(&transaction)?;
            transaction.pragma_update(None, "user_version", DE_DATABASE_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        2 => {
            let transaction = connection.transaction()?;
            transaction.execute_batch(
                "DROP TRIGGER IF EXISTS accountsDeleteVisibility;\
                 DROP TABLE IF EXISTS visibility;",
            )?;
            create_visibility_schema(&transaction)?;
            transaction.pragma_update(None, "user_version", DE_DATABASE_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        version if version > DE_DATABASE_VERSION => {
            let transaction = connection.transaction()?;
            reset_database(&transaction)?;
            create_de_schema(&transaction)?;
            transaction.pragma_update(None, "user_version", DE_DATABASE_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        other => Err(AccountError::Database(format!(
            "cannot upgrade DE account database version {other} to {DE_DATABASE_VERSION}"
        ))),
    }
}

fn create_de_schema(connection: &Connection) -> Result<(), AccountError> {
    connection.execute_batch(
        "CREATE TABLE accounts (\
             _id INTEGER PRIMARY KEY,\
             name TEXT NOT NULL,\
             type TEXT NOT NULL,\
             previous_name TEXT,\
             last_password_entry_time_millis_epoch INTEGER DEFAULT 0,\
             UNIQUE(name,type)\
         );\
         CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL,value TEXT);\
         CREATE TABLE grants (\
             accounts_id INTEGER NOT NULL,\
             auth_token_type STRING NOT NULL,\
             uid INTEGER NOT NULL,\
             UNIQUE(accounts_id,auth_token_type,uid)\
         );\
         CREATE TABLE shared_accounts (\
             _id INTEGER PRIMARY KEY AUTOINCREMENT,\
             name TEXT NOT NULL,\
             type TEXT NOT NULL,\
             UNIQUE(name,type)\
         );\
         CREATE TRIGGER accountsDelete DELETE ON accounts BEGIN \
             DELETE FROM grants WHERE accounts_id=OLD._id;\
         END;\
         CREATE TABLE debug_table (\
             _id INTEGER,\
             action_type TEXT NOT NULL,\
             time DATETIME,\
             caller_uid INTEGER NOT NULL,\
             table_name TEXT NOT NULL,\
             primary_key INTEGER PRIMARY KEY\
         );\
         CREATE INDEX timestamp_index ON debug_table(time);",
    )?;
    create_visibility_schema(connection)
}

fn create_visibility_schema(connection: &Connection) -> Result<(), AccountError> {
    connection.execute_batch(
        "CREATE TABLE visibility (\
             accounts_id INTEGER NOT NULL,\
             _package TEXT NOT NULL,\
             value INTEGER,\
             PRIMARY KEY(accounts_id,_package)\
         );\
         CREATE TRIGGER accountsDeleteVisibility DELETE ON accounts BEGIN \
             DELETE FROM visibility WHERE accounts_id=OLD._id;\
         END;",
    )?;
    Ok(())
}

fn prepare_ce_database(connection: &mut Connection) -> Result<(), AccountError> {
    let version = user_version(connection)?;
    match version {
        0 => {
            let transaction = connection.transaction()?;
            reset_database(&transaction)?;
            create_ce_schema(&transaction)?;
            transaction.pragma_update(None, "user_version", CE_DATABASE_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        CE_DATABASE_VERSION => Ok(()),
        9 => {
            let transaction = connection.transaction()?;
            transaction.execute_batch(
                "DROP TABLE IF EXISTS meta;\
                 DROP TABLE IF EXISTS shared_accounts;\
                 DROP TRIGGER IF EXISTS accountsDelete;\
                 CREATE TRIGGER accountsDelete DELETE ON accounts BEGIN \
                     DELETE FROM authtokens WHERE accounts_id=OLD._id;\
                     DELETE FROM extras WHERE accounts_id=OLD._id;\
                 END;\
                 DROP TABLE IF EXISTS grants;\
                 DROP TABLE IF EXISTS debug_table;",
            )?;
            transaction.pragma_update(None, "user_version", CE_DATABASE_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        version if version > CE_DATABASE_VERSION => {
            let transaction = connection.transaction()?;
            reset_database(&transaction)?;
            create_ce_schema(&transaction)?;
            transaction.pragma_update(None, "user_version", CE_DATABASE_VERSION)?;
            transaction.commit()?;
            Ok(())
        }
        other => Err(AccountError::Database(format!(
            "cannot upgrade CE account database version {other} to {CE_DATABASE_VERSION}"
        ))),
    }
}

fn create_ce_schema(connection: &Connection) -> Result<(), AccountError> {
    connection.execute_batch(
        "CREATE TABLE accounts (\
             _id INTEGER PRIMARY KEY AUTOINCREMENT,\
             name TEXT NOT NULL,\
             type TEXT NOT NULL,\
             password TEXT,\
             UNIQUE(name,type)\
         );\
         CREATE TABLE authtokens (\
             _id INTEGER PRIMARY KEY AUTOINCREMENT,\
             accounts_id INTEGER NOT NULL,\
             type TEXT NOT NULL,\
             authtoken TEXT,\
             UNIQUE(accounts_id,type)\
         );\
         CREATE TABLE extras (\
             _id INTEGER PRIMARY KEY AUTOINCREMENT,\
             accounts_id INTEGER,\
             key TEXT NOT NULL,\
             value TEXT,\
             UNIQUE(accounts_id,key)\
         );\
         CREATE TRIGGER accountsDelete DELETE ON accounts BEGIN \
             DELETE FROM authtokens WHERE accounts_id=OLD._id;\
             DELETE FROM extras WHERE accounts_id=OLD._id;\
         END;",
    )?;
    Ok(())
}

fn upgrade_pre_n_database(
    path: &Path,
    authenticator_uids: &BTreeMap<String, u32>,
) -> Result<(), AccountError> {
    let mut connection = Connection::open(path)?;
    configure_connection(&connection)?;
    let mut version = user_version(&connection)?;
    if version == PRE_N_DATABASE_VERSION {
        return Ok(());
    }
    let transaction = connection.transaction()?;
    if version == 1 {
        version = 2;
    }
    if version == 2 {
        transaction.execute_batch(
            "CREATE TABLE grants (\
                 accounts_id INTEGER NOT NULL,auth_token_type STRING NOT NULL,\
                 uid INTEGER NOT NULL,UNIQUE(accounts_id,auth_token_type,uid)\
             );\
             DROP TRIGGER accountsDelete;\
             CREATE TRIGGER accountsDelete DELETE ON accounts BEGIN \
                 DELETE FROM authtokens WHERE accounts_id=OLD._id;\
                 DELETE FROM extras WHERE accounts_id=OLD._id;\
                 DELETE FROM grants WHERE accounts_id=OLD._id;\
             END;",
        )?;
        version = 3;
    }
    if version == 3 {
        transaction.execute(
            "UPDATE accounts SET type='com.google' WHERE type='com.google.GAIA'",
            [],
        )?;
        version = 4;
    }
    if version == 4 {
        transaction.execute_batch(
            "CREATE TABLE shared_accounts (\
                 _id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL,type TEXT NOT NULL,\
                 UNIQUE(name,type)\
             );",
        )?;
        version = 5;
    }
    if version == 5 {
        transaction.execute_batch("ALTER TABLE accounts ADD COLUMN previous_name TEXT;")?;
        version = 6;
    }
    if version == 6 {
        transaction.execute_batch(
            "ALTER TABLE accounts ADD COLUMN \
             last_password_entry_time_millis_epoch INTEGER DEFAULT 0;",
        )?;
        version = 7;
    }
    if version == 7 {
        transaction.execute_batch(
            "CREATE TABLE debug_table (\
                 _id INTEGER,action_type TEXT NOT NULL,time DATETIME,caller_uid INTEGER NOT NULL,\
                 table_name TEXT NOT NULL,primary_key INTEGER PRIMARY KEY\
             );\
             CREATE INDEX timestamp_index ON debug_table(time);",
        )?;
        version = 8;
    }
    if version == 8 {
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY NOT NULL,value TEXT);",
        )?;
        for (account_type, uid) in authenticator_uids {
            transaction.execute(
                "INSERT OR REPLACE INTO meta(key,value) VALUES(?1,?2)",
                params![
                    format!("{META_AUTH_UID_PREFIX}{account_type}"),
                    uid.to_string()
                ],
            )?;
        }
        version = 9;
    }
    if version != PRE_N_DATABASE_VERSION {
        return Err(AccountError::Database(format!(
            "cannot upgrade pre-N account database version {version} to {PRE_N_DATABASE_VERSION}"
        )));
    }
    transaction.pragma_update(None, "user_version", PRE_N_DATABASE_VERSION)?;
    transaction.commit()?;
    Ok(())
}

fn migrate_pre_n_to_de(connection: &mut Connection, pre_n: &Path) -> Result<(), AccountError> {
    connection.execute(
        "ATTACH DATABASE ?1 AS preNDb",
        params![pre_n.to_string_lossy().as_ref()],
    )?;
    let result = (|| -> Result<(), AccountError> {
        let transaction = connection.transaction()?;
        transaction.execute_batch(
            "INSERT INTO accounts(\
                 _id,name,type,previous_name,last_password_entry_time_millis_epoch\
             ) SELECT _id,name,type,previous_name,last_password_entry_time_millis_epoch \
               FROM preNDb.accounts;\
             INSERT INTO shared_accounts(_id,name,type) \
               SELECT _id,name,type FROM preNDb.shared_accounts;\
             INSERT INTO debug_table(\
                 _id,action_type,time,caller_uid,table_name,primary_key\
             ) SELECT _id,action_type,time,caller_uid,table_name,primary_key \
               FROM preNDb.debug_table;\
             INSERT INTO grants(accounts_id,auth_token_type,uid) \
               SELECT accounts_id,auth_token_type,uid FROM preNDb.grants;\
             INSERT INTO meta(key,value) SELECT key,value FROM preNDb.meta;",
        )?;
        transaction.commit()?;
        Ok(())
    })();
    let detach = connection.execute_batch("DETACH DATABASE preNDb;");
    result?;
    detach?;
    Ok(())
}

fn reset_database(connection: &Connection) -> Result<(), AccountError> {
    let table_names = sqlite_objects(connection, "table")?;
    for name in table_names {
        if matches!(name.as_str(), "android_metadata" | "sqlite_sequence") {
            continue;
        }
        connection.execute_batch(&format!("DROP TABLE IF EXISTS {}", quote_identifier(&name)))?;
    }
    for name in sqlite_objects(connection, "trigger")? {
        connection.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS {}",
            quote_identifier(&name)
        ))?;
    }
    Ok(())
}

fn sqlite_objects(connection: &Connection, object_type: &str) -> Result<Vec<String>, AccountError> {
    let mut statement =
        connection.prepare("SELECT name FROM sqlite_master WHERE type=?1 ORDER BY name")?;
    let rows = statement.query_map(params![object_type], |row| row.get(0))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn delete_sqlite_database(path: &Path) {
    let _ = fs::remove_file(path);
    let display = path.to_string_lossy();
    let _ = fs::remove_file(format!("{display}-journal"));
    let _ = fs::remove_file(format!("{display}-shm"));
    let _ = fs::remove_file(format!("{display}-wal"));
}
