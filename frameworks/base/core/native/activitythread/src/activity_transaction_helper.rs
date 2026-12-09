// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TransactionExecutorHelper lifecycle sequence, not a second lifecycle authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::activity_client_record::{PRE_ON_CREATE, ON_CREATE, ON_START, ON_RESUME,
    ON_PAUSE, ON_STOP, ON_DESTROY, ON_RESTART};
use super::activity_client_record::ActivityClientRecord;
use native_handler_runtime::CallbackFailure;
use std::cell::RefCell;

pub(super) const UNDEFINED: i32 = -1;

pub(super) struct TransactionExecutorHelper {
    // The original reusable IntArray(6). Readers take one element at a time; a data borrow
    // must not span an APP callback, and a reentrant helper call changes this same sequence.
    lifecycle_sequence: RefCell<Vec<i32>>,
}

impl TransactionExecutorHelper {
    pub(super) fn new() -> Self {
        Self { lifecycle_sequence: RefCell::new(Vec::with_capacity(6)) }
    }

    pub(super) fn get_lifecycle_path(&self, start: i32, finish: i32, exclude_last: bool)
        -> Result<(), CallbackFailure> {
        if start == UNDEFINED || finish == UNDEFINED {
            return Err(illegal_argument("Can't resolve lifecycle path for undefined state"));
        }
        if start == ON_RESTART || finish == ON_RESTART {
            return Err(illegal_argument("Can't start or finish in intermittent RESTART state"));
        }
        if finish == PRE_ON_CREATE && start != finish {
            return Err(illegal_argument("Can only start in pre-onCreate state"));
        }
        // Invalid input returns before the original clear, retaining the previous path.
        let mut path = self.lifecycle_sequence.borrow_mut();
        path.clear();
        if finish >= start {
            if start == ON_START && finish == ON_STOP { path.push(ON_STOP); }
            else { path.extend((start + 1)..=finish); }
        } else if start == ON_PAUSE && finish == ON_RESUME {
            path.push(ON_RESUME);
        } else if start <= ON_STOP && finish >= ON_START {
            path.extend((start + 1)..=ON_STOP);
            path.push(ON_RESTART);
            path.extend(ON_START..=finish);
        } else {
            path.extend((start + 1)..=ON_DESTROY);
            path.extend(ON_CREATE..=finish);
        }
        if exclude_last && !path.is_empty() { path.pop(); }
        Ok(())
    }

    pub(super) fn lifecycle_sequence_size(&self) -> usize { self.lifecycle_sequence.borrow().len() }
    pub(super) fn lifecycle_sequence_state(&self, index: usize) -> i32 {
        self.lifecycle_sequence.borrow()[index]
    }

    pub(super) fn get_closest_pre_execution_state(&self,
        record: Option<&ActivityClientRecord>, post_execution_state: i32)
        -> Result<i32, CallbackFailure> {
        match post_execution_state {
            UNDEFINED => Ok(UNDEFINED),
            ON_RESUME => self.get_closest_of_states(record, Some(&[ON_START, ON_PAUSE])),
            _ => {
                let message: Vec<u16> = format!("Pre-execution states for state: {} is not supported.",
                    post_execution_state).to_utf16_vec();
                Err(native_throwable_sdk::unsupported_operation_message(Some(&message)))
            }
        }
    }

    pub(super) fn get_closest_of_states(&self, record: Option<&ActivityClientRecord>,
        final_states: Option<&[i32]>) -> Result<i32, CallbackFailure> {
        let Some(final_states) = final_states.filter(|states| !states.is_empty()) else {
            return Ok(UNDEFINED);
        };
        let Some(record) = record else {
            crate::native_log_output::warning(crate::native_log_output::MAIN,
                "TransactionExecutorHelper", "ActivityClientRecord was null");
            return Ok(UNDEFINED);
        };
        let current_state = record.lifecycle_state();
        let mut closest_state = UNDEFINED;
        let mut shortest_path = i32::MAX;
        for &state in final_states {
            self.get_lifecycle_path(current_state, state, false)?;
            // The helper's one reusable sequence remains the path from this iteration;
            // it is not restored to the selected candidate after comparing the lengths.
            let path_length = {
                let path = self.lifecycle_sequence.borrow();
                (path.len() as i32).wrapping_add(if path.contains(&ON_DESTROY) { 10 } else { 0 })
            };
            if shortest_path > path_length {
                shortest_path = path_length;
                closest_state = state;
            }
        }
        Ok(closest_state)
    }
}

fn illegal_argument(message: &str) -> CallbackFailure {
    let message: Vec<u16> = message.to_utf16_vec();
    native_throwable_sdk::illegal_argument_message(Some(&message))
}
