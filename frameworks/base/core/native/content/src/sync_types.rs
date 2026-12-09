// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework SyncResult/SyncStats and the original admitted Account/Bundle Sync values.
//! These are values, not another Content, account, provider or scheduling authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_account_framework_values::Account;
use crate::native_bundle::{Bundle, BundleWriteValue, SyncValue, SyncReadError};
use native_handler_runtime::CallbackFailure;
pub use native_content_aidl::aidl::android::content::nativecontent::{
    NativeContentStringUtf16::NativeContentStringUtf16 as Text,
    NativeSyncAccount::NativeSyncAccount as WireAccount,
    NativeSyncExtra::NativeSyncExtra as WireExtra,
    NativeSyncRequest::NativeSyncRequest as WireRequest,
    NativeSyncStats::NativeSyncStats as WireStats,
    NativeSyncResult::NativeSyncResult as WireResult};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncStats {
    pub num_auth_exceptions: i64, pub num_io_exceptions: i64,
    pub num_parse_exceptions: i64, pub num_conflict_detected_exceptions: i64,
    pub num_inserts: i64, pub num_updates: i64, pub num_deletes: i64,
    pub num_entries: i64, pub num_skipped_entries: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncResult {
    pub sync_already_in_progress: bool, pub too_many_deletions: bool,
    pub too_many_retries: bool, pub database_error: bool, pub full_sync_requested: bool,
    pub partial_sync_unavailable: bool, pub more_records_to_get: bool,
    pub delay_until: i64, pub stats: SyncStats,
}
impl SyncResult {
    pub fn already_in_progress() -> Self { Self { sync_already_in_progress: true, ..Default::default() } }
    pub fn has_hard_error(&self) -> bool {
        self.stats.num_parse_exceptions > 0 || self.stats.num_conflict_detected_exceptions > 0
            || self.stats.num_auth_exceptions > 0 || self.too_many_deletions
            || self.too_many_retries || self.database_error
    }
    pub fn has_soft_error(&self) -> bool { self.sync_already_in_progress || self.stats.num_io_exceptions > 0 }
    pub fn has_error(&self) -> bool { self.has_soft_error() || self.has_hard_error() }
    pub fn made_some_progress(&self) -> bool {
        (self.stats.num_deletes > 0 && !self.too_many_deletions)
            || self.stats.num_inserts > 0 || self.stats.num_updates > 0
    }
    pub fn to_wire(&self) -> WireResult {
        WireResult { syncAlreadyInProgress: self.sync_already_in_progress,
            tooManyDeletions: self.too_many_deletions, tooManyRetries: self.too_many_retries,
            databaseError: self.database_error, fullSyncRequested: self.full_sync_requested,
            partialSyncUnavailable: self.partial_sync_unavailable, moreRecordsToGet: self.more_records_to_get,
            delayUntil: self.delay_until, stats: WireStats {
                numAuthExceptions: self.stats.num_auth_exceptions, numIoExceptions: self.stats.num_io_exceptions,
                numParseExceptions: self.stats.num_parse_exceptions,
                numConflictDetectedExceptions: self.stats.num_conflict_detected_exceptions,
                numInserts: self.stats.num_inserts, numUpdates: self.stats.num_updates,
                numDeletes: self.stats.num_deletes, numEntries: self.stats.num_entries,
                numSkippedEntries: self.stats.num_skipped_entries } }
    }
    pub fn from_wire(value: &WireResult) -> Self {
        Self { sync_already_in_progress: value.syncAlreadyInProgress,
            too_many_deletions: value.tooManyDeletions, too_many_retries: value.tooManyRetries,
            database_error: value.databaseError, full_sync_requested: value.fullSyncRequested,
            partial_sync_unavailable: value.partialSyncUnavailable, more_records_to_get: value.moreRecordsToGet,
            delay_until: value.delayUntil, stats: SyncStats {
                num_auth_exceptions: value.stats.numAuthExceptions, num_io_exceptions: value.stats.numIoExceptions,
                num_parse_exceptions: value.stats.numParseExceptions,
                num_conflict_detected_exceptions: value.stats.numConflictDetectedExceptions,
                num_inserts: value.stats.numInserts, num_updates: value.stats.numUpdates,
                num_deletes: value.stats.numDeletes, num_entries: value.stats.numEntries,
                num_skipped_entries: value.stats.numSkippedEntries } }
    }
}
/// One original SyncRequest's fields. Null Bundle is never silently an empty Bundle here.
#[derive(Clone)]
pub struct SyncRequest {
    pub account: Option<Account>, pub authority: Option<String>, pub extras: Option<Bundle>,
    pub is_periodic: bool, pub run_time_seconds: i64, pub flex_time_seconds: i64,
}
fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn original_boxed(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    match error.downcast::<CallbackFailure>() {
        Ok(original) => *original,
        Err(error) => CallbackFailure::from_boxed(error),
    }
}
fn status(error: binder::StatusCode) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(error))
}
pub fn text(value: Option<&str>) -> Text { Text { codeUnits: value.map(|s| s.to_utf16_vec()) } }
pub fn string(value: &Text) -> Result<Option<String>, CallbackFailure> {
    value.codeUnits.as_ref().map(|units| String::from_utf16(units)
        .map_err(|_| diagnostic("Native Sync String owner has no isolated-surrogate representation"))).transpose()
}
pub fn account_to_wire(account: &Account) -> WireAccount {
    WireAccount { name: text(Some(&account.name)), accountType: text(Some(&account.account_type)),
        accessId: account.access_id.as_deref().map(|access| text(Some(access))) }
}
pub fn account_from_wire(account: &WireAccount) -> Result<Account, CallbackFailure> {
    // Native AIDL carries the original Account fields; decode through the real Account
    // CREATOR, including its process-shared first-access effect, not a local access cache.
    let name = string(&account.name)?; let kind = string(&account.accountType)?;
    let access = account.accessId.as_ref().map(string).transpose()?.flatten();
    let mut parcel = binder::binder_impl::Parcel::new();
    parcel.borrowed().write(&name).map_err(status)?;
    parcel.borrowed().write(&kind).map_err(status)?;
    parcel.borrowed().write(&access).map_err(status)?;
    unsafe { parcel.borrowed_ref().set_data_position(0).map_err(status)?; }
    crate::native_account_client::read_account_parcel(parcel.borrowed_ref())
        .map_err(original_boxed)
}
/// Validated scalar/Account entries in Bundle's preserved ArrayMap order.
pub fn entries(bundle: &Bundle) -> Result<Vec<(Option<String>, SyncValue<Account>)>, CallbackFailure> {
    bundle.sync_entries_typed(crate::native_account_client::read_account_parcel)
        .map_err(|error| match error {
            SyncReadError::Parcel(error) => status(error),
            SyncReadError::Account(error) => original_boxed(error),
        })
}
/// Original ContentResolver.validateSyncExtrasBundle catch boundary. Account decoding keeps
/// the producer's BadParcelable/permission failure and RuntimeException is wrapped with that
/// same cause. Opaque unsupported Native value decoders are not fabricated RuntimeExceptions.
pub fn validate_sync_extras(extras: Option<&Bundle>) -> Result<(), CallbackFailure> {
    let result = match extras { Some(extras) => entries(extras).map(|_| ()),
        None => Err(native_throwable_sdk::null_pointer_failure()) };
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let Some(readout) = native_throwable_sdk::borrowed_readout(&error) else { return Err(error); };
            if !readout.operations.runtime_exception { return Err(error); }
            let cause = native_throwable_sdk::retained_cause(&error)
                .expect("same caught RuntimeException lease");
            Err(native_throwable_sdk::illegal_argument_message_cause(Some(
                &"error unparceling Bundle".to_utf16_vec()), cause))
        },
    }
}
pub fn extras_to_wire(bundle: &Bundle) -> Result<Vec<WireExtra>, CallbackFailure> {
    entries(bundle)?.into_iter().map(|(key, value)| {
        let mut extra = WireExtra { key: key.as_deref().map(|key| text(Some(key))),
            ..Default::default() };
        match value {
            SyncValue::Null => {},
            SyncValue::String(value) => { extra.kind = 1; extra.stringValue = Some(text(Some(&value))); },
            SyncValue::Integer(value) => { extra.kind = 2; extra.bits = i64::from(value); },
            SyncValue::Long(value) => { extra.kind = 3; extra.bits = value; },
            SyncValue::Float(value) => { extra.kind = 4; extra.bits = i64::from(value.to_bits()); },
            SyncValue::Double(value) => { extra.kind = 5; extra.bits = value.to_bits() as i64; },
            SyncValue::Boolean(value) => { extra.kind = 6; extra.bits = i64::from(value); },
            SyncValue::Account(value) => { extra.kind = 7; extra.accountValue = Some(account_to_wire(&value)); },
        }
        Ok(extra)
    }).collect()
}
pub fn bundle_from_entries(values: &[(Option<String>, SyncValue<Account>)]) -> Result<Bundle, CallbackFailure> {
    type Writer<'a> = Box<dyn Fn(&mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode> + 'a>;
    let writers: Vec<Option<Writer<'_>>> = values.iter().map(|(_, value)| match value {
        SyncValue::Account(account) => Some(Box::new(move |parcel: &mut binder::binder_impl::BorrowedParcel<'_>|
            account.write_parcel_body(parcel).map_err(|error| match error {
                crate::native_account_framework_values::AccountParcelError::Parcel(status) => status,
                _ => unreachable!("Account.writeToParcel only returns original Parcel write failures"),
            })) as Writer<'_>),
        _ => None,
    }).collect();
    let typed: Vec<_> = values.iter().zip(writers.iter()).map(|((_, value), writer)| match value {
        SyncValue::Null => BundleWriteValue::String(None),
        SyncValue::String(value) => BundleWriteValue::String(Some(value)),
        SyncValue::Integer(value) => BundleWriteValue::Integer(*value),
        SyncValue::Long(value) => BundleWriteValue::Long(*value),
        SyncValue::Float(value) => BundleWriteValue::Float(*value),
        SyncValue::Double(value) => BundleWriteValue::Double(*value),
        SyncValue::Boolean(value) => BundleWriteValue::Boolean(*value),
        SyncValue::Account(_) => BundleWriteValue::Parcelable {
            class_name: "android.accounts.Account", write: writer.as_ref().expect("Account writer").as_ref() },
    }).collect();
    let borrowed: Vec<_> = values.iter().zip(typed.iter()).map(|((key, _), value)| (key.as_deref(), value)).collect();
    Bundle::from_nullable_typed_entries(&borrowed).map_err(status)
}
pub fn extras_from_wire(extras: &[WireExtra]) -> Result<Bundle, CallbackFailure> {
    extras_from_iter(extras.iter().map(Some))
}
/// Decodes the selected nullable AIDL array without dropping holes or replacing it with empty.
/// A null entry has no admitted Bundle-entry producer and remains an explicit Native diagnostic.
pub fn extras_from_nullable_wire(extras: &[Option<WireExtra>]) -> Result<Bundle, CallbackFailure> {
    extras_from_iter(extras.iter().map(Option::as_ref))
}
fn extras_from_iter<'a>(extras: impl Iterator<Item = Option<&'a WireExtra>> + Clone)
    -> Result<Bundle, CallbackFailure> {
    // Account bodies inside a Bundle remain lazy. AIDL reconstructs the existing parcel
    // fields, not an Account instance; the actual keySet/get consumer invokes CREATOR.
    type Writer = Box<dyn Fn(&mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode>>;
    let writers: Vec<Option<Writer>> = extras.clone().map(|extra| {
        let extra = extra.ok_or_else(|| diagnostic(
            "Native Sync nullable extra has no admitted Bundle entry representation"))?;
        if extra.kind != 7 { return Ok(None); }
        let account = extra.accountValue.as_ref()
            .ok_or_else(|| diagnostic("Native Sync Account extra has no Account body"))?;
        let name = string(&account.name)?;
        let kind = string(&account.accountType)?;
        let access = account.accessId.as_ref().map(string).transpose()?.flatten();
        Ok(Some(Box::new(move |parcel: &mut binder::binder_impl::BorrowedParcel<'_>|
            Account::write_parcel_fields(parcel, name.as_deref(), kind.as_deref(), access.as_deref())) as Writer))
    }).collect::<Result<_, CallbackFailure>>()?;
    let values: Vec<(Option<String>, SyncValue<Account>)> = extras.map(|extra| {
        let extra = extra.ok_or_else(|| diagnostic(
            "Native Sync nullable extra has no admitted Bundle entry representation"))?;
        let key = extra.key.as_ref().map(string).transpose()?.flatten();
        let value = match extra.kind {
            0 => SyncValue::Null,
            1 => match extra.stringValue.as_ref().map(string).transpose()?.flatten() {
                Some(value) => SyncValue::String(value), None => SyncValue::Null },
            2 => SyncValue::Integer(extra.bits as i32), 3 => SyncValue::Long(extra.bits),
            4 => SyncValue::Float(f32::from_bits(extra.bits as u32)),
            5 => SyncValue::Double(f64::from_bits(extra.bits as u64)),
            6 => SyncValue::Boolean(extra.bits != 0),
            7 => SyncValue::Null, // The retained original fields are written below, still lazy.
            _ => return Err(diagnostic("Native Sync extra has no admitted Android value type")),
        };
        Ok((key, value))
    }).collect::<Result<Vec<_>, CallbackFailure>>()?;
    let typed: Vec<_> = values.iter().zip(writers.iter()).map(|((_, value), writer)| {
        if let Some(writer) = writer { return BundleWriteValue::Parcelable {
            class_name: "android.accounts.Account", write: writer.as_ref() }; }
        match value {
            SyncValue::Null => BundleWriteValue::String(None),
            SyncValue::String(value) => BundleWriteValue::String(Some(value)),
            SyncValue::Integer(value) => BundleWriteValue::Integer(*value),
            SyncValue::Long(value) => BundleWriteValue::Long(*value),
            SyncValue::Float(value) => BundleWriteValue::Float(*value),
            SyncValue::Double(value) => BundleWriteValue::Double(*value),
            SyncValue::Boolean(value) => BundleWriteValue::Boolean(*value),
            SyncValue::Account(_) => unreachable!("Wire reconstruction never constructs a Bundle Account"),
        }
    }).collect();
    let borrowed: Vec<_> = values.iter().zip(typed.iter())
        .map(|((key, _), value)| (key.as_deref(), value)).collect();
    Bundle::from_nullable_typed_entries(&borrowed).map_err(status)
}
impl SyncRequest {
    pub fn from_wire(request: &WireRequest) -> Result<Self, CallbackFailure> {
        Ok(Self { account: request.account.as_ref().map(account_from_wire).transpose()?,
            authority: request.authority.as_ref().map(string).transpose()?.flatten(),
            extras: request.extras.as_ref().map(|extras| extras_from_nullable_wire(extras)).transpose()?,
            is_periodic: request.isPeriodic, run_time_seconds: request.runTimeSeconds,
            flex_time_seconds: request.flexTimeSeconds })
    }
    pub fn to_wire(&self) -> Result<WireRequest, CallbackFailure> {
        Ok(WireRequest { account: self.account.as_ref().map(account_to_wire),
            authority: self.authority.as_deref().map(|s| text(Some(s))),
            extras: self.extras.as_ref().map(|extras| extras_to_wire(extras)
                .map(|values| values.into_iter().map(Some).collect())).transpose()?,
            isPeriodic: self.is_periodic,
            runTimeSeconds: self.run_time_seconds, flexTimeSeconds: self.flex_time_seconds })
    }
}
