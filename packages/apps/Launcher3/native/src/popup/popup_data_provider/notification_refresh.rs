// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PopupDataProvider.onNotificationFullRefresh on the reached empty
//! Collections list. The old dots remain owned through the refresh callbacks.
use super::*;
impl PopupDataProvider {
    /// The selected static listener path delivers a genuine immutable empty
    /// list value. None is the original null-list early return, not empty.
    /// Positive service notifications retain their unpaired extraction boundary.
    pub fn on_notification_full_refresh(&self, active: Option<&[Reference]>) -> Result<(), CallbackFailure> {
        let Some(active) = active else { return Ok(()); };
        // No callback runs between the original snapshot and clear. Move the
        // same dot allocations into the change set, releasing the field borrow first.
        let updated = std::mem::take(&mut *self.package_user_to_dot_infos.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        if let Some(_notification) = active.first() {
            // Original copy/clear precedes the first StatusBarNotification
            // getter. Do not turn a connected service result into empty data.
            return Err(crate::boundary("positive NLS StatusBarNotification extraction is not paired by cold static refresh"));
        }
        if !updated.is_empty() {
            self.notification_dots_change_listener.on_dots_updated(&|fields| {
                Ok(updated.contains_key(&KeyFields::from(fields)))
            })?;
            // Original default PopupDataChangeListener.INSTANCE dots callback
            // has an actual empty body, not a fabricated alternate listener.
        }
        self.trim_notifications_initial(&updated);
        Ok(())
    }
    fn trim_notifications_initial(&self, _updated: &HashMap<KeyFields, Arc<DotInfo>>) {
        // Original mChangeListener is PopupDataChangeListener.INSTANCE here;
        // its trimNotifications(Map) default is empty even on an empty map.
        // Installing another listener is not selected by this cold consumer.
    }
}
