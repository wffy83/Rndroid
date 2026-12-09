// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/framework/java/android/os/PowerWhitelistManager.java
// Copyright (C) 2019 The Android Open Source Project

//! Original PowerWhitelistManager instance; Context performs the nested manager lookups.
use crate::native_context_impl::ManagerOuterContext;
use crate::native_power_exemption_manager::PowerExemptionManager;
use binder::SpIBinder;
use std::sync::Arc;

pub(crate) struct PowerWhitelistManager {
    _context: Arc<ManagerOuterContext>,
    _service: SpIBinder,
    power_exemption: Arc<PowerExemptionManager>,
}

impl PowerWhitelistManager {
    pub(crate) fn new(
        context: Arc<ManagerOuterContext>,
        service: SpIBinder,
        power_exemption: Arc<PowerExemptionManager>,
    ) -> Arc<Self> {
        Arc::new(Self { _context: context, _service: service, power_exemption })
    }

    /// Delegate every query to the constructor-retained PowerExemptionManager.
    pub(crate) fn get_whitelisted_app_ids(&self, including_idle: bool) -> binder::Result<Vec<i32>> {
        self.power_exemption.app_ids(including_idle)
    }
}
