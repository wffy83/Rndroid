// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Persisted SyncOperation projection from JobInfo extras. The JobStore remains
//! authoritative; this only decodes the fields consumed by SyncManager recovery.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::sync_storage::EndPoint;
use crate::native_account_state::Account;
use native_framework::native_persistable_bundle::{PersistableBundle, Value};
use native_framework::native_bundle::{Bundle, SyncValue};
use native_framework::native_content_runtime::sync_types::{entries, bundle_from_entries};
use crate::sync_storage::manager::SyncResult;

#[derive(Debug)]
pub(in crate::sync_storage) struct OperationError { message: &'static str, original: Option<native_framework::native_handler_runtime::CallbackFailure> }
#[allow(non_snake_case)]
fn OperationError(message: &'static str) -> OperationError { OperationError { message, original: None } }
impl OperationError {
    fn original(error: native_framework::native_handler_runtime::CallbackFailure) -> Self {
        Self { message: "Original Sync value failure", original: Some(error) }
    }
    fn into_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self.original { Some(error) => error,
            None => native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, self.message)) }
    }
}
impl std::fmt::Display for OperationError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.original { Some(error) => std::fmt::Display::fmt(error, out), None => out.write_str(self.message) }
    }
}
impl std::error::Error for OperationError {}

/// The original persisted sync-operation fields and extras owner.
#[derive(Clone)]
pub struct PersistedSyncOperation {
    /// Account, provider, and user endpoint.
    pub target: EndPoint,
    /// Scheduled job ID, or -1 before assignment.
    pub job_id: i32,
    /// Package owning the sync adapter.
    pub owning_package: Option<String>,
    /// Whether this operation is periodic.
    pub is_periodic: bool,
    /// Original endpoint, period, and extras comparison key.
    pub key: String,
    /// Full signed UID of the owning adapter.
    pub owning_uid: i32,
    /// Original scheduling reason.
    pub reason: i32,
    /// Original sync-source category.
    pub source: i32,
    /// Retained extras Bundle for this operation.
    pub extras: Bundle,
    /// Whether the adapter permits parallel syncs.
    pub allow_parallel: bool,
    /// Parent periodic job ID, or -1 when absent.
    pub source_periodic_id: i32,
    /// Period in milliseconds.
    pub period_millis: i64,
    /// Flex interval in milliseconds.
    pub flex_millis: i64,
    /// Expected elapsed-realtime execution clock.
    pub expected_runtime: i64,
    /// Number of retries already scheduled.
    pub retries: i32,
    /// Original sync-exemption category.
    pub sync_exemption: i32,
    /// Whether expedited execution was downgraded to a regular job.
    pub ej_downgraded: bool,
}

fn string(bundle: &PersistableBundle, key: &str) -> Result<Option<String>, OperationError> {
    bundle.get_string(Some(key), None).map_err(OperationError::original)
}
fn integer(bundle: &PersistableBundle, key: &str, default: i32) -> Result<i32, OperationError> {
    bundle.get_int(Some(key), default).map_err(OperationError::original)
}
fn long(bundle: &PersistableBundle, key: &str) -> Result<i64, OperationError> {
    bundle.get_long(Some(key), 0).map_err(OperationError::original)
}
fn boolean(bundle: &PersistableBundle, key: &str) -> Result<bool, OperationError> {
    bundle.get_boolean(Some(key), false).map_err(OperationError::original)
}

fn java_hash(key: Option<&str>) -> i32 {
    key.map(|key| key.encode_utf16().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)))).unwrap_or(0)
}

pub(in crate::sync_storage) fn from_job_extras(extras: &PersistableBundle)
    -> SyncResult<Option<PersistedSyncOperation>> {
    from_job_extras_inner(extras).map_err(OperationError::into_failure)
}
fn from_job_extras_inner(extras: &PersistableBundle)
    -> Result<Option<PersistedSyncOperation>, OperationError> {
    if !boolean(extras, "SyncManagerJob")? { return Ok(None); }
    let name = string(extras, "accountName")?;
    let account_type = string(extras, "accountType")?;
    let provider = string(extras, "provider")?;
    let user_id = integer(extras, "userId", i32::MAX)?;
    let owning_uid = integer(extras, "owningUid", 0)?;
    let owning_package = string(extras, "owningPackage")?;
    let reason = integer(extras, "reason", i32::MAX)?;
    let source = integer(extras, "source", i32::MAX)?;
    let allow_parallel = boolean(extras, "allowParallelSyncs")?;
    let is_periodic = boolean(extras, "isPeriodic")?;
    let source_periodic_id = integer(extras, "sourcePeriodicId", -1)?;
    let period = long(extras, "periodMillis")?;
    let flex = long(extras, "flexMillis")?;
    let sync_exemption = integer(extras, "syncExemptionFlag", 0)?;
    let mut values = match extras.get_persistable_bundle(Some("syncExtras"))
        .map_err(OperationError::original)? {
        Some(bundle) => bundle.entries().map_err(OperationError::original)?.into_iter().map(|(key, value)| {
            Ok((key, match value {
                Value::Null => SyncValue::Null, Value::String(value) => SyncValue::String(value),
                Value::Integer(value) => SyncValue::Integer(value), Value::Long(value) => SyncValue::Long(value),
                Value::Double(value) => SyncValue::Double(value), Value::Boolean(value) => SyncValue::Boolean(value),
                Value::Bundle(_) => return Err(OperationError("Nested persisted Sync Bundle is unimplemented")),
            }))
        }).collect::<Result<Vec<_>, _>>()?, _ => Vec::new(),
    };
    for key in extras.keys().map_err(OperationError::original)? {
        let Some(key) = key else { continue; }; let Some(new_key) = key.strip_prefix("ACCOUNT:") else { continue; };
        let body = extras.get_persistable_bundle(Some(&key))
            .map_err(OperationError::original)?.ok_or_else(||
                OperationError::original(native_throwable_sdk::null_pointer_failure()))?;
        let value = SyncValue::Account(validated_account(string(&body, "accountName")?, string(&body, "accountType")?)?);
        if let Some((_, old)) = values.iter_mut().find(|(old, _)| old.as_deref() == Some(new_key)) {
            *old = value;
        } else { values.push((Some(new_key.to_owned()), value)); }
    }
    let bundle = bundle_from_entries(&values).map_err(OperationError::original)?;
    let account = validated_account(name, account_type)?;
    let mut op = PersistedSyncOperation::new(EndPoint { account, provider, user_id },
        owning_uid, owning_package, reason, source, &bundle, allow_parallel,
        is_periodic, source_periodic_id, period, flex, sync_exemption)
        .map_err(OperationError::original)?;
    op.job_id = integer(extras, "jobId", 0)?;
    op.expected_runtime = long(extras, "expectedRuntime")?;
    op.retries = integer(extras, "retries", 0)?;
    op.ej_downgraded = boolean(extras, "ejDowngradedToRegular")?;
    Ok(Some(op))
}
fn validated_account(name: Option<String>, kind: Option<String>) -> Result<Account, OperationError> {
    let invalid = if name.as_deref().map_or(true, str::is_empty) {
        Some(format!("the name must not be empty: {}", name.as_deref().unwrap_or("null")))
    } else if kind.as_deref().map_or(true, str::is_empty) {
        Some(format!("the type must not be empty: {}", kind.as_deref().unwrap_or("null")))
    } else { None };
    if let Some(message) = invalid { return Err(OperationError::original(
        native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())))); }
    Ok(Account { name: name.unwrap(), account_type: kind.unwrap(), access_id: None })
}

impl PersistedSyncOperation {
    // Keep the original constructor projection and its ordered arguments explicit.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::sync_storage) fn new(target: EndPoint, uid: i32, package: Option<String>, reason: i32, source: i32,
        extras: &Bundle, parallel: bool, periodic: bool, source_periodic_id: i32,
        period: i64, flex: i64, exemption: i32) -> SyncResult<Self> {
        let extras = extras.shallow_copy().map_err(|status| crate::sync_storage::manager::binder_failure(
            binder::Status::from(status)))?;
        let mut values = entries(&extras)?;
        values.sort_by_key(|(key, _)| java_hash(key.as_deref()));
        let mut extra_key = String::from("[");
        for (key, value) in &values { extra_key.push_str(key.as_deref().unwrap_or("null"));
            extra_key.push('='); extra_key.push_str(&value_text(value)); extra_key.push(' '); }
        extra_key.push(']');
        let key = format!("provider: {} account {{name={}, user={}, type={}}} isPeriodic: {periodic} period: {period} flex: {flex} extras: {extra_key}",
            target.provider.as_deref().unwrap_or("null"), target.account.name, target.user_id, target.account.account_type);
        Ok(Self { target, owning_uid: uid, owning_package: package, reason, source, extras,
            allow_parallel: parallel, is_periodic: periodic, source_periodic_id,
            period_millis: period, flex_millis: flex, job_id: -1, expected_runtime: 0,
            retries: 0, sync_exemption: exemption, ej_downgraded: false, key })
    }
    pub(in crate::sync_storage) fn one_time(&self) -> SyncResult<Option<Self>> {
        if !self.is_periodic { return Ok(None); }
        Self::new(self.target.clone(), self.owning_uid, self.owning_package.clone(), self.reason,
            self.source, &self.extras, self.allow_parallel, false, self.job_id,
            self.period_millis, self.flex_millis, 0).map(Some)
    }
    pub(in crate::sync_storage) fn with_period(&self, period: i64, flex: i64) -> SyncResult<Self> {
        Self::new(self.target.clone(), self.owning_uid, self.owning_package.clone(), self.reason,
            self.source, &self.extras, self.allow_parallel, self.is_periodic,
            self.source_periodic_id, period, flex, 0)
    }
    pub(in crate::sync_storage) fn conflicts(&self, other: &Self) -> SyncResult<bool> {
        if self.target.account.account_type != other.target.account.account_type { return Ok(false); }
        // Original receiver target.provider.equals(other.provider), not Objects.equals.
        let provider = self.target.provider.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(provider) == other.target.provider.as_ref() && self.target.user_id == other.target.user_id
            && (!self.allow_parallel || self.target.account.name == other.target.account.name))
    }
    pub(in crate::sync_storage) fn flag(&self, name: &str) -> SyncResult<bool> {
        self.extras.sync_get_boolean(name, false).map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
    pub(in crate::sync_storage) fn remove_extra(&mut self, name: &str) -> SyncResult<()> {
        let failure = |status| crate::sync_storage::manager::binder_failure(binder::Status::from(status));
        if !self.extras.sync_contains_key(name).map_err(failure)? { return Ok(()); }
        let copy = self.extras.shallow_copy().map_err(failure)?;
        copy.sync_remove(name).map_err(failure)?; self.extras = copy; Ok(())
    }
    pub(in crate::sync_storage) fn job_bias(&self) -> SyncResult<i32> {
        Ok(if self.flag("initialize")? { 20 } else if self.flag("expedited")? { 10 } else { 0 })
    }
    pub(in crate::sync_storage) fn to_job_extras(&self) -> SyncResult<PersistableBundle> {
        let job = PersistableBundle::new(); let extras = PersistableBundle::new();
        for (key, value) in entries(&self.extras)? {
            let value = match value {
                SyncValue::Account(account) => {
                    let body = PersistableBundle::new(); body.put(Some("accountName"), Value::String(account.name))?;
                    body.put(Some("accountType"), Value::String(account.account_type))?;
                    job.put(Some(&format!("ACCOUNT:{}", key.as_deref().unwrap_or("null"))), Value::Bundle(body))?; continue;
                },
                SyncValue::Null => Value::Null, SyncValue::String(value) => Value::String(value),
                SyncValue::Integer(value) => Value::Integer(value), SyncValue::Long(value) => Value::Long(value),
                SyncValue::Float(value) => Value::Double(f64::from(value)),
                SyncValue::Double(value) => Value::Double(value), SyncValue::Boolean(value) => Value::Boolean(value),
            }; extras.put(key.as_deref(), value)?;
        }
        job.put(Some("syncExtras"), Value::Bundle(extras))?;
        for (key, value) in [("provider", self.target.provider.as_deref()),
            ("accountName", Some(self.target.account.name.as_str())),
            ("accountType", Some(self.target.account.account_type.as_str())),
            ("owningPackage", self.owning_package.as_deref())] {
            job.put(Some(key), value.map_or(Value::Null, |value| Value::String(value.to_owned())))?;
        }
        for (key, value) in [("userId", self.target.user_id), ("owningUid", self.owning_uid),
            ("reason", self.reason), ("source", self.source), ("jobId", self.job_id),
            ("sourcePeriodicId", self.source_periodic_id), ("retries", self.retries),
            ("syncExemptionFlag", self.sync_exemption)] { job.put(Some(key), Value::Integer(value))?; }
        for (key, value) in [("periodMillis", self.period_millis), ("flexMillis", self.flex_millis),
            ("expectedRuntime", self.expected_runtime)] { job.put(Some(key), Value::Long(value))?; }
        for (key, value) in [("SyncManagerJob", true), ("allowParallelSyncs", self.allow_parallel),
            ("isPeriodic", self.is_periodic), ("ejDowngradedToRegular", self.ej_downgraded)] {
            job.put(Some(key), Value::Boolean(value))?;
        } Ok(job)
    }
    /// Returns the original provider/account-type/account-name wake-lock tag.
    pub fn wake_lock_name(&self) -> String {
        format!("{}/{}/{}", self.target.provider.as_deref().unwrap_or("null"),
            self.target.account.account_type, self.target.account.name)
    }
}
fn value_text(value: &SyncValue<Account>) -> String {
    match value {
        SyncValue::Null => "null".to_owned(), SyncValue::String(value) => value.clone(),
        SyncValue::Integer(value) => value.to_string(), SyncValue::Long(value) => value.to_string(),
        SyncValue::Boolean(value) => value.to_string(),
        SyncValue::Float(value) => native_float_client::to_string(*value),
        SyncValue::Double(value) => native_float_client::to_string_double(*value),
        SyncValue::Account(value) => format!("Account {{name={}, type={}}}", value.name, value.account_type),
    }
}
pub(in crate::sync_storage) fn history_event(item: &crate::sync_storage::owner::SyncHistoryItem, message: &str, elapsed: i64) -> SyncResult<String> {
    let sources = ["OTHER", "LOCAL", "POLL", "USER", "PERIODIC", "FEED"];
    let source = sources.get(item.source as usize).ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Unsupported, "Sync history requires original array-index exception producer for invalid source")))?;
    let reasons = ["DataSettingsChanged", "AccountsUpdated", "ServiceChanged", "Periodic",
        "IsSyncable", "AutoSync", "MasterSyncAuto", "UserStart"];
    let reason = if item.reason < 0 { reasons.get(item.reason.wrapping_neg().wrapping_sub(1) as usize)
        .map(|value| (*value).to_owned()).unwrap_or_else(|| item.reason.to_string()) } else { item.reason.to_string() };
    let mut seconds = elapsed / 1000; let mut duration = String::new();
    if seconds < 0 { duration.push('-'); seconds = seconds.wrapping_neg(); }
    let values = [(seconds / 86_400, 'd'), ((seconds / 3600) % 24, 'h'), ((seconds / 60) % 60, 'm'), (seconds % 60, 's')];
    let mut printed = false;
    for (value, unit) in values { if value > 0 || printed {
        if printed && value < 10 { duration.push('0'); } duration.push_str(&value.to_string()); duration.push(unit); printed = true; } }
    if !printed { duration.push_str("0s"); }
    let mut event = format!("{message} Source={source} Elapsed={duration} Reason={reason}");
    if item.sync_exemption != 0 { event.push_str(" Exemption=");
        event.push_str(&match item.sync_exemption { 1 => "fg".to_owned(), 2 => "top".to_owned(), value => value.to_string() }); }
    event.push_str(" Extras=[");
    for (key, value) in entries(&item.extras)? { event.push_str(key.as_deref().unwrap_or("null"));
        event.push('='); event.push_str(&value_text(&value)); event.push(' '); }
    event.push(']'); Ok(event)
}
pub(in crate::sync_storage) fn extras_equal(left: &Bundle, right: &Bundle, include_settings: bool) -> SyncResult<bool> {
    let left = entries(left)?; let right = entries(right)?;
    if include_settings && left.len() != right.len() { return Ok(false); }
    let (large, small) = if left.len() > right.len() { (&left, &right) } else { (&right, &left) };
    for (key, value) in large {
        if !include_settings && key.as_deref().map_or(false, |key| matches!(key,
            "expedited" | "ignore_settings" | "ignore_backoff" | "do_not_retry" | "force"
            | "upload" | "deletions_override" | "discard_deletions" | "expected_upload"
            | "expected_download" | "priority" | "allow_metered" | "initialize"
            | "schedule_as_expedited_job")) { continue; }
        let Some((_, other)) = small.iter().find(|(other, _)| other == key) else { return Ok(false); };
        let equal = match (value, other) {
            (SyncValue::Null, SyncValue::Null) => true,
            (SyncValue::String(a), SyncValue::String(b)) => a == b,
            (SyncValue::Integer(a), SyncValue::Integer(b)) => a == b,
            (SyncValue::Long(a), SyncValue::Long(b)) => a == b,
            (SyncValue::Boolean(a), SyncValue::Boolean(b)) => a == b,
            (SyncValue::Account(a), SyncValue::Account(b)) => a == b,
            (SyncValue::Float(a), SyncValue::Float(b)) => (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits(),
            (SyncValue::Double(a), SyncValue::Double(b)) => (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits(),
            _ => false,
        }; if !equal { return Ok(false); }
    } Ok(true)
}
