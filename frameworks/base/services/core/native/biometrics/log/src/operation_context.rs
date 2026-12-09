// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OperationContextExt selected update/observer value. The wrapped generated
//! stable AIDL object is the same object passed to a consumer, not a second HAL context.
use super::{BiometricContextProvider, SessionInfo};
use android_hardware_biometrics_common::aidl::android::hardware::biometrics::common::{
    DisplayState::DisplayState, OperationContext::OperationContext,
    OperationReason::OperationReason};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

struct Fields {
    session: Option<Arc<SessionInfo>>,
    display_on: bool,
    dock: i32,
    orientation: i32,
    fold: i32,
}
/// Same OperationContextExt object and same underlying generated OperationContext.
pub struct OperationContextExt {
    aidl: Arc<Mutex<OperationContext>>,
    fields: Mutex<Fields>,
    prompt: bool,
}
impl OperationContextExt {
    /// Original initial values; wrapped-context construction retains that exact value.
    pub fn new(context: Arc<Mutex<OperationContext>>, prompt: bool) -> Arc<Self> {
        Arc::new(Self { aidl: context, prompt, fields: Mutex::new(Fields {
            session: None, display_on: false, dock: 0, orientation: 0, fold: 0 }) })
    }
    /// Same wrapped AIDL object, rather than a freshly recomputed DTO.
    pub fn aidl_context(&self) -> Arc<Mutex<OperationContext>> { Arc::clone(&self.aidl) }
    /// Original getDisplayState.
    pub fn display_state(&self) -> i32 {
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).displayState.0
    }
    /// Original isCrypto.
    pub fn crypto(&self) -> bool {
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).isCrypto
    }
    /// Original getOrderAndIncrement uses the retained session, or -1 if there is none.
    pub fn order_and_increment(&self) -> i32 {
        let session = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).session.clone();
        session.map_or(-1, |session| session.order_and_increment())
    }
    /// Original ordered partial writes. No data guard spans a Display/Binder call.
    pub fn update(&self, provider: &BiometricContextProvider, crypto: bool)
        -> Result<(), CallbackFailure> {
        let aod = provider.is_aod();
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).isAod = aod;
        let display = match provider.display_state() {
            1 => DisplayState::LOCKSCREEN, 2 => DisplayState::NO_UI,
            3 => DisplayState::SCREENSAVER, 4 => DisplayState::AOD,
            _ => DisplayState::UNKNOWN,
        };
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).displayState = display;
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).isCrypto = crypto;
        let session = provider.session(if self.prompt { 2 } else { 1 });
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).session = session.clone();
        let (id, reason) = match session {
            Some(session) => (session.id()?, if self.prompt {
                OperationReason::BIOMETRIC_PROMPT } else { OperationReason::KEYGUARD }),
            None => (0, OperationReason::UNKNOWN),
        };
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id = id;
        self.aidl.lock().unwrap_or_else(std::sync::PoisonError::into_inner).reason = reason;
        let display_on = provider.display_on()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_on = display_on;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dock = provider.docked_state();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fold = provider.fold_state();
        let orientation = provider.rotation()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).orientation = orientation;
        Ok(())
    }
}
