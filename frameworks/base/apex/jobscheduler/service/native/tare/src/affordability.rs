// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! EconomyManagerInternal bills and listener identities.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnticipatedAction {
    pub action_id: i32,
    pub num_instantaneous_calls: i32,
    pub ongoing_duration_ms: i64,
}
impl AnticipatedAction {
    pub fn hash_code(&self) -> i32 {
        let duration = self.ongoing_duration_ms as u64;
        self.action_id
            .wrapping_mul(31)
            .wrapping_add(self.num_instantaneous_calls)
            .wrapping_mul(31)
            .wrapping_add((duration ^ (duration >> 32)) as i32)
    }
}

struct BillValue {
    actions: Vec<AnticipatedAction>,
    hash: i32,
}

#[derive(Clone)]
pub(crate) struct ActionBill(Arc<BillValue>);

impl ActionBill {
    pub(crate) fn new(actions: &[AnticipatedAction]) -> Self {
        let mut actions = actions.to_vec();
        // Java List.sort is stable for equal action IDs.
        actions.sort_by_key(|action| action.action_id);
        let hash = actions.iter().fold(0_i32, |hash, action| {
            hash.wrapping_mul(31).wrapping_add(action.hash_code())
        });
        Self(Arc::new(BillValue { actions, hash }))
    }

    pub(crate) fn hash_code(&self) -> i32 { self.0.hash }
    pub(crate) fn len(&self) -> usize { self.0.actions.len() }
    pub(crate) fn is_empty(&self) -> bool { self.0.actions.is_empty() }
    pub(crate) fn action(&self, index: usize) -> Option<AnticipatedAction> {
        self.0.actions.get(index).copied()
    }

    pub(crate) fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

impl PartialEq for ActionBill {
    fn eq(&self, other: &Self) -> bool {
        self.same_object(other) || self.0.actions == other.0.actions
    }
}

impl Eq for ActionBill {}

pub(crate) trait AffordabilityChangeCallback: Send + Sync {
    fn on_affordability_changed(
        &self, user: i32, package: &str, bill: &ActionBill, can_afford: bool,
    ) -> Result<(), CallbackFailure>;
}

struct ListenerValue {
    callback: Arc<dyn AffordabilityChangeCallback>,
    hash: i32,
}

#[derive(Clone)]
pub(crate) struct AffordabilityChangeListener(Arc<ListenerValue>);

impl AffordabilityChangeListener {
    pub(crate) fn new(callback: Arc<dyn AffordabilityChangeCallback>) -> Self {
        extern "C" { fn arc4random() -> u32; }
        // Each listener retains its original identity hash, including legal collisions.
        let hash = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        Self(Arc::new(ListenerValue { callback, hash }))
    }

    pub(crate) fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    pub(crate) fn hash_code(&self) -> i32 { self.0.hash }

    pub(crate) fn on_changed(
        &self, user: i32, package: &str, bill: &ActionBill, can_afford: bool,
    ) -> Result<(), CallbackFailure> {
        self.0.callback.on_affordability_changed(user, package, bill, can_afford)
    }
}
