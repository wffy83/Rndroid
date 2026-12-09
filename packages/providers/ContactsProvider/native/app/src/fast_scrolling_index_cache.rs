// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached FastScrollingIndexCache constructor and invalidation path.
//! Construction does not load its persisted index; only the original get/put
//! path (not a startup consumer) calls ensureLoaded.
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_shared_preferences_client::NativeSharedPreferences;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct State {
    cache: HashMap<Vec<u16>, Vec<u16>>,
    preference_loaded: bool,
}

pub(crate) struct FastScrollingIndexCache {
    cache_monitor: Monitor,
    state: Mutex<State>,
    preferences: NativeSharedPreferences,
}

// The production Java getInstance is NOT synchronized. Short field accesses
// avoid a Rust data race without introducing a class monitor across Context /
// SharedPreferences calls: competing original constructors can still race.
static INSTANCE: Mutex<Option<Arc<FastScrollingIndexCache>>> = Mutex::new(None);

impl FastScrollingIndexCache {
    pub(crate) fn instance(context: &Context) -> Result<Arc<Self>, CallbackFailure> {
        let current = INSTANCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(current) = current {
            return Ok(current);
        }
        let old_policy = native_strict_mode_client::allow_thread_disk_reads()?;
        let result: Result<(), CallbackFailure> = (|| {
            let preferences = context
                .default_shared_preferences()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let created = Arc::new(Self {
                cache_monitor: Monitor::new(),
                state: Mutex::new(State {
                    cache: HashMap::new(),
                    preference_loaded: false,
                }),
                preferences,
            });
            *INSTANCE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(created);
            Ok(())
        })();
        // Original finally restores the SAME original ThreadPolicy even when
        // obtaining preferences failed, and overrides that failure if it throws.
        native_strict_mode_client::set_thread_policy(&old_policy)?;
        result?;
        // Original return reads sSingleton again, rather than always returning
        // the local value when another original constructor won the race.
        Ok(INSTANCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .expect("a production cache instance was assigned")
            .clone())
    }

    pub(crate) fn invalidate(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.cache_monitor.enter();
        // Preserve the original prefix: a thrown edit/remove/commit leaves the
        // old in-memory fields, while a normal commit(false) still clears them.
        self.preferences
            .edit()?
            .remove("LetterCountCache")?
            .commit()?;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.cache.clear();
            state.preference_loaded = true;
        }
        if native_log_output::is_loggable("LetterCountCache", 2) {
            native_log_output::verbose_nullable(
                native_log_output::MAIN,
                Some(&"LetterCountCache".encode_utf16().collect::<Vec<_>>()),
                Some(&"Invalidated".encode_utf16().collect::<Vec<_>>()),
            )?;
        }
        Ok(())
    }
}
