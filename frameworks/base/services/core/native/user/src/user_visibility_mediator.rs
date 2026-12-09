// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/UserVisibilityMediator.java
// Copyright (C) 2022 The Android Open Source Project

//! UserVisibilityMediator's single-display state, owned by the existing UserManagerService.
//! The phone product reaches SUSD; a dynamically enabled MUMD configuration is rejected at
//! construction rather than being misreported as a current-user-only implementation.

use std::collections::BTreeMap;

pub(crate) const FOREGROUND: i32 = 1;
pub(crate) const BACKGROUND: i32 = 2;
pub(crate) const BACKGROUND_VISIBLE: i32 = 3;
pub(crate) const SUCCESS_VISIBLE: i32 = 1;
pub(crate) const SUCCESS_INVISIBLE: i32 = 2;
pub(crate) const FAILURE: i32 = -1;
const USER_SYSTEM: i32 = 0;
const USER_NULL: i32 = -10000;
const DEFAULT_DISPLAY: i32 = 0;

/// Values protected by UserVisibilityMediator.mLock, not the registry's mUsersLock or AMS.mLock.
pub(crate) struct UserVisibilityMediator {
    current_user_id: i32,
    started_visible_profile_groups: BTreeMap<i32, i32>,
}

impl UserVisibilityMediator {
    /// Original constructor seeds system user 0 as visible before any startUser callback.
    pub(crate) fn new(visible_background_users: bool,
        visible_background_on_default_display: bool) -> Result<Self, String> {
        if visible_background_on_default_display && !visible_background_users {
            return Err("UserVisibilityMediator default-display mode requires visible background users".into());
        }
        if visible_background_users {
            return Err("UserVisibilityMediator MUMD/MUPAND owner state is not admitted for this product".into());
        }
        Ok(Self { current_user_id: USER_SYSTEM,
            started_visible_profile_groups: BTreeMap::from([(USER_SYSTEM, USER_SYSTEM)]) })
    }

    /// LocalService.isUserVisible has no public Binder caller permission gate. A profile is
    /// visible only while explicitly started visible and its parent is the current full user.
    pub(crate) fn is_user_visible(&self, user_id: i32) -> bool {
        user_id != USER_NULL && self.current_user_id != USER_NULL
            && (user_id == self.current_user_id
                || self.started_visible_profile_groups.get(&user_id)
                    == Some(&self.current_user_id))
    }

    /// Original getUserAssignedToDisplay(display, true) SUSD early return. Construction rejects
    /// visible-background-user modes, so !mVisibleBackgroundUsersEnabled selects this branch
    /// independently of the display ID. Return the actual foreground writer's current user.
    pub(crate) fn get_user_assigned_to_display(&self, _display_id: i32) -> i32 {
        self.current_user_id
    }

    /// SparseIntArray keyAt order is ascending. This snapshot is made while the mediator lock
    /// is held, before/after a writer, and dispatched to listeners only after it is released.
    pub(crate) fn visible_users(&self) -> Vec<i32> {
        self.started_visible_profile_groups.keys().copied()
            .filter(|user| self.is_user_visible(*user)).collect()
    }

    /// SUSD branch of assignUserToDisplayOnStart. Results and state commits retain the original
    /// mode/display/profile rules; no user is made visible by a read-only isUserVisible call.
    pub(crate) fn assign_on_start(&mut self, user_id: i32, unresolved_group_id: i32,
        start_mode: i32, display_id: i32) -> Result<i32, String> {
        if matches!(user_id, -1 | -2 | -3 | USER_NULL) {
            return Err(format!("IllegalArgumentException: user id cannot be generic: {user_id}"));
        }
        if !matches!(start_mode, FOREGROUND | BACKGROUND | BACKGROUND_VISIBLE) {
            return Err(format!("IllegalArgumentException: Invalid user start mode: {start_mode}"));
        }
        let group_id = if unresolved_group_id == USER_NULL {
            user_id
        } else { unresolved_group_id };
        let is_profile = group_id != user_id;
        if start_mode == BACKGROUND && display_id != DEFAULT_DISPLAY {
            return Ok(FAILURE);
        }
        if start_mode == BACKGROUND_VISIBLE && display_id == DEFAULT_DISPLAY && !is_profile {
            return Ok(FAILURE);
        }
        if display_id != DEFAULT_DISPLAY { return Ok(FAILURE); }
        let result = if is_profile {
            match start_mode {
                FOREGROUND => FAILURE,
                BACKGROUND_VISIBLE if self.is_user_visible(group_id) => SUCCESS_VISIBLE,
                BACKGROUND_VISIBLE => FAILURE,
                BACKGROUND => SUCCESS_INVISIBLE,
                _ => unreachable!("validated user start mode"),
            }
        } else if start_mode == FOREGROUND { SUCCESS_VISIBLE }
        else { SUCCESS_INVISIBLE };
        if result == FAILURE { return Ok(result); }
        match start_mode {
            FOREGROUND => {
                self.current_user_id = user_id;
                self.started_visible_profile_groups.insert(user_id, group_id);
            }
            BACKGROUND_VISIBLE => { self.started_visible_profile_groups.insert(user_id, group_id); }
            BACKGROUND => {},
            _ => unreachable!("validated user start mode"),
        }
        Ok(result)
    }

    /// SUSD unassignUserFromDisplayOnStop deletes the same visible-user map entry. The current
    /// user field itself is not changed by stop; AMS rejects stopping its current user earlier.
    pub(crate) fn unassign_on_stop(&mut self, user_id: i32) {
        self.started_visible_profile_groups.remove(&user_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_system_and_profile_start_stop_use_one_map() {
        let mut mediator = UserVisibilityMediator::new(false, false).unwrap();
        assert_eq!(mediator.visible_users(), [0]);
        assert_eq!(mediator.assign_on_start(10, 0, BACKGROUND_VISIBLE, 0).unwrap(), SUCCESS_VISIBLE);
        assert_eq!(mediator.visible_users(), [0, 10]);
        mediator.unassign_on_stop(10);
        assert_eq!(mediator.visible_users(), [0]);
        assert_eq!(mediator.assign_on_start(11, USER_NULL, FOREGROUND, 0).unwrap(), SUCCESS_VISIBLE);
        assert_eq!(mediator.visible_users(), [11]);
        assert_eq!(mediator.get_user_assigned_to_display(0), 11);
        assert_eq!(mediator.get_user_assigned_to_display(7), 11);
    }
}
