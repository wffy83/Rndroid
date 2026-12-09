// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutRequestPinProcessor and PinItemRequest lifecycle.

use crate::native_shortcut_state::{
    CallerIdentity, ComponentName, IntentSpec, PinRequest, ShortcutAuthority, ShortcutError,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const REQUEST_TYPE_SHORTCUT: i32 = 1;
pub const REQUEST_TYPE_APP_WIDGET: i32 = 2;

pub trait PinResultCallback: Send + Sync {
    fn on_pin_result(&self, accepted: bool) -> Result<(), String>;
}

#[derive(Clone)]
pub struct PinConfirmation {
    pub launcher_package: String,
    pub launcher_user_id: u32,
    pub confirmation_activity: ComponentName,
    pub request: Arc<PinRequestState>,
}

pub enum PreparedPinRequest {
    Unavailable,
    Confirmation(PinConfirmation),
}

pub struct PinRequestState {
    authority: Weak<ShortcutAuthority>,
    request_for_launcher: PinRequest,
    original_request: PinRequest,
    launcher_uid: u32,
    launcher_package: String,
    launcher_user_id: u32,
    accepted: AtomicBool,
    valid: AtomicBool,
    result_callback: Mutex<Option<Arc<dyn PinResultCallback>>>,
}

impl PinRequestState {
    pub(in crate::native_shortcut_state) fn new(
        authority: &Arc<ShortcutAuthority>,
        request_for_launcher: PinRequest,
        original_request: PinRequest,
        launcher_uid: u32,
        launcher_package: String,
        launcher_user_id: u32,
        result_callback: Option<Arc<dyn PinResultCallback>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            authority: Arc::downgrade(authority),
            request_for_launcher,
            original_request,
            launcher_uid,
            launcher_package,
            launcher_user_id,
            accepted: AtomicBool::new(false),
            valid: AtomicBool::new(true),
            result_callback: Mutex::new(result_callback),
        })
    }

    pub fn request(&self) -> &PinRequest {
        &self.request_for_launcher
    }

    pub fn launcher_uid(&self) -> u32 {
        self.launcher_uid
    }

    pub fn is_valid(&self, caller: CallerIdentity) -> Result<bool, ShortcutError> {
        if caller.uid != self.launcher_uid {
            return Ok(false);
        }
        Ok(self.valid.load(Ordering::Acquire) && !self.accepted.load(Ordering::Acquire))
    }

    pub fn accept(
        &self,
        caller: CallerIdentity,
        options: Option<IntentSpec>,
    ) -> Result<bool, ShortcutError> {
        self.enforce_launcher(caller)?;
        if !self.valid.load(Ordering::Acquire) {
            return Ok(false);
        }
        if self
            .accepted
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(ShortcutError::IllegalState(
                "accept() may be called only once".into(),
            ));
        }
        let authority = self
            .authority
            .upgrade()
            .ok_or_else(|| ShortcutError::IllegalState("ShortcutService has stopped".into()))?;
        let accepted = authority.accept_prepared_pin(
            caller,
            &self.launcher_package,
            self.launcher_user_id,
            &self.original_request,
            options.as_ref(),
        );
        self.valid.store(false, Ordering::Release);
        let callback = lock(&self.result_callback).take();
        match accepted {
            Ok(true) => {
                if let Some(callback) = callback {
                    let _ = callback.on_pin_result(true);
                }
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn invalidate(&self) {
        self.valid.store(false, Ordering::Release);
    }

    fn enforce_launcher(&self, caller: CallerIdentity) -> Result<(), ShortcutError> {
        if caller.uid != self.launcher_uid {
            Err(ShortcutError::Security(format!(
                "PinItemRequest belongs to uid {}, not {}",
                self.launcher_uid, caller.uid
            )))
        } else {
            Ok(())
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
