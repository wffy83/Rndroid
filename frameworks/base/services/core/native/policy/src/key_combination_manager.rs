// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The retained PhoneWindowManager key-combination rules, in registration order.
//!
//! Policy.init only constructs and registers these rules. Input interception, the 150 ms
//! combination window, and rule callbacks are later consumers and must not be acknowledged
//! until their original Policy event path is connected.

use native_framework::native_handler_runtime::Handler;
use std::sync::{Mutex, Weak};

use super::PhoneWindowManager;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CombinationAction {
    Screenshot,
    Accessibility,
    PowerVolumeUp,
    TvAccessibility,
    TvBugreport,
}

#[allow(dead_code)]
pub(super) struct TwoKeysCombinationRule {
    pub key_code_1: i32,
    pub key_code_2: i32,
    pub action: CombinationAction,
    pub owner: Weak<PhoneWindowManager>,
}

#[allow(dead_code)]
struct CombinationState {
    down_times: Vec<(i32, i64)>,
    active_rules: Vec<usize>,
    triggered_rule: Option<usize>,
}

#[allow(dead_code)]
pub(super) struct KeyCombinationManager {
    handler: Handler,
    rules: Mutex<Vec<TwoKeysCombinationRule>>,
    state: Mutex<CombinationState>,
}

impl KeyCombinationManager {
    pub fn new(handler: Handler) -> Self {
        Self {
            handler,
            rules: Mutex::new(Vec::new()),
            state: Mutex::new(CombinationState {
                down_times: Vec::with_capacity(2), active_rules: Vec::new(),
                triggered_rule: None,
            }),
        }
    }

    /// AOSP equality is unordered key-code equality; duplicate registration throws before
    /// appending, leaving the earlier rules and manager field intact.
    pub fn add_rule(&self, rule: TwoKeysCombinationRule) -> Result<(), String> {
        let mut rules = self.rules.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if rules.iter().any(|old| (old.key_code_1 == rule.key_code_1
                && old.key_code_2 == rule.key_code_2)
            || (old.key_code_1 == rule.key_code_2 && old.key_code_2 == rule.key_code_1)) {
            return Err(format!("Rule: {} + {} already exists",
                rule.key_code_1, rule.key_code_2));
        }
        rules.push(rule);
        Ok(())
    }
}
