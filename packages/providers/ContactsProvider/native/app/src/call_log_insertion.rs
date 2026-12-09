// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actually constructed DefaultCallLogInsertionHelper singleton. Its phone
//! parser/geocoder are not initialized by construction or raw CallLog syncing.
use native_application_abi::SourceBinding;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCE: Mutex<Option<Arc<DefaultCallLogInsertionHelper>>> = Mutex::new(None);

#[allow(dead_code)] // Constructor captures stay live; phone insertion is not part of startup.
pub(crate) struct DefaultCallLogInsertionHelper {
    pub(crate) country_monitor: Arc<super::country_monitor::CountryMonitor>,
    pub(crate) locale: Option<LocaleValue>,
}
impl DefaultCallLogInsertionHelper {
    pub(crate) fn instance(
        context: &Context,
        source: &SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let _class_monitor = CLASS_MONITOR.enter();
        if let Some(current) = INSTANCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return Ok(current);
        }
        let country_monitor =
            super::country_monitor::CountryMonitor::new(context.clone(), source.clone(), None);
        // This really captures Configuration.locale, not Locale.getDefault nor
        // the later live configuration. A nullable original field remains null.
        let resources = context
            .context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locale = resources.configuration()?.locale();
        let current = Arc::new(Self {
            country_monitor,
            locale,
        });
        *INSTANCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(current.clone());
        Ok(current)
    }
}
