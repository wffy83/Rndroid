// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/phone/KeyguardBypassController.kt
// Copyright (C) 2019 The Android Open Source Project

//! KeyguardBypassController's shared bypass-enabled decision used by the locked media row.
use crate::{
    device_posture_controller::{DevicePostureController, UNKNOWN},
    keyguard_slice_provider::BypassController,
    keyguard_state_controller::KeyguardStateController,
    tuner_service::{TunableRegistration, TunerService},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use std::sync::{atomic::{AtomicBool, AtomicI32, Ordering}, Arc, OnceLock};

mod ids { include!(concat!(env!("OUT_DIR"), "/systemui_keyguard_slice_resource_ids.rs")); }

const FACE_DISMISSES_KEYGUARD: &str = "face_unlock_dismisses_keyguard";
const ALWAYS: i32 = 1;
const NEVER: i32 = 2;

pub(crate) struct KeyguardBypassController {
    keyguard: Arc<KeyguardStateController>,
    posture: Arc<DevicePostureController>,
    bypass_override: i32,
    allowed_posture: i32,
    posture_state: AtomicI32,
    enabled: AtomicBool,
    posture_callback: OnceLock<Arc<dyn Fn(i32) + Send + Sync>>,
    tuning: OnceLock<TunableRegistration>,
}

impl KeyguardBypassController {
    pub(crate) fn new(
        application: &InwardApplicationContext,
        keyguard: Arc<KeyguardStateController>,
        posture: Arc<DevicePostureController>,
        tuner: Arc<TunerService>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = application.rooted()?;
        let context = Context::from_borrowed(root.as_abi());
        let resources = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bypass_override = resources.integer(ids::CONFIG_FACE_UNLOCK_BYPASS_OVERRIDE)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let allowed_posture = resources.integer(ids::CONFIG_FACE_AUTH_SUPPORTED_POSTURE)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let package = context.package_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let has_face = package.has_system_feature(Some("android.hardware.biometrics.face"), 0)
            .map_err(Error::into_callback_failure)?;
        let controller = Arc::new(Self {
            keyguard, posture, bypass_override, allowed_posture,
            posture_state: AtomicI32::new(UNKNOWN),
            enabled: AtomicBool::new(false),
            posture_callback: OnceLock::new(),
            tuning: OnceLock::new(),
        });
        // The original constructor returns before tuning or posture subscription
        // when PackageManager reports no face feature.
        if !has_face { return Ok(controller); }
        if allowed_posture != UNKNOWN {
            let owner = Arc::downgrade(&controller);
            let callback: Arc<dyn Fn(i32) + Send + Sync> = Arc::new(move |posture| {
                if let Some(owner) = owner.upgrade() {
                    owner.posture_state.store(posture, Ordering::Release);
                }
            });
            controller.posture.add_callback(callback.clone());
            assert!(controller.posture_callback.set(callback).is_ok());
        }
        let default = resources.boolean(crate::sysui_initialization_ids::CONFIG_FACEAUTHDISMISSESKEYGUARD)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let owner = Arc::downgrade(&controller);
        let service = Arc::downgrade(&tuner);
        let registration = tuner.add_tunable(FACE_DISMISSES_KEYGUARD, Arc::new(move |_| {
            let Some(owner) = owner.upgrade() else { return Ok(()) };
            let service = service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let value = service.int_value(FACE_DISMISSES_KEYGUARD, i32::from(default))?;
            owner.enabled.store(value != 0, Ordering::Release);
            Ok(())
        }))?;
        assert!(controller.tuning.set(registration).is_ok());
        Ok(controller)
    }
}

impl BypassController for KeyguardBypassController {
    fn bypass_enabled(&self) -> bool {
        let enabled = match self.bypass_override {
            ALWAYS => true,
            NEVER => false,
            _ => self.enabled.load(Ordering::Acquire),
        };
        enabled && self.keyguard.state().security.face_auth_enabled
            && (self.allowed_posture == UNKNOWN
                || self.allowed_posture == self.posture_state.load(Ordering::Acquire))
    }
}

impl Drop for KeyguardBypassController {
    fn drop(&mut self) {
        if let Some(callback) = self.posture_callback.get() {
            self.posture.remove_callback(callback);
        }
    }
}
