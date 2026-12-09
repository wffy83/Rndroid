// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! General API-34 System/Global/Secure/SSAID state operations on the one Settings authority.

use super::*;

const ANDROID_ID: &str = "android_id";
const SSAID_USER_KEY: &str = "userkey";
const MAX_SYSTEM_BYTES_PER_PACKAGE: usize = 40_000;

/// SettingsRegistry table identity. Global is always normalized to Android user zero.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SettingsTable {
    /// Per-user `Settings.System`.
    System,
    /// System-user `Settings.Global`.
    Global,
    /// Per-user `Settings.Secure`.
    Secure,
    /// Per-user SettingsProvider SSAID state, never a public URI table.
    Ssaid,
}

/// Complete immutable setting record and the table generation observed with it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsRecordSnapshot {
    /// Owner table.
    pub table: SettingsTable,
    /// Concrete owner user after Global normalization.
    pub user_id: u32,
    /// Process-local table generation.
    pub generation: u64,
    /// Persisted SettingsState ID.
    pub id: String,
    /// Setting name.
    pub name: String,
    /// Nullable Java string value.
    pub value: Option<String>,
    /// Nullable canonical default.
    pub default_value: Option<String>,
    /// Package recorded as the last writer.
    pub package_name: String,
    /// Nullable reset tag.
    pub tag: Option<String>,
    /// Whether the canonical default came from a system package.
    pub default_from_system: bool,
    /// Whether restore must preserve the live value.
    pub preserve_in_restore: bool,
}

/// Owner input for one insert/update operation after provider authorization.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsWriteRequest<'a> {
    /// Target table.
    pub table: SettingsTable,
    /// Requested concrete Android user; Global is normalized to zero.
    pub user_id: i32,
    /// Setting name.
    pub name: &'a str,
    /// Nullable Java string value; this does not mean deletion.
    pub value: Option<&'a str>,
    /// Optional reset tag.
    pub tag: Option<&'a str>,
    /// Whether the caller requests this value as a default.
    pub make_default: bool,
    /// Exact resolved calling package.
    pub package_name: &'a str,
    /// Live Package-owner system-package classification.
    pub calling_package_is_system: bool,
    /// Forces the non-system update path even for a system package.
    pub force_non_system_package: bool,
    /// `Settings.DEFAULT_OVERRIDEABLE_BY_RESTORE` after permission enforcement.
    pub overrideable_by_restore: bool,
    /// Whether API-34 requires synchronous persistence before notification.
    pub critical: bool,
}

/// Published mutation cut returned before ContentService observer dispatch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsMutationPublication {
    /// Whether the stored record changed.
    pub changed: bool,
    /// Table generation after the operation.
    pub generation: u64,
    /// Post-mutation record; absent for deletion.
    pub record: Option<SettingsRecordSnapshot>,
}

/// Package-owner facts used by API-34 SSAID derivation at one package snapshot generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SsaidPackageFacts {
    /// Full per-user UID; shared-UID packages intentionally address the same SSAID record.
    pub uid: u32,
    /// Exact package name written as SettingsState provenance.
    pub package_name: String,
    /// Current developer signatures in PackageInfo's stable iteration order.
    pub current_signatures: Vec<Vec<u8>>,
}

/// Existing platform cryptographic effects needed by SettingsRegistry identifier generation.
pub trait SettingsIdentifierCryptoAuthority: Send + Sync + 'static {
    /// Fills the entire destination with cryptographically secure random bytes.
    fn fill_secure_random(&self, destination: &mut [u8]) -> Result<(), String>;

    /// Computes HMAC-SHA256 without retaining the per-user key or payload.
    fn hmac_sha256(&self, key: &[u8], payload: &[u8]) -> Result<[u8; 32], String>;
}

/// Settings-owner bridge for frozen DatabaseHelper migration and UpgradeController resources.
pub trait SettingsStateBootstrapAuthority: Send + Sync + 'static {
    /// Materializes API-34 v220 XML for one User-owner-validated user under cleared system
    /// identity. User zero also owns Global/Config and the legacy system database.
    fn prepare_user_settings_state(
        &self,
        data_root: &Path,
        user_id: u32,
        system_user: bool,
    ) -> Result<(), native_handler_runtime::CallbackFailure>;
}

impl NativeSettingsProvider {
    /// Original packageValuesForCallResult tracks even an empty Config namespace.
    pub fn config_generation_data(&self, prefix: &str)
        -> Result<Option<GenerationData>, SettingsReadError> {
        lock_authority(&self.authority)?.generation_registry
            .config_data(prefix, self.max_generation_backing_stores as i32)
            .map_err(SettingsReadError::Generation)
    }

    /// Original packageValueForCallResult generation handoff, under the same
    /// SettingsRegistry lock as mutation and observer-generation updates.
    pub fn settings_generation_data(&self, table: SettingsTable, user_id: i32,
        name: &str, setting_exists: bool) -> Result<Option<GenerationData>, SettingsReadError> {
        let user = normalized_user(table, user_id)?;
        let mut authority = lock_authority(&self.authority)?;
        let key = generation_key(table, user);
        let maximum = self.max_generation_backing_stores as i32;
        let result = if setting_exists || setting_predefined(table, name) {
            authority.generation_registry.add_generation_data(key, name, maximum)
        } else {
            authority.generation_registry.add_generation_data_for_unset(key, maximum)
        };
        result.map_err(SettingsReadError::Generation)
    }

    /// Runs the Settings-owner migration/upgrade bridge and opens production `/data` state.
    /// `max_supported_users` is captured before publication exactly as SettingsRegistry captures
    /// `UserManager.getMaxSupportedUsers()` while constructing its GenerationRegistry.
    pub fn open_default_with_bootstrap(
        bootstrap: &dyn SettingsStateBootstrapAuthority,
        max_supported_users: u32,
    ) -> Result<Self, SettingsReadError> {
        bootstrap
            .prepare_user_settings_state(Path::new(DEFAULT_DATA_ROOT), 0, true)
            .map_err(SettingsReadError::Bootstrap)?;
        NativeSettingsProvider::open_default(max_supported_users)
    }

    /// Reads the process-local generation for one complete SettingsState table.
    pub fn settings_generation(
        &self,
        table: SettingsTable,
        user_id: i32,
    ) -> Result<u64, SettingsReadError> {
        let user_id = normalized_user(table, user_id)?;
        let mut authority = lock_authority(&self.authority)?;
        Ok(table_generation(&mut authority, table, user_id))
    }

    /// Reads the API fast-path generation for one Settings name.
    pub fn settings_name_generation(
        &self,
        table: SettingsTable,
        user_id: i32,
        name: &str,
    ) -> Result<u64, SettingsReadError> {
        validate_settings_name(name)?;
        let user_id = normalized_user(table, user_id)?;
        let mut authority = lock_authority(&self.authority)?;
        Ok(name_generation(&mut authority, table, user_id, name))
    }

    /// Advances only SettingsProvider's observer generation for a cloned profile notification.
    /// The profile does not own a second stored value; AOSP increments its GenerationRegistry key
    /// immediately before enqueueing the cloned URI notification.
    pub fn advance_cloned_notification_generation(
        &self,
        table: SettingsTable,
        user_id: i32,
        name: &str,
    ) -> Result<u64, SettingsReadError> {
        validate_settings_name(name)?;
        if table == SettingsTable::Global || table == SettingsTable::Ssaid {
            return Err(SettingsReadError::InvalidSettingsMutation {
                detail: "only System/Secure have cloned profile notification generations"
                    .to_owned(),
            });
        }
        let user_id = concrete_user_id(user_id)?;
        let mut authority = lock_authority(&self.authority)?;
        increment_setting_generation(&mut authority, table, user_id, name)?;
        Ok(name_generation(&mut authority, table, user_id, name))
    }

    /// Ensures API-34 `Settings.Secure.ANDROID_ID` for a User-owner-validated live user.
    pub fn ensure_android_id(
        &self,
        user_id: i32,
        crypto: &dyn SettingsIdentifierCryptoAuthority,
    ) -> Result<String, SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        self.ensure_android_id_locked(&mut authority, user_id, crypto)
    }

    fn ensure_android_id_locked(
        &self,
        authority: &mut AuthorityState,
        user_id: u32,
        crypto: &dyn SettingsIdentifierCryptoAuthority,
    ) -> Result<String, SettingsReadError> {
        let path = self.secure_file(user_id);
        if let Some(value) = self
            .document_locked(authority, &path)?
            .document
            .setting(ANDROID_ID)
            .map(|record| record.value_to_rust(&path))
            .transpose()?
            .flatten()
        {
            return Ok(value);
        }
        let mut random = [0_u8; 8];
        crypto
            .fill_secure_random(&mut random)
            .map_err(|detail| SettingsReadError::Dependency {
                operation: "ANDROID_ID secure random",
                detail,
            })?;
        // SecureRandom.nextLong followed by Long.toHexString preserves the unsigned bit pattern.
        let value = format!("{:x}", u64::from_be_bytes(random));
        let request = SettingsWriteRequest {
            table: SettingsTable::Secure,
            user_id: user_id as i32,
            name: ANDROID_ID,
            value: Some(&value),
            tag: None,
            make_default: true,
            package_name: SYSTEM_PACKAGE_NAME,
            calling_package_is_system: true,
            force_non_system_package: false,
            overrideable_by_restore: false,
            critical: false,
        };
        let changed = self
            .document_locked(authority, &path)?
            .put_provider_setting(&request)?;
        if changed {
            schedule_write_if_needed_locked(authority, &path, uptime_millis())?;
            increment_setting_generation(
                authority,
                SettingsTable::Secure,
                user_id,
                ANDROID_ID,
            )?;
        }
        Ok(value)
    }

    /// Returns or creates API-34's package-scoped SSAID using the persisted per-user HMAC key.
    pub fn ssaid_for_package(
        &self,
        user_id: i32,
        package: &SsaidPackageFacts,
        crypto: &dyn SettingsIdentifierCryptoAuthority,
    ) -> Result<String, SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let uid_name = package.uid.to_string();
        if package.package_name.is_empty() || package.current_signatures.is_empty() {
            return Err(SettingsReadError::InvalidSettingsMutation {
                detail: "SSAID requires a package name and current signing certificates".to_owned(),
            });
        }
        let path = self.ssaid_file(user_id);
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        if let Some(value) = self
            .document_locked(&mut authority, &path)?
            .document
            .setting(&uid_name)
            .map(|record| record.value_to_rust(&path))
            .transpose()?
            .flatten()
        {
            return Ok(value);
        }
        let key_hex = match self
            .document_locked(&mut authority, &path)?
            .document
            .setting(SSAID_USER_KEY)
            .map(|record| record.value_to_rust(&path))
            .transpose()?
            .flatten()
        {
            Some(value) => value,
            None => {
                let mut key = [0_u8; 32];
                crypto.fill_secure_random(&mut key).map_err(|detail| {
                    SettingsReadError::Dependency {
                        operation: "SSAID secure random",
                        detail,
                    }
                })?;
                let value = hex_encode(&key, true);
                let request = SettingsWriteRequest {
                    table: SettingsTable::Ssaid,
                    user_id: user_id as i32,
                    name: SSAID_USER_KEY,
                    value: Some(&value),
                    tag: None,
                    make_default: true,
                    package_name: SYSTEM_PACKAGE_NAME,
                    calling_package_is_system: true,
                    force_non_system_package: false,
                    overrideable_by_restore: false,
                    critical: false,
                };
                if self
                    .document_locked(&mut authority, &path)?
                    .put_provider_setting(&request)?
                {
                    schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
                    increment_setting_generation(
                        &mut authority,
                        SettingsTable::Ssaid,
                        user_id,
                        SSAID_USER_KEY,
                    )?;
                }
                value
            }
        };
        let key =
            hex_decode(&key_hex).map_err(|detail| SettingsReadError::InvalidSettingsMutation {
                detail: format!("persisted SSAID user key is invalid: {detail}"),
            })?;
        if key.len() != 16 && key.len() != 32 {
            return Err(SettingsReadError::InvalidSettingsMutation {
                detail: format!("persisted SSAID user key has {} bytes", key.len()),
            });
        }
        let mut payload = Vec::new();
        for signature in &package.current_signatures {
            let length = u32::try_from(signature.len()).map_err(|_| {
                SettingsReadError::InvalidSettingsMutation {
                    detail: "SSAID signing certificate exceeds u32 length".to_owned(),
                }
            })?;
            payload.extend_from_slice(&length.to_be_bytes());
            payload.extend_from_slice(signature);
        }
        let digest =
            crypto
                .hmac_sha256(&key, &payload)
                .map_err(|detail| SettingsReadError::Dependency {
                    operation: "SSAID HMAC-SHA256",
                    detail,
                })?;
        let value = hex_encode(&digest[..8], false);
        let request = SettingsWriteRequest {
            table: SettingsTable::Ssaid,
            user_id: user_id as i32,
            name: &uid_name,
            value: Some(&value),
            tag: None,
            make_default: true,
            package_name: &package.package_name,
            calling_package_is_system: false,
            force_non_system_package: false,
            overrideable_by_restore: false,
            critical: false,
        };
        if self
            .document_locked(&mut authority, &path)?
            .put_provider_setting(&request)?
        {
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
            increment_setting_generation(&mut authority, SettingsTable::Ssaid, user_id, &uid_name)?;
        }
        Ok(value)
    }

    /// Deletes SSAID rows whose full UIDs are absent from Package's same-user snapshot.
    pub fn reconcile_ssaid_uids(
        &self,
        user_id: i32,
        installed_uids: &BTreeSet<u32>,
    ) -> Result<usize, SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let path = self.ssaid_file(user_id);
        let installed_names: BTreeSet<String> = installed_uids.iter().map(u32::to_string).collect();
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        let names: Vec<String> = self.document_locked(&mut authority, &path)?.document.settings
            .iter().map(|record| record.name.clone()).collect();
        let mut removed = 0;
        for name in names {
            if name == SSAID_USER_KEY || installed_names.contains(&name) {
                continue;
            }
            if self.document_locked(&mut authority, &path)?.delete_setting(&name) {
                schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// SettingsRegistry's original removal/data-clear hook for a package. Only the
    /// already loaded System table loses its package-defined rows.
    pub fn remove_system_settings_for_package(&self, package: &str, uid: i32)
        -> Result<(), SettingsReadError> {
        use super::settings_api_policy_data::{SYSTEM_PRIVATE, SYSTEM_PUBLIC};
        let user = concrete_user_id(uid / 100_000)?;
        let path = self.system_file(user);
        let mut authority = lock_authority(&self.authority)?;
        let Some(state) = authority.documents.get_mut(&path) else { return Ok(()); };
        let count = state.document.settings.len();
        state.document.settings.retain(|setting| {
            setting.package_name != package
                || SYSTEM_PUBLIC.binary_search(&setting.name.as_str()).is_ok()
                || SYSTEM_PRIVATE.binary_search(&setting.name.as_str()).is_ok()
        });
        if state.document.settings.len() != count {
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
        }
        Ok(())
    }

    /// SettingsRegistry.onUidRemovedLocked removes the one original key. A missing
    /// SSAID table takes the same user validation and lazy initialization as a read.
    pub fn remove_ssaid_for_uid(&self, uid: i32, bootstrap: &dyn SettingsStateBootstrapAuthority,
        user_exists: impl FnOnce(i32) -> Result<bool, String>) -> Result<(), SettingsReadError> {
        let user_id = uid / 100_000;
        let user = concrete_user_id(user_id)?;
        let path = self.ssaid_file(user);
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        if !authority.documents.contains_key(&path) {
            if !user_exists(user_id).map_err(|detail| SettingsReadError::Dependency {
                operation: "SettingsRegistry.onUidRemoved user lookup", detail,
            })? {
                log::error!("SettingsRegistry requested user {user_id} does not exist");
                return Ok(());
            }
            bootstrap.prepare_user_settings_state(Path::new(DEFAULT_DATA_ROOT), user, false)
                .map_err(SettingsReadError::Bootstrap)?;
            self.load_settings_user_locked(&mut authority, user)?;
        }
        if self.document_locked(&mut authority, &path)?.delete_setting(&uid.to_string()) {
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
        }
        Ok(())
    }

    /// Original ensureSettingsForUser order reached by boot SSAID synchronization.
    /// Caller has queried the real User and Package owners, not a cached boot user list.
    pub fn initialize_settings_user_for_startup(
        &self, user_id: i32, bootstrap: &dyn SettingsStateBootstrapAuthority,
    ) -> Result<(), SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        // This is the per-user Secure marker, including for user zero; the Global migration
        // marker was handled separately by migrateAllLegacySettingsIfNeeded.
        bootstrap.prepare_user_settings_state(Path::new(DEFAULT_DATA_ROOT), user_id, false)
            .map_err(SettingsReadError::Bootstrap)?;
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        self.load_settings_user_locked(&mut authority, user_id)
    }

    fn load_settings_user_locked(&self, authority: &mut AuthorityState, user_id: u32)
        -> Result<(), SettingsReadError> {
        if user_id == 0 {
            self.document_locked(authority, &self.config_file())?;
            self.document_locked(authority, &self.global_file())?;
        }
        let secure = self.secure_file(user_id);
        if self.document_locked(authority, &secure)?.document.setting(ANDROID_ID).is_none() {
            return Err(SettingsReadError::Dependency {
                operation: "SettingsRegistry missing Android ID initialization",
                detail: "UserInfo restricted-profile and original logging/DropBox effects are not yet connected".to_owned(),
            });
        }
        self.document_locked(authority, &self.system_file(user_id))?;
        self.document_locked(authority, &self.ssaid_file(user_id))?;
        Ok(())
    }

    /// Atomically reads one complete setting record and its table generation.
    pub fn settings_record(
        &self,
        table: SettingsTable,
        user_id: i32,
        name: &str,
    ) -> Result<Option<SettingsRecordSnapshot>, SettingsReadError> {
        validate_settings_name(name)?;
        let user_id = normalized_user(table, user_id)?;
        let path = self.table_file(table, user_id);
        let mut authority = lock_authority(&self.authority)?;
        let generation = name_generation(&mut authority, table, user_id, name);
        let document = &self.document_locked(&mut authority, &path)?.document;
        document
            .setting(name)
            .map(|record| snapshot_record(table, user_id, generation, &path, record))
            .transpose()
    }

    /// Atomically lists complete records in SettingsState's retained order.
    pub fn settings_records(
        &self,
        table: SettingsTable,
        user_id: i32,
    ) -> Result<Vec<SettingsRecordSnapshot>, SettingsReadError> {
        let user_id = normalized_user(table, user_id)?;
        let path = self.table_file(table, user_id);
        let mut authority = lock_authority(&self.authority)?;
        let generation = table_generation(&mut authority, table, user_id);
        let document = &self.document_locked(&mut authority, &path)?.document;
        document
            .settings
            .iter()
            .map(|record| snapshot_record(table, user_id, generation, &path, record))
            .collect()
    }

    /// Inserts or updates one record, schedules the original SettingsState write, and returns the
    /// publication cut. ContentService notification remains the caller's next ordered action.
    pub fn write_setting(
        &self,
        request: SettingsWriteRequest<'_>,
    ) -> Result<SettingsMutationPublication, SettingsReadError> {
        validate_settings_name(request.name)?;
        validate_settings_package(request.package_name)?;
        let user_id = normalized_user(request.table, request.user_id)?;
        let path = self.table_file(request.table, user_id);
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        let was_unset_nonpredefined = !setting_predefined(request.table, request.name)
            && self.document_locked(&mut authority, &path)?.document.setting(request.name).is_none();
        let changed = self
            .document_locked(&mut authority, &path)?
            .put_provider_setting(&request)?;
        if changed {
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
            if request.critical {
                self.persist_table_synchronously_locked(&mut authority, &path)?;
            }
            increment_setting_generation(&mut authority, request.table, user_id, request.name)?;
            if was_unset_nonpredefined {
                authority.generation_registry.increment_generation_for_unset(
                    generation_key(request.table, user_id)).map_err(SettingsReadError::Generation)?;
            }
        }
        let generation = name_generation(&mut authority, request.table, user_id, request.name);
        let record = self
            .document_locked(&mut authority, &path)?
            .document
            .setting(request.name)
            .map(|record| snapshot_record(request.table, user_id, generation, &path, record))
            .transpose()?;
        Ok(SettingsMutationPublication {
            changed,
            generation,
            record,
        })
    }

    /// Deletes one record. Missing names are successful zero-change publications.
    pub fn delete_setting(
        &self,
        table: SettingsTable,
        user_id: i32,
        name: &str,
        critical: bool,
    ) -> Result<SettingsMutationPublication, SettingsReadError> {
        validate_settings_name(name)?;
        let user_id = normalized_user(table, user_id)?;
        let path = self.table_file(table, user_id);
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        let changed = self
            .document_locked(&mut authority, &path)?
            .delete_setting(name);
        if changed {
            schedule_write_if_needed_locked(&mut authority, &path, uptime_millis())?;
            if critical {
                self.persist_table_synchronously_locked(&mut authority, &path)?;
            }
            increment_setting_generation(&mut authority, table, user_id, name)?;
        }
        Ok(SettingsMutationPublication {
            changed,
            generation: name_generation(&mut authority, table, user_id, name),
            record: None,
        })
    }

    /// Loads all per-user SettingsState documents before that user is exposed to provider calls.
    pub fn start_settings_user(&self, user_id: i32) -> Result<(), SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        self.require_legacy_database_migrated(user_id, false)?;
        let paths = [
            self.system_file(user_id),
            self.secure_file(user_id),
            self.ssaid_file(user_id),
        ];
        // Secure is this user's migration marker. System and SSAID may legitimately have no
        // file, just as during the initial system-user load; SettingsState initializes them.
        let secure = self.secure_file(user_id);
        if !atomic_file_exists(&secure).map_err(|source| SettingsReadError::Io {
            operation: "secure migration marker exists", path: secure.clone(), source,
        })? {
            return Err(SettingsReadError::SettingsBootstrapRequired { path: secure });
        }
        let documents = paths
            .iter()
            .map(|path| {
                self.read_state_from_disk(path)
                    .map(|document| (path.clone(), document))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut authority = lock_authority(&self.authority)?;
        for (path, document) in documents {
            authority
                .documents
                .entry(path)
                .or_insert(document);
        }
        Ok(())
    }

    /// Runs per-user migration/upgrade before exposing a newly started user's tables.
    pub fn start_settings_user_with_bootstrap(
        &self,
        user_id: i32,
        bootstrap: &dyn SettingsStateBootstrapAuthority,
    ) -> Result<(), SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let data_root = self
            .user_system_root
            .parent()
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new(DEFAULT_DATA_ROOT));
        bootstrap
            .prepare_user_settings_state(data_root, user_id, user_id == 0)
            .map_err(SettingsReadError::Bootstrap)?;
        self.start_settings_user(user_id as i32)
    }

    /// Requests API-34's Handler-ordered unload for one stopped user's three documents.
    ///
    /// Clean states are removed immediately. Dirty states enqueue an immediate persistence turn
    /// and are removed by its completion path, matching `SettingsState.destroyLocked(callback)`.
    pub fn stop_settings_user(&self, user_id: i32) -> Result<(), SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let paths = [
            self.system_file(user_id),
            self.secure_file(user_id),
            self.ssaid_file(user_id),
        ];
        let mut authority = lock_authority(&self.authority)?;
        require_handler(&authority)?;
        for path in &paths {
            cancel_scheduled_persist_locked(&mut authority, path);
            let dirty = authority
                .documents
                .get(path)
                .map_or(false, |state| state.dirty);
            if dirty {
                authority.pending_unloads.insert(path.clone());
                if let Err(error) = enqueue_immediate_persist_locked(&mut authority, path) {
                    authority.pending_unloads.remove(path);
                    return Err(error);
                }
            } else {
                authority.documents.remove(path);
            }
        }
        authority
            .settings_generations
            .retain(|(_, generation_user), _| *generation_user != user_id);
        authority
            .settings_name_generations
            .retain(|(_, generation_user, _), _| *generation_user != user_id);
        authority.generation_registry.on_user_removed(user_id).map_err(SettingsReadError::Generation)?;
        Ok(())
    }

    /// Drops one removed user's in-memory state and pending writes.
    ///
    /// API-34 SettingsProvider does not delete the files here; UserDataPreparer remains the owner
    /// that removes the user system directory after the removal broadcast.
    pub fn remove_settings_user(&self, user_id: i32) -> Result<(), SettingsReadError> {
        let user_id = concrete_user_id(user_id)?;
        let paths = [
            self.system_file(user_id),
            self.secure_file(user_id),
            self.ssaid_file(user_id),
        ];
        let mut authority = lock_authority(&self.authority)?;
        for path in &paths {
            cancel_scheduled_persist_locked(&mut authority, path);
            authority.pending_unloads.remove(path);
            authority.documents.remove(path);
        }
        authority
            .settings_generations
            .retain(|(_, generation_user), _| *generation_user != user_id);
        authority
            .settings_name_generations
            .retain(|(_, generation_user, _), _| *generation_user != user_id);
        authority.generation_registry.on_user_removed(user_id).map_err(SettingsReadError::Generation)?;
        Ok(())
    }

    fn table_file(&self, table: SettingsTable, user_id: u32) -> PathBuf {
        match table {
            SettingsTable::System => self.system_file(user_id),
            SettingsTable::Global => self.global_file(),
            SettingsTable::Secure => self.secure_file(user_id),
            SettingsTable::Ssaid => self.ssaid_file(user_id),
        }
    }

    fn persist_table_synchronously_locked(
        &self,
        authority: &mut AuthorityState,
        path: &Path,
    ) -> Result<(), SettingsReadError> {
        cancel_scheduled_persist_locked(authority, path);
        let (snapshot, write_lock) = {
            let state = authority
                .documents
                .get_mut(path)
                .expect("loaded SettingsState disappeared during synchronous persistence");
            if !state.dirty {
                return Ok(());
            }
            state.dirty = false;
            state.write_scheduled = false;
            (state.document.clone(), state.write_lock.clone())
        };
        let _write = write_lock
            .lock()
            .map_err(|_| SettingsReadError::PersistenceLockPoisoned {
                path: path.to_owned(),
            })?;
        self.persist_state_unlocked(path, &snapshot)?;
        authority
            .documents
            .get_mut(path)
            .expect("persisted SettingsState disappeared under authority lock")
            .add_historical_operation(HISTORICAL_OPERATION_PERSIST, None);
        Ok(())
    }
}

impl SettingsDocument {
    pub(super) fn put_provider_setting(
        &mut self,
        request: &SettingsWriteRequest<'_>,
    ) -> Result<bool, SettingsReadError> {
        let value = request
            .value
            .filter(|value| *value != NULL_VALUE_OLD_STYLE)
            .map(JavaString::from_rust);
        let mut tag = request.tag.map(JavaString::from_rust);
        let caller_system = !request.force_non_system_package
            && (request.package_name == SYSTEM_PACKAGE_NAME || request.calling_package_is_system);
        let set_default = request.make_default || caller_system;
        self.enforce_system_package_quota(request, value.as_ref(), set_default)?;
        if let Some(index) = self
            .settings
            .iter()
            .position(|record| record.name == request.name)
        {
            let old = &self.settings[index];
            let mut default_value = old.default_value.clone();
            let mut default_from_system = old.default_from_system;
            if set_default && value != old.default_value && (!default_from_system || caller_system)
            {
                default_value = value.clone();
                if default_value.is_none() {
                    tag = None;
                    default_from_system = false;
                }
            }
            if !default_from_system && value.is_some() && caller_system {
                default_from_system = true;
            }
            let preserve_in_restore = if value.is_some()
                && value == old.value
                && request.package_name == SYSTEM_PACKAGE_NAME
            {
                false
            } else {
                old.preserve_in_restore || !request.overrideable_by_restore
            };
            let replacement = SettingRecord {
                id: String::new(),
                name: old.name.clone(),
                value,
                default_value,
                package_name: request.package_name.to_owned(),
                tag,
                default_from_system,
                preserve_in_restore,
            };
            if records_equal_except_id(old, &replacement) {
                return Ok(false);
            }
            let mut replacement = replacement;
            replacement.id = self.allocate_id();
            self.settings[index] = replacement;
            Ok(true)
        } else {
            let default_value = if set_default { value.clone() } else { None };
            let default_from_system = caller_system && default_value.is_some();
            let record = SettingRecord {
                id: self.allocate_id(),
                name: request.name.to_owned(),
                value,
                default_value,
                package_name: request.package_name.to_owned(),
                tag,
                default_from_system,
                preserve_in_restore: false,
            };
            self.settings.push(record);
            Ok(true)
        }
    }

    fn enforce_system_package_quota(
        &self,
        request: &SettingsWriteRequest<'_>,
        value: Option<&JavaString>,
        set_default: bool,
    ) -> Result<(), SettingsReadError> {
        if request.table != SettingsTable::System || request.package_name == SYSTEM_PACKAGE_NAME {
            return Ok(());
        }
        let current_bytes = self
            .settings
            .iter()
            .filter(|record| record.package_name == request.package_name)
            .map(setting_memory_bytes)
            .sum::<usize>();
        let old = self
            .settings
            .iter()
            .find(|record| record.name == request.name);
        let old_value_units = old
            .and_then(|record| record.value.as_ref())
            .map_or(0, |value| value.0.len());
        let old_default_units = old
            .and_then(|record| record.default_value.as_ref())
            .map_or(0, |value| value.0.len());
        let delta_key_units = if old.and_then(|record| record.value.as_ref()).is_none() {
            request.name.encode_utf16().count()
        } else {
            0
        };
        let new_value_units = value.map_or(0, |value| value.0.len());
        let new_default_units = if set_default {
            new_value_units
        } else {
            old_default_units
        };
        let removed_units = old_value_units.saturating_add(old_default_units);
        let added_units = delta_key_units
            .saturating_add(new_value_units)
            .saturating_add(new_default_units);
        let bytes = current_bytes
            .saturating_sub(removed_units.saturating_mul(2))
            .saturating_add(added_units.saturating_mul(2));
        if bytes > MAX_SYSTEM_BYTES_PER_PACKAGE {
            return Err(SettingsReadError::SettingsQuotaExceeded {
                package_name: request.package_name.to_owned(),
                bytes,
                limit: MAX_SYSTEM_BYTES_PER_PACKAGE,
            });
        }
        Ok(())
    }
}

fn setting_memory_bytes(record: &SettingRecord) -> usize {
    let name = record.name.encode_utf16().count();
    let value = record.value.as_ref().map_or(0, |value| value.0.len());
    let default = record
        .default_value
        .as_ref()
        .map_or(0, |value| value.0.len());
    name.saturating_add(value)
        .saturating_add(default)
        .saturating_mul(2)
}

fn records_equal_except_id(left: &SettingRecord, right: &SettingRecord) -> bool {
    left.name == right.name
        && left.value == right.value
        && left.default_value == right.default_value
        && left.package_name == right.package_name
        && left.tag == right.tag
        && left.default_from_system == right.default_from_system
        && left.preserve_in_restore == right.preserve_in_restore
}

fn normalized_user(table: SettingsTable, user_id: i32) -> Result<u32, SettingsReadError> {
    if table == SettingsTable::Global {
        return Ok(0);
    }
    concrete_user_id(user_id)
}

pub(super) fn validate_settings_name(name: &str) -> Result<(), SettingsReadError> {
    if name.is_empty() || is_binary_xml_string(name) {
        return Err(SettingsReadError::InvalidSettingsMutation {
            detail: format!("invalid setting name {name:?}"),
        });
    }
    Ok(())
}

fn validate_settings_package(package_name: &str) -> Result<(), SettingsReadError> {
    if package_name.is_empty() || is_binary_xml_string(package_name) {
        return Err(SettingsReadError::InvalidSettingsMutation {
            detail: format!("invalid calling package {package_name:?}"),
        });
    }
    Ok(())
}

fn table_generation(authority: &mut AuthorityState, table: SettingsTable, user_id: u32) -> u64 {
    *authority
        .settings_generations
        .entry((table, user_id))
        .or_insert(0)
}

pub(super) fn name_generation(
    authority: &mut AuthorityState,
    table: SettingsTable,
    user_id: u32,
    name: &str,
) -> u64 {
    *authority
        .settings_name_generations
        .entry((table, user_id, name.to_owned()))
        .or_insert(0)
}

pub(super) fn increment_setting_generation(
    authority: &mut AuthorityState,
    table: SettingsTable,
    user_id: u32,
    name: &str,
) -> Result<(), SettingsReadError> {
    authority.generation_registry.increment_generation(generation_key(table, user_id), name)
        .map_err(SettingsReadError::Generation)?;
    let generation = authority
        .settings_generations
        .entry((table, user_id))
        .or_insert(0);
    *generation = generation.wrapping_add(1);
    let generation = authority
        .settings_name_generations
        .entry((table, user_id, name.to_owned()))
        .or_insert(0);
    *generation = generation.wrapping_add(1);
    Ok(())
}

pub(super) fn generation_key(table: SettingsTable, user: u32) -> u32 {
    let kind = match table {
        SettingsTable::Global => 0, SettingsTable::System => 1,
        SettingsTable::Secure => 2, SettingsTable::Ssaid => 3,
    };
    (kind << 28) | user
}

pub(super) fn setting_predefined(table: SettingsTable, name: &str) -> bool {
    use super::settings_api_policy_data::{GLOBAL_ALL, SYSTEM_ALL, SECURE_ALL};
    match table {
        SettingsTable::Global => GLOBAL_ALL.contains(&name),
        SettingsTable::System => SYSTEM_ALL.contains(&name),
        SettingsTable::Secure => SECURE_ALL.contains(&name),
        SettingsTable::Ssaid => false,
    }
}

fn snapshot_record(
    table: SettingsTable,
    user_id: u32,
    generation: u64,
    path: &Path,
    record: &SettingRecord,
) -> Result<SettingsRecordSnapshot, SettingsReadError> {
    Ok(SettingsRecordSnapshot {
        table,
        user_id,
        generation,
        id: record.id.clone(),
        name: record.name.clone(),
        value: record.value_to_rust(path)?,
        default_value: record
            .default_value
            .as_ref()
            .map(|value| value.to_rust(path, &record.name))
            .transpose()?,
        package_name: record.package_name.clone(),
        tag: record
            .tag
            .as_ref()
            .map(|value| value.to_rust(path, &record.name))
            .transpose()?,
        default_from_system: record.default_from_system,
        preserve_in_restore: record.preserve_in_restore,
    })
}

fn hex_encode(bytes: &[u8], uppercase: bool) -> String {
    const LOWER: &[u8; 16] = b"0123456789abcdef";
    const UPPER: &[u8; 16] = b"0123456789ABCDEF";
    let alphabet = if uppercase { UPPER } else { LOWER };
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(alphabet[(byte >> 4) as usize] as char);
        encoded.push(alphabet[(byte & 0x0f) as usize] as char);
    }
    encoded
}

fn hex_decode(value: &str) -> Result<Vec<u8>, &'static str> {
    if value.len() % 2 != 0 {
        return Err("odd-length hexadecimal string");
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = hex_nibble(pair[0]).ok_or("non-hexadecimal digit")?;
            let low = hex_nibble(pair[1]).ok_or("non-hexadecimal digit")?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn hex_nibble(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}
