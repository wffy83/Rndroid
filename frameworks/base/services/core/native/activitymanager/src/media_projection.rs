// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS's mMediaProjectionTokenMap, not MediaProjectionManager's projection/session state.
//! The FGS custom checker reads this same map without consulting AppOps or taking the AMS lock.

use binder::SpIBinder;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// API-34 ActivityManagerInternal.MediaProjectionTokenEvent.
pub const MEDIA_PROJECTION_TOKEN_EVENT_CREATED: i32 = 0;
/// API-34 ActivityManagerInternal.MediaProjectionTokenEvent.
pub const MEDIA_PROJECTION_TOKEN_EVENT_DESTROYED: i32 = 1;

/// One AMS-owned token set, shared with its ActiveServices custom permission checker.
pub struct ActivityManagerMediaProjectionTokens {
    tokens: Mutex<BTreeMap<i32, Vec<SpIBinder>>>,
}

impl ActivityManagerMediaProjectionTokens {
    pub(crate) fn new() -> Self {
        Self { tokens: Mutex::new(BTreeMap::new()) }
    }

    /// Original ActivityManagerInternal notification. Creation is idempotent; destruction
    /// removes only this Binder identity, then removes an empty UID entry. Unknown events do
    /// nothing. Retain the full signed UID: grants never cross Android users.
    pub fn notify_media_projection_event(&self, uid: i32, token: &SpIBinder, event: i32) {
        let removed = {
            let mut map = self.tokens.lock().unwrap_or_else(|error| error.into_inner());
            match event {
                MEDIA_PROJECTION_TOKEN_EVENT_CREATED => {
                    let tokens = map.entry(uid).or_default();
                    if !tokens.contains(token) { tokens.push(token.clone()); }
                    None
                }
                MEDIA_PROJECTION_TOKEN_EVENT_DESTROYED => {
                    if let Some(tokens) = map.get_mut(&uid) {
                        let removed = tokens.iter().position(|item| item == token)
                            .map(|index| tokens.remove(index));
                        if tokens.is_empty() { map.remove(&uid); }
                        removed
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        // Releasing a native local Binder can run its destructor; no map borrow/monitor may
        // cross that destruction. Java's reference removal did not synchronously run finalizers.
        drop(removed);
    }

    /// A created token is enough; starting projection and OP_PROJECT_MEDIA are not consulted.
    pub fn is_allowed_media_projection_no_op_check(&self, uid: i32) -> bool {
        self.tokens.lock().unwrap_or_else(|error| error.into_inner())
            .get(&uid).map_or(false, |tokens| !tokens.is_empty())
    }
}
