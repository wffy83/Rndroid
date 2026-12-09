// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CountryMonitor, including its uncached Locale fallback and the
//! CountryDetector listener's actual main-Looper callback and partial commits.
use native_application_abi::SourceBinding;
use native_context_sdk::{Context, CountryListener};
use native_handler_runtime::{CallbackFailure, Looper};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

/// The concrete enclosing ContactsDatabaseHelper's original update Runnable.
pub(crate) trait CountryChanged: Send + Sync + 'static {
    fn update_country(self: Arc<Self>) -> Result<(), CallbackFailure>;
}

pub(crate) struct CountryMonitor {
    monitor: Monitor,
    current_iso: Mutex<Option<Vec<u16>>>,
    context: Context,
    // Only an inward parent edge. An accepted listener below separately roots
    // the SAME enclosing helper for its entire original registration lifetime.
    update_callback: Option<Weak<dyn CountryChanged>>,
    source: SourceBinding,
}

impl CountryMonitor {
    pub(crate) fn new(
        context: Context,
        source: SourceBinding,
        update_callback: Option<Weak<dyn CountryChanged>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            monitor: Monitor::new(),
            current_iso: Mutex::new(None),
            context,
            update_callback,
            source,
        })
    }

    pub(crate) fn country_iso(self: &Arc<Self>) -> Result<Vec<u16>, CallbackFailure> {
        let _synchronized = self.monitor.enter();
        if self
            .current_iso
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none()
        {
            let detector = self
                .context
                .country_detector()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let country = match detector.as_ref() {
                Some(detector) => detector.detect_country()?,
                None => None,
            };
            let Some(country) = country else {
                // Original fallback is evaluated each time; it does NOT populate
                // mCurrentCountryIso or fabricate a Country/service/listener.
                return super::locale_values::default_country();
            };
            *self
                .current_iso
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(country.country_iso().to_vec());
            // This is after the original mCurrentCountryIso assignment. Failed
            // registration does not roll back that already visible field.
            let source = self.source.rooted_shared().ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "CountryMonitor lost its original loaded code issuer",
                ))
            })?;
            let update = self
                .update_callback
                .as_ref()
                .map(|callback| {
                    callback.upgrade().ok_or_else(|| {
                        CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            "CountryMonitor lost its original update Runnable owner",
                        ))
                    })
                })
                .transpose()?;
            let same_monitor = self.clone();
            let listener = CountryListener::new(&source, move |country| {
                let country = country.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // The original callback is not synchronized on CountryMonitor.
                // End the short Rust storage loan before invoking the updater.
                *same_monitor
                    .current_iso
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(country.country_iso().to_vec());
                if let Some(update) = update.as_ref() {
                    update.clone().update_country()?;
                }
                Ok(())
            });
            let main_queue = Looper::main_queue();
            detector
                .as_ref()
                .expect("a Country was returned only by this detector")
                .add_country_listener(&listener, main_queue.as_ref())?;
            // CountryMonitor has no original unregister/close method. The real
            // CountryDetector map, not this local temporary, owns registration.
        }
        Ok(self
            .current_iso
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("original country field committed before listener")
            .clone())
    }
}
