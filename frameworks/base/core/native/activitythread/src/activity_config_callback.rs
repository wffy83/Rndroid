// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityClientRecord.init's one callback identity and original whole-record capture.
//! Configuration dispatch directly reaches this same record's original ActivityThread.
use super::activity_client_record::ActivityClientRecord;
use crate::native_view_root_impl::{ActivityConfigCallbackRecord, ActivityConfigCallbackRecordLink};
pub(super) use crate::native_view_root_impl::ActivityConfigCallbackReference;
use std::rc::{Rc, Weak};
use crate::native_configuration::ConfigurationReference;
use native_handler_runtime::CallbackFailure;

pub(super) struct ActivityConfigCallback {
    record: Weak<ActivityClientRecord>,
}

impl ActivityConfigCallback {
    pub(super) fn new(record: Weak<ActivityClientRecord>) -> Self { Self { record } }
}

impl ActivityConfigCallbackRecordLink for ActivityConfigCallback {
    fn retain_record(&self) -> Option<Rc<dyn ActivityConfigCallbackRecord>> {
        self.record.upgrade().map(|record| record as Rc<dyn ActivityConfigCallbackRecord>)
    }

    fn on_configuration_changed(&self, override_config: &ConfigurationReference,
        new_display_id: i32) -> Result<(), CallbackFailure> {
        // The outward Reference retains this exact record while invoking its link.
        let record = self.record.upgrade().expect("active rooted configuration callback");
        if record.activity().is_none() {
            const TEXT: &[u8] = b"Received config update for non-existing activity";
            let mut message = [0_u16; TEXT.len()];
            for (unit, byte) in message.iter_mut().zip(TEXT) { *unit = u16::from(*byte); }
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        record.main_thread().handle_activity_configuration_changed(
            &record, override_config, new_display_id, false)
    }
}
