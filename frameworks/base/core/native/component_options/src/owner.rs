// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ComponentOptions.java
// Copyright (C) 2021 The Android Open Source Project

//! Original ComponentOptions fields embedded in the actual Activity or Broadcast options.

/// Nullable BAL value and its independent permission flag.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct State {
    bal_allowed: Option<bool>,
    /// Original false default, independent of ordinary BAL.
    pub bal_allowed_by_permission: bool,
}

impl State {
    /// Original deprecated setter stores explicit true or false.
    pub fn set_bal(&mut self, allowed: bool) {
        self.bal_allowed = Some(allowed);
    }

    /// Reads the original nullable BAL value.
    pub fn bal_allowed(&self) -> Option<bool> {
        self.bal_allowed
    }
}
