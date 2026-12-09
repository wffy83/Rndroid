// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/alarm/Alarm.java
// Copyright (C) 2020 The Android Open Source Project

//! Alarm's retained failures from the original time-zone owners.
use native_framework::native_core_oj::native_time_zone::FactoryError;
use std::{fmt, sync::Arc};

#[derive(Debug)]
enum Cause {
    Factory(FactoryError),
    System(crate::native_system_time_zone::Error),
}
/// Retains the actual owner error, including the original ZoneInfoDb policy payload.
/// Cloned Alarm errors share this exception object, not just a classified message.
#[derive(Clone, Debug)]
pub struct TimeZoneFailure(Arc<Cause>);
impl TimeZoneFailure {
    pub(crate) fn factory(cause: FactoryError) -> Self {
        Self(Arc::new(Cause::Factory(cause)))
    }
    pub(crate) fn system(cause: crate::native_system_time_zone::Error) -> Self {
        Self(Arc::new(Cause::System(cause)))
    }
    /// Original cause for transport/exception routing, with its typed payload intact.
    pub fn cause(&self) -> &(dyn std::error::Error + 'static) {
        match self.0.as_ref() {
            Cause::Factory(e) => e,
            Cause::System(e) => e,
        }
    }
}
impl PartialEq for TimeZoneFailure {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for TimeZoneFailure {}
impl fmt::Display for TimeZoneFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.cause(), f)
    }
}
impl std::error::Error for TimeZoneFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause())
    }
}
