// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityContext defaults over BaseActivity.mDPChangeListeners.
//! Launcher's separate overlay override remains in its lifecycle owner.
use super::Launcher;
use crate::views::activity_context::DeviceProfileListener;
use native_handler_runtime::CallbackFailure;
impl Launcher{
    pub(crate) fn add_on_device_profile_change_listener(
        &self, listener: &DeviceProfileListener,
    ) -> Result<(), CallbackFailure> {
        self.device_profile_change_listeners.add(listener)
    }

    pub(crate) fn remove_on_device_profile_change_listener(
        &self, listener: &DeviceProfileListener,
    ) -> Result<(), CallbackFailure> {
        self.device_profile_change_listeners.remove(listener);
        Ok(())
    }
}
