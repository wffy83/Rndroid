// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original JobInfo.equals for the issued value domain and the real UsageStats mappings job.
//! ClipData/TriggerContentUri positive producers remain rejected by the original Parcel owner.

use super::JobInfo;
use native_handler_runtime::CallbackFailure;

/// Borrows two references issued by this same JobInfo owner. No APP Rust ABI or new C entry.
/// Every currently accepted Builder/Parcel issues these exact immutable allocations. Positive
/// ClipData/TriggerContentUri cannot inhabit one: model::read still rejects them explicitly.
/// Non-null NetworkRequest value comparison remains unpaired, and is not reached by USS's
/// actual left job (network null). It is never substituted with false/equal/serialized bytes.
pub fn equals(left: &JobInfo, right: Option<&JobInfo>)
    -> Result<bool, CallbackFailure> {
    let Some(right) = right else { return Ok(false); };
    let left = &left.0;
    let right = &right.0;
    let a = &left.fields;
    let b = &right.fields;
    if a.id != b.id { return Ok(false); }
    if !crate::native_bundle::base_bundle_kindof_equals(Some(&left.extras), Some(&right.extras))? {
        return Ok(false);
    }
    if !crate::native_bundle::Bundle::kindof_equals(
        left.transient_extras.as_ref(), right.transient_extras.as_ref())? {
        return Ok(false);
    }
    // Original mClipData identity and mClipGrantFlags: all accepted values are null/0.
    // There is no positive producer/field or alternate default/SDK setter in this owner.
    if left.service != right.service { return Ok(false); }
    if a.constraints != b.constraints { return Ok(false); }
    if a.preferred_constraints != b.preferred_constraints { return Ok(false); }
    // Original Arrays.equals(mTriggerContentUris): all accepted values are null (NOT empty).
    if a.trigger_update_delay != b.trigger_update_delay { return Ok(false); }
    if a.trigger_max_delay != b.trigger_max_delay { return Ok(false); }
    if a.early_constraint != b.early_constraint { return Ok(false); }
    if a.late_constraint != b.late_constraint { return Ok(false); }
    match (&left.network, &right.network) {
        (None, None) => {},
        (None, Some(_)) | (Some(_), None) => return Ok(false),
        (Some(left), Some(right)) if left.as_owner_reference() == right.as_owner_reference() => {},
        (Some(_), Some(_)) => return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "JobInfo.equals non-null NetworkRequest value comparison is unpaired"))),
    }
    if a.download_bytes != b.download_bytes { return Ok(false); }
    if a.upload_bytes != b.upload_bytes { return Ok(false); }
    if a.minimum_chunk_bytes != b.minimum_chunk_bytes { return Ok(false); }
    if a.min_latency != b.min_latency { return Ok(false); }
    if a.max_delay != b.max_delay { return Ok(false); }
    if a.periodic != b.periodic { return Ok(false); }
    if a.persisted != b.persisted { return Ok(false); }
    if a.interval != b.interval { return Ok(false); }
    if a.flex != b.flex { return Ok(false); }
    if a.initial_backoff != b.initial_backoff { return Ok(false); }
    if a.backoff_policy != b.backoff_policy { return Ok(false); }
    if a.bias != b.bias { return Ok(false); }
    if a.priority != b.priority { return Ok(false); }
    Ok(a.flags == b.flags)
}
