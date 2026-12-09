// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/SingleKeyGestureDetector.java
// Copyright (C) 2021 The Android Open Source Project

//! SingleKeyGestureDetector's rules and timed delivery on the original Policy Looper.

use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_input_event::InputEvent;
use native_framework::native_key_event::KeyEvent;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Weak};

use super::PhoneWindowManager;

static DEFAULT_LONG_PRESS_TIMEOUT: AtomicI64 = AtomicI64::new(0);
static DEFAULT_VERY_LONG_PRESS_TIMEOUT: AtomicI64 = AtomicI64::new(0);
const MSG_LONG_PRESS: i32 = 0;
const MSG_VERY_LONG_PRESS: i32 = 1;
const MSG_DELAYED_PRESS: i32 = 2;
const KEY_UNKNOWN: i32 = 0;
const ACTION_DOWN: i32 = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SingleKeyAction { Power, Back, StemPrimary }

#[derive(Clone)]
pub(super) struct SingleKeyRule {
    pub key_code: i32,
    pub action: SingleKeyAction,
    pub owner: Weak<PhoneWindowManager>,
}

#[derive(Clone, Copy)]
pub(super) struct RuleTiming {
    pub long_press: Option<i64>,
    pub very_long_press: Option<i64>,
    pub max_presses: i32,
}

#[derive(Clone, Copy)]
pub(super) enum Gesture { Press(i32), LongPress, VeryLongPress }

struct KeyMessage {
    rule: SingleKeyRule,
    gesture: Gesture,
    down_time: i64,
    began_from_non_interactive: bool,
}

struct KeyHandler;
impl TypedEventDispatcher<KeyMessage> for KeyHandler {
    fn dispatch(&self, message: KeyMessage) {
        self.try_dispatch(message).expect("SingleKeyGestureDetector KeyHandler failed");
    }

    fn try_dispatch(&self, message: KeyMessage) -> Result<(), CallbackFailure> {
        if let Some(owner) = message.rule.owner.upgrade() {
            owner.run_single_key_gesture(message.rule.action, message.gesture,
                message.down_time, message.began_from_non_interactive)?;
        }
        Ok(())
    }
}

pub(super) struct SingleKeyGestureDetector {
    key_press_counter: i32,
    began_from_non_interactive: bool,
    rules: Vec<SingleKeyRule>,
    active_rule: Option<usize>,
    down_key_code: i32,
    handled_by_long_press: bool,
    handler: TypedHandler<KeyMessage>,
    last_down_time: i64,
    multi_press_timeout: i64,
}

impl SingleKeyGestureDetector {
    /// Java `get(context)` allocates the detector's distinct synchronous KeyHandler before
    /// assigning the two process-static resource timeouts, in order.
    pub fn new(handler: Handler, multi_press_timeout: i64) -> Self {
        Self {
            key_press_counter: 0, began_from_non_interactive: false,
            rules: Vec::new(), active_rule: None, down_key_code: KEY_UNKNOWN,
            handled_by_long_press: false, handler: handler.typed(Arc::new(KeyHandler)),
            last_down_time: 0, multi_press_timeout,
        }
    }

    pub fn set_default_long_press_timeout(value: i32) {
        DEFAULT_LONG_PRESS_TIMEOUT.store(i64::from(value), Ordering::Relaxed);
    }

    pub fn set_default_very_long_press_timeout(value: i32) {
        DEFAULT_VERY_LONG_PRESS_TIMEOUT.store(i64::from(value), Ordering::Relaxed);
    }

    pub fn add_rule(&mut self, rule: SingleKeyRule) -> Result<(), String> {
        if self.rules.iter().any(|old| old.key_code == rule.key_code) {
            return Err(format!("Rule: {} already exists", rule.key_code));
        }
        self.rules.push(rule);
        Ok(())
    }

    pub fn default_long_press_timeout() -> i64 { DEFAULT_LONG_PRESS_TIMEOUT.load(Ordering::Relaxed) }

    pub fn default_very_long_press_timeout() -> i64 { DEFAULT_VERY_LONG_PRESS_TIMEOUT.load(Ordering::Relaxed) }

    pub fn is_intercepting(&self, key_code: i32) -> bool {
        self.active_rule.is_some_and(|index| self.rules[index].key_code == key_code)
    }

    pub fn reset(&mut self) {
        if self.active_rule.take().is_some() {
            if self.down_key_code != KEY_UNKNOWN { self.remove_holds(); }
            if self.key_press_counter > 0 {
                self.handler.handler().remove_messages(MSG_DELAYED_PRESS);
                self.key_press_counter = 0;
            }
        }
        self.handled_by_long_press = false;
        self.down_key_code = KEY_UNKNOWN;
    }

    /// Called synchronously by Policy after other gesture owners receive the same event.
    /// The queued Handler action owns the rule's weak receiver and this gesture's input facts.
    pub fn intercept(&mut self, event: &KeyEvent, interactive: bool, policy: &PhoneWindowManager)
        -> Result<(), CallbackFailure> {
        if event.action() == ACTION_DOWN {
            if self.down_key_code == KEY_UNKNOWN || self.down_key_code != event.key_code() {
                self.began_from_non_interactive = !interactive;
            }
            self.down(event, policy)
        } else if event.is_canceled() && self.is_intercepting(event.key_code()) {
            self.reset();
            Ok(())
        } else {
            self.up(event, policy)
        }
    }

    fn down(&mut self, event: &KeyEvent, policy: &PhoneWindowManager) -> Result<(), CallbackFailure> {
        let code = event.key_code();
        if self.down_key_code == code {
            if let Some(index) = self.active_rule {
                if event.is_long_press() && !self.handled_by_long_press
                    && policy.single_key_rule_timing(self.rules[index].action)?.long_press.is_some() {
                    self.handled_by_long_press = true;
                    self.remove_holds();
                    self.schedule(index, Gesture::LongPress, 0)?;
                }
            }
            return Ok(());
        }
        if self.down_key_code != KEY_UNKNOWN || (self.active_rule.is_some() && !self.is_intercepting(code)) {
            self.reset();
        }
        self.down_key_code = code;
        if self.active_rule.is_none() {
            self.active_rule = self.rules.iter().position(|rule| rule.key_code == code);
            self.last_down_time = 0;
        }
        let Some(index) = self.active_rule else { return Ok(()); };
        let timing = policy.single_key_rule_timing(self.rules[index].action)?;
        let down_time = event.down_time_nanos() / 1_000_000;
        let interval = down_time.wrapping_sub(self.last_down_time);
        self.last_down_time = down_time;
        self.key_press_counter = if interval >= self.multi_press_timeout { 1 }
            else { self.key_press_counter.wrapping_add(1) };
        if self.key_press_counter == 1 {
            if let Some(delay) = timing.long_press { self.schedule(index, Gesture::LongPress, delay)?; }
            if let Some(delay) = timing.very_long_press { self.schedule(index, Gesture::VeryLongPress, delay)?; }
        } else {
            self.remove_holds();
            self.handler.handler().remove_messages(MSG_DELAYED_PRESS);
            if timing.max_presses > 1 && self.key_press_counter == timing.max_presses {
                self.schedule(index, Gesture::Press(self.key_press_counter), 0)?;
            }
        }
        Ok(())
    }

    fn up(&mut self, event: &KeyEvent, policy: &PhoneWindowManager) -> Result<(), CallbackFailure> {
        self.down_key_code = KEY_UNKNOWN;
        let Some(index) = self.active_rule else { return Ok(()); };
        let timing = policy.single_key_rule_timing(self.rules[index].action)?;
        if !self.handled_by_long_press {
            let elapsed = (event.event_time_nanos() / 1_000_000).wrapping_sub(self.last_down_time);
            let long_timeout = timing.long_press.unwrap_or_else(Self::default_long_press_timeout);
            if elapsed < long_timeout { self.handler.handler().remove_messages(MSG_LONG_PRESS); }
            else { self.handled_by_long_press = timing.long_press.is_some(); }
            let very_long_timeout = timing.very_long_press.unwrap_or_else(Self::default_very_long_press_timeout);
            if elapsed < very_long_timeout { self.handler.handler().remove_messages(MSG_VERY_LONG_PRESS); }
            else { self.handled_by_long_press = timing.very_long_press.is_some(); }
        }
        if self.handled_by_long_press {
            self.handled_by_long_press = false;
            self.key_press_counter = 0;
            self.active_rule = None;
        } else if self.is_intercepting(event.key_code()) {
            if timing.max_presses == 1 {
                self.schedule(index, Gesture::Press(1), 0)?;
                self.active_rule = None;
            } else if self.key_press_counter < timing.max_presses {
                self.schedule(index, Gesture::Press(self.key_press_counter), self.multi_press_timeout)?;
            }
        } else {
            self.reset();
        }
        Ok(())
    }

    fn remove_holds(&self) {
        self.handler.handler().remove_messages(MSG_LONG_PRESS);
        self.handler.handler().remove_messages(MSG_VERY_LONG_PRESS);
    }

    fn schedule(&self, index: usize, gesture: Gesture, delay: i64) -> Result<(), CallbackFailure> {
        let what = match gesture {
            Gesture::LongPress => MSG_LONG_PRESS,
            Gesture::VeryLongPress => MSG_VERY_LONG_PRESS,
            Gesture::Press(_) => MSG_DELAYED_PRESS,
        };
        let message = KeyMessage { rule: self.rules[index].clone(), gesture, down_time: self.last_down_time,
            began_from_non_interactive: self.began_from_non_interactive };
        self.handler.send_delayed(message, delay.max(0) as u64,
            MessageOptions { what, asynchronous: true, ..Default::default() }).map_err(|error| match error {
                HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            })
    }
}
