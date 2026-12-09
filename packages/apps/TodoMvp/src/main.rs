// SPDX-FileCopyrightText: 2026 wffy@hotmail.com
// SPDX-License-Identifier: Apache-2.0

//! Native ToDo MVP component factories and Activity lifecycle.
#![deny(unsafe_op_in_unsafe_fn)]

mod repository;
mod screen;
mod storage;

mod r {
    include!(concat!(env!("OUT_DIR"), "/resource_ids.rs"));
}

use native_activity_client::{
    image::{self, ActivityComponent, FactoryRequest, FactoryResult, Lifecycle, Overrides},
    Activity,
};
use native_application_abi::ActivityCallbackArgument;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use screen::Screen;
use std::{ffi::c_void, rc::Rc};

const TASKS: &str = "com.example.android.architecture.blueprints.todoapp.tasks.TasksActivity";
const DETAIL: &str =
    "com.example.android.architecture.blueprints.todoapp.taskdetail.TaskDetailActivity";
const EDIT: &str =
    "com.example.android.architecture.blueprints.todoapp.addedittask.AddEditTaskActivity";
const STATISTICS: &str =
    "com.example.android.architecture.blueprints.todoapp.statistics.StatisticsActivity";

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

fn failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::other(message.into()))
}

struct TodoActivity<const PAGE: u32>(Rc<Screen>);

impl<const PAGE: u32> TodoActivity<PAGE> {
    fn new() -> Result<Rc<Self>> {
        Ok(Rc::new(Self(Screen::new(PAGE)?)))
    }

    fn back(&self) -> Result {
        self.0.back()
    }
}

impl<const PAGE: u32> ActivityComponent for TodoActivity<PAGE> {
    const CLASS: &'static [u16] = match PAGE {
        r::TASKS => &image::ascii_class::<{ TASKS.len() }>(TASKS),
        r::TASK_DETAIL => &image::ascii_class::<{ DETAIL.len() }>(DETAIL),
        r::EDIT_TASK => &image::ascii_class::<{ EDIT.len() }>(EDIT),
        r::STATISTICS => &image::ascii_class::<{ STATISTICS.len() }>(STATISTICS),
        _ => unreachable!(),
    };
    const OVERRIDES: Overrides<Self> = Overrides {
        on_back_pressed: Some(Self::back),
        ..Overrides::NONE
    };

    fn base(&self) -> &Activity {
        &self.0.base
    }

    fn lifecycle(&self, event: Lifecycle<'_>, _owner: &ActivityCallbackArgument) -> Result {
        match event {
            Lifecycle::Create(state) => {
                self.base().on_create(state)?;
                self.0.create(state)
            }
            Lifecycle::Resume => {
                Lifecycle::Resume.inherited(self.base())?;
                self.0.resume()
            }
            Lifecycle::Save(state) => {
                self.0.save_state(state)?;
                Lifecycle::Save(state).inherited(self.base())
            }
            Lifecycle::Destroy => {
                self.0.destroy();
                Lifecycle::Destroy.inherited(self.base())
            }
            other => other.inherited(self.base()),
        }
    }

    fn object_text(&self) -> Result<Vec<u16>> {
        let class = String::from_utf16_lossy(Self::CLASS);
        Ok(format!("{class}@{:x}", self as *const Self as usize)
            .encode_utf16()
            .collect())
    }

    fn dispatch_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        self.0.dispatch_touch(event)
    }
}

/// # Safety
/// ActivityThread supplies its live factory request and writable result slot.
// API: M:android.app.AppComponentFactory#instantiateActivity(ClassLoader,String,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_todo_mvp_instantiate_activity_v2(
    request: *const FactoryRequest,
    output: *mut FactoryResult,
) -> *mut c_void {
    unsafe {
        image::instantiate(request, output, |name, selected| {
            match name {
                name if name == TASKS.as_bytes() => {
                    selected.publish(TodoActivity::<{ r::TASKS }>::new()?)
                }
                name if name == DETAIL.as_bytes() => {
                    selected.publish(TodoActivity::<{ r::TASK_DETAIL }>::new()?)
                }
                name if name == EDIT.as_bytes() => {
                    selected.publish(TodoActivity::<{ r::EDIT_TASK }>::new()?)
                }
                name if name == STATISTICS.as_bytes() => {
                    selected.publish(TodoActivity::<{ r::STATISTICS }>::new()?)
                }
                _ => return Err(failure("Unknown ToDo MVP Activity class")),
            }
            Ok(())
        })
    }
}
