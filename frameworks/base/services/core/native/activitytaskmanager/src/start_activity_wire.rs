// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original `IActivityTaskManager.startActivity` transaction-1 request shape.
//!
//! Decodes the AIDL fields in their original order, retaining the Intent and binder identities
//! for the ActivityStarter permission checks and subsequent WMS launch.

use binder::{binder_impl::BorrowedParcel, SpIBinder, StatusCode};
use native_framework::native_bundle::Bundle;
use native_framework::native_intent::ParcelledIntent;

/// One decoded tx1 call, retaining nullable values and all original Binder identities.
pub(in crate::native_activity_task_manager) struct StartActivityWireRequest {
    /// Live IApplicationThread Binder, nullable exactly as Java AIDL supplies it.
    pub(in crate::native_activity_task_manager) caller: Option<SpIBinder>,
    /// Claimed caller package, checked against Binder UID before resolution.
    pub(in crate::native_activity_task_manager) calling_package: Option<String>,
    /// Optional attribution feature ID.
    pub(in crate::native_activity_task_manager) calling_feature_id: Option<String>,
    /// Original Intent with its Parcel-only fields retained.
    pub(in crate::native_activity_task_manager) intent: Option<ParcelledIntent>,
    /// Type resolved by the APP ContentResolver before this transaction.
    pub(in crate::native_activity_task_manager) resolved_type: Option<String>,
    /// Source Activity token for result delivery.
    pub(in crate::native_activity_task_manager) result_to: Option<SpIBinder>,
    /// Optional source activity embedded ID.
    pub(in crate::native_activity_task_manager) result_who: Option<String>,
    /// Result request code, including -1 for no result.
    pub(in crate::native_activity_task_manager) request_code: i32,
    /// ActivityStarter start flags, distinct from Intent flags.
    pub(in crate::native_activity_task_manager) start_flags: i32,
    /// Original ActivityOptions Bundle, distinct from Intent extras.
    pub(in crate::native_activity_task_manager) options: Option<Bundle>,
}

impl StartActivityWireRequest {
    /// Reads Java AIDL's exact parameter sequence, rejecting unadmitted ProfilerInfo rather
    /// than dropping a non-null value and its possible file descriptor.
    pub(in crate::native_activity_task_manager) fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let caller = parcel.read()?;
        let calling_package = parcel.read()?;
        let calling_feature_id = parcel.read()?;
        let intent = parcel.read()?;
        let resolved_type = parcel.read()?;
        let result_to = parcel.read()?;
        let result_who = parcel.read()?;
        let request_code = parcel.read()?;
        let start_flags = parcel.read()?;
        if parcel.read::<i32>()? != 0 {
            // The normal Instrumentation.execStartActivity call supplies null. The original
            // ProfilerInfo parcel, including its FD lifetime, must be admitted before support.
            return Err(StatusCode::BAD_VALUE);
        }
        let options = Bundle::read_typed_nullable(parcel)?;
        if parcel.get_data_position() != parcel.get_data_size() {
            return Err(StatusCode::BAD_VALUE);
        }
        Ok(Self {
            caller,
            calling_package,
            calling_feature_id,
            intent,
            resolved_type,
            result_to,
            result_who,
            request_code,
            start_flags,
            options,
        })
    }
}
