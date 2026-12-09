// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetIdManager's per-service netId reservation authority.

use std::collections::BTreeSet;
use std::sync::Mutex;

const MIN_NET_ID: i32 = 100;
// ConnectivityManager.getIpSecNetIdRange().getLower() - 1, API 34.
const MAX_NET_ID: i32 = 0xFC00 - 1;

struct State {
    in_use: BTreeSet<i32>,
    last_id: i32,
}

/// The one NetIdManager created by ConnectivityService.Dependencies.makeNetIdManager.
pub struct NetIdManager(Mutex<State>);

impl Default for NetIdManager {
    fn default() -> Self {
        Self::new()
    }
}

impl NetIdManager {
    /// Initially no IDs are reserved and the first candidate is 100.
    pub fn new() -> Self {
        Self(Mutex::new(State {
            in_use: BTreeSet::new(),
            last_id: MIN_NET_ID - 1,
        }))
    }

    /// Reserves the next available ID with the original wraparound order.
    pub fn reserve_net_id(&self) -> Result<i32, String> {
        let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let mut candidate = state.last_id;
        for _ in MIN_NET_ID..=MAX_NET_ID {
            candidate = if candidate < MAX_NET_ID {
                candidate + 1
            } else {
                MIN_NET_ID
            };
            if !state.in_use.contains(&candidate) {
                state.last_id = candidate;
                state.in_use.insert(candidate);
                return Ok(candidate);
            }
        }
        Err("No free netIds".to_owned())
    }

    /// Releases the selected ID; releasing an absent ID is the original no-op.
    pub fn release_net_id(&self, id: i32) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .in_use
            .remove(&id);
    }
}
