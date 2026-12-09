// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AlarmManagerInternal LocalServices provider, published before IAlarmManager.
use crate::native_alarm::{AlarmError, NativeAlarmManagerInternal};
use native_framework::{
    native_local_services::{add_typed_service, get_typed_service, DuplicateService},
    native_pending_intent_client::NativePendingIntent,
};
use std::sync::Arc;

const NAME: &str = "com.android.server.AlarmManagerInternal";

impl NativeAlarmManagerInternal {
    /// Acquires the original LocalService without caching its publication.
    pub(crate) fn get() -> Option<Arc<Self>> {
        get_typed_service(NAME).map(|value| value.downcast().expect("AlarmManagerInternal provider type"))
    }

    /// Receives AMS's already-retained PendingIntent Binder capability.
    pub(crate) fn remove_binder(&self, operation: Option<&binder::SpIBinder>) -> binder::Result<()> {
        let operation = operation.cloned().map(NativePendingIntent::from_parcel_binder).transpose()
            .map_err(|error| crate::native_alarm::alarm_status(AlarmError::PendingIntent(error)))?;
        self.remove_pending_intent(operation.as_ref()).map_err(crate::native_alarm::alarm_status)
    }
}

pub(crate) fn publish(local: NativeAlarmManagerInternal) -> Result<(), DuplicateService> {
    match add_typed_service(NAME, Arc::new(local)) {
        0 => Ok(()),
        _ => Err(DuplicateService),
    }
}
