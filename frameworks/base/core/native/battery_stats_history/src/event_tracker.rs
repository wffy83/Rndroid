// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.os.BatteryStats.HistoryEventTracker. Each BatteryStatsImpl owns one instance;
//! this Framework implementation is not a second event log or an authority for UID mapping.
use super::{Error, Result};
use std::collections::{BTreeMap, HashMap};

const EVENT_COUNT: usize = 0x0016;
const START: i32 = 0x8000;
const FINISH: i32 = 0x4000;
const TYPE_MASK: i32 = !(START | FINISH);

pub type ActiveEventNames = HashMap<Vec<u16>, BTreeMap<i32, i32>>;

#[derive(Default)]
pub struct HistoryEventTracker {
    active: [Option<ActiveEventNames>; EVENT_COUNT],
}

impl HistoryEventTracker {
    pub fn update_state(
        &mut self,
        code: i32,
        name: &[u16],
        uid: i32,
        pool_index: i32,
    ) -> Result<bool> {
        // START takes precedence even if both flag bits are present. An unflagged event does
        // not index the array at all; do not reject arbitrary unflagged codes here.
        if code & START != 0 {
            let active = self
                .slot(code & TYPE_MASK)?
                .get_or_insert_with(HashMap::new);
            let uids = active.entry(name.to_vec()).or_default();
            if uids.contains_key(&uid) {
                return Ok(false);
            }
            uids.insert(uid, pool_index);
        } else if code & FINISH != 0 {
            let Some(active) = self.slot(code & TYPE_MASK)?.as_mut() else { return Ok(false); };
            let Some(uids) = active.get_mut(name) else { return Ok(false); };
            if uids.remove(&uid).is_none() {
                return Ok(false);
            }
            if uids.is_empty() {
                active.remove(name);
            }
            // Keep the now-empty name map, as AOSP does, until removeEvents clears the slot.
        }
        Ok(true)
    }

    pub fn remove_events(&mut self, code: i32) -> Result<()> {
        *self.slot(code & TYPE_MASK)? = None;
        Ok(())
    }

    pub fn state_for_event(&self, code: i32) -> Result<Option<&ActiveEventNames>> {
        // Unlike removeEvents, getStateForEvent uses its argument directly.
        self.active
            .get(code as usize)
            .map(Option::as_ref)
            .ok_or(Error::EventTypeOutOfBounds(code))
    }

    fn slot(&mut self, index: i32) -> Result<&mut Option<ActiveEventNames>> {
        self.active
            .get_mut(index as usize)
            .ok_or(Error::EventTypeOutOfBounds(index))
    }
}
