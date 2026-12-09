// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NextAlarmControllerImpl tracks AlarmManager's current foreground user's alarm.
use crate::{
    broadcast_dispatcher::BroadcastDispatcher,
    concurrency::executor_impl::ExecutorImpl,
    dump_manager::{DumpManager, Dumpable},
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback as UserCallback, UserTrackerImpl}},
};
use native_context_sdk::{AlarmManager, Context, Error};
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    sync::{Arc, Weak},
};

const NAME: &str = "NextAlarmController";
const ACTION: &str = "android.app.action.NEXT_ALARM_CLOCK_CHANGED";

pub(crate) trait Callback: Send + Sync {
    fn on_next_alarm_changed(&self, trigger_time: Option<i64>) -> Result<(), CallbackFailure>;
}

struct Fields {
    next_alarm: Option<i64>,
    callbacks: Vec<Arc<dyn Callback>>,
}

pub(crate) struct NextAlarmController {
    alarms: AlarmManager,
    users: Arc<UserTrackerImpl>,
    user_changed: Arc<dyn UserCallback>,
    fields: ReentrantMutex<RefCell<Fields>>,
}

struct UserChanged(Weak<NextAlarmController>);

impl UserCallback for UserChanged {
    fn on_user_changed(&self, _new_user: i32, _context: &Context) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.0.upgrade() {
            controller.update_next_alarm()?;
        }
        Ok(())
    }
}

impl NextAlarmController {
    pub(crate) fn new(
        main: Arc<ExecutorImpl>, alarms: AlarmManager, broadcasts: &Arc<BroadcastDispatcher>,
        dumps: &DumpManager, users: Arc<UserTrackerImpl>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let controller = Arc::new_cyclic(|same| Self {
            alarms,
            users,
            user_changed: Arc::new(UserChanged(same.clone())),
            fields: ReentrantMutex::new(RefCell::new(Fields {
                next_alarm: None,
                callbacks: Vec::new(),
            })),
        });
        dumps.register_dumpable(NAME, controller.clone())?;
        let current = Arc::downgrade(&controller);
        let receiver = match broadcasts.register(&[ACTION], true, main.clone(), Arc::new(move |intent| {
            if intent.action.as_deref() == Some(ACTION) {
                if let Some(controller) = current.upgrade() {
                    controller.update_next_alarm()?;
                }
            }
            Ok(())
        })) {
            Ok(receiver) => receiver,
            Err(original) => {
                dumps.unregister_dumpable(NAME);
                return Err(original);
            }
        };
        controller.users.add_callback(&controller.user_changed, main);
        if let Err(original) = controller.update_next_alarm() {
            controller.users.remove_callback(&controller.user_changed);
            dumps.unregister_dumpable(NAME);
            if let Err(cleanup) = broadcasts.unregister(receiver) {
                native_log_output::warning_record(native_log_output::MAIN, NAME,
                    &format!("Failed to retire alarm broadcast receiver: {cleanup}"));
            }
            return Err(original);
        }
        Ok(controller)
    }

    /// Registration on SystemUI MAIN replays the same current alarm immediately.
    pub(crate) fn add_callback(&self, callback: Arc<dyn Callback>) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock();
        let current = {
            let mut fields = fields.borrow_mut();
            fields.callbacks.push(callback.clone());
            fields.next_alarm
        };
        callback.on_next_alarm_changed(current)
    }

    pub(crate) fn remove_callback(&self, callback: &Arc<dyn Callback>) {
        let fields = self.fields.lock();
        let mut fields = fields.borrow_mut();
        if let Some(index) = fields.callbacks.iter().position(|value| Arc::ptr_eq(value, callback)) {
            let retired = fields.callbacks.remove(index);
            drop(fields);
            drop(retired);
        }
    }

    fn update_next_alarm(&self) -> Result<(), CallbackFailure> {
        let user = self.users.user_id()?;
        let trigger = self.alarms.next_alarm_clock_time(user).map_err(Error::into_callback_failure)?;
        let fields = self.fields.lock();
        let count = {
            let mut fields = fields.borrow_mut();
            fields.next_alarm = trigger;
            fields.callbacks.len()
        };
        // Original receiver captures the length and gets the current element
        // and alarm just before each callback. A callback may reenter.
        for index in 0..count {
            let (callback, current) = {
                let state = fields.borrow();
                let callback = state.callbacks.get(index).cloned().ok_or_else(|| {
                    let message: Vec<_> = format!("Index: {index}, Size: {}", state.callbacks.len())
                        .encode_utf16().collect();
                    native_throwable_sdk::index_out_of_bounds_message(Some(&message))
                })?;
                (callback, state.next_alarm)
            };
            callback.on_next_alarm_changed(current)?;
        }
        Ok(())
    }
}

impl Dumpable for NextAlarmController {}
