// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AnimatedStateListDrawable's shared transition table and its active vector transition.
use super::*;
use std::collections::BTreeMap;

/// The selected transition child. Rooted by the original AnimatedStateListDrawable
/// through its transition, with a weak callback back to the selector.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
#[derive(Clone)]
pub(crate) struct ActiveVectorTransition {
    pub child: Arc<Mutex<DrawableInstance>>,
    pub to: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AnimatedState {
    pub theme_attrs: Option<Arc<[u32]>>,
    pub transitions: Arc<Mutex<BTreeMap<i64, i64>>>,
    pub state_ids: Arc<Mutex<BTreeMap<usize, i32>>>,
}

impl AnimatedState {
    pub(crate) fn mutate(&mut self) {
        // This override does not call StateListState.mutate: state-set/theme rows stay shared.
        let transitions = self.transitions.lock().unwrap().clone();
        let state_ids = self.state_ids.lock().unwrap().clone();
        self.transitions = Arc::new(Mutex::new(transitions));
        self.state_ids = Arc::new(Mutex::new(state_ids));
    }

    fn key(from: i32, to: i32) -> i64 {
        // Java's toId is sign-extended before OR, not converted to an unsigned low word.
        (i64::from(from) << 32) | i64::from(to)
    }

    pub(crate) fn add_transition(&self, from: i32, to: i32, index: usize, reversible: bool) {
        let reversible_bit = if reversible { 0x2_0000_0000_i64 } else { 0 };
        let mut transitions = self.transitions.lock().unwrap();
        transitions.insert(Self::key(from, to), index as i64 | reversible_bit);
        if reversible {
            transitions.insert(
                Self::key(to, from),
                index as i64 | reversible_bit | 0x1_0000_0000,
            );
        }
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn transition(&self, from: Option<usize>, to: usize) -> Option<(usize, bool)> {
        let ids = self.state_ids.lock().unwrap();
        let from = from.and_then(|i| ids.get(&i)).copied().unwrap_or(0);
        let to = ids.get(&to).copied().unwrap_or(0);
        drop(ids);
        if from == 0 || to == 0 { return None; }
        let value = self.transitions.lock().unwrap().get(&Self::key(from, to)).copied()?;
        Some((value as u32 as usize, value & 0x1_0000_0000 != 0))
    }
}
