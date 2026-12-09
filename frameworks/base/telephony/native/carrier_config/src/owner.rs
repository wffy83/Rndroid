// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Context-cached CarrierConfigManager.
use crate::native_context_impl::ManagerOuterContext;
use std::sync::Arc;

pub(crate) struct CarrierConfigManager {
    _context: Arc<ManagerOuterContext>,
}

impl CarrierConfigManager {
    pub(crate) fn new(context: Arc<ManagerOuterContext>) -> Arc<Self> {
        Arc::new(Self { _context: context })
    }
}
