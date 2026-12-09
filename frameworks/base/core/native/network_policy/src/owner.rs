// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/NetworkPolicy.java
// Copyright (C) 2011 The Android Open Source Project

//! Shared android.net.NetworkPolicy values, retaining the original template and rule.
#![allow(missing_docs)]

use crate::native_recurrence_rule::{CycleError, PolicyCycleFields, RecurrenceRule};
use native_network_template_client::NetworkTemplate;
use std::sync::Arc;

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct RestoredFields {
    pub warning_bytes: i64,
    pub limit_bytes: i64,
    pub last_warning_snooze: i64,
    pub last_limit_snooze: i64,
    pub metered: bool,
    pub inferred: bool,
}

#[derive(Eq, PartialEq)]
struct Policy {
    template: NetworkTemplate,
    cycle: RecurrenceRule,
    fields: RestoredFields,
    last_rapid_snooze: i64,
}

#[derive(Clone, Eq, PartialEq)]
pub struct NetworkPolicy(Arc<Policy>);

impl NetworkPolicy {
    /// The eight-argument restore constructor defaults rapid snooze to SNOOZE_NEVER.
    pub fn from_restore(template: &NetworkTemplate, cycle: &RecurrenceRule, fields: RestoredFields) -> Self {
        Self(Arc::new(Policy {
            template: template.clone(),
            cycle: cycle.clone(),
            fields,
            last_rapid_snooze: -1,
        }))
    }

    pub fn fields(&self) -> RestoredFields { self.0.fields }

    pub fn cycle_persistence_fields(&self) -> PolicyCycleFields {
        self.0.cycle.persistence_fields()
    }

    pub fn first_cycle_at(&self, now_millis: i64) -> Result<Option<(i64, i64)>, CycleError> {
        self.0.cycle.first_cycle_at(now_millis)
    }
}
