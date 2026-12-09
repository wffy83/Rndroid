// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's original process-scoped task and split-stage listener.
use crate::systemui::shared::system::task_stack_change_listeners::{
    self, Listener, MainDispatch, TaskStackChangeListener,
};
use binder::{binder_impl::BorrowedParcel, BinderFeatures, SpIBinder, StatusCode, WpIBinder};
use native_application_client::InwardApplicationContext;
use native_binder_constructor_sdk::{new_attached_rooted, BinderImplementation, TransactionMetadata};
use native_handler_runtime::CallbackFailure;
use native_shell_split_screen_wire::{self as wire, StageEvent};
use native_task_organizer_sdk::TaskInfo;
use std::{collections::VecDeque, sync::{Arc, Mutex, PoisonError, Weak}};

const DEFAULT_DISPLAY: i32 = 0;
const INVALID_TASK: i32 = -1;
const HISTORY_SIZE: usize = 5;
const METHODS: [TransactionMetadata; 2] = [
    TransactionMetadata {
        code: wire::POSITION_CHANGED,
        method_name: "onStagePositionChanged",
        trace_name: "AIDL::java::ISplitScreenListener::onStagePositionChanged::server",
    },
    TransactionMetadata {
        code: wire::TASK_CHANGED,
        method_name: "onTaskStageChanged",
        trace_name: "AIDL::java::ISplitScreenListener::onTaskStageChanged::server",
    },
];

struct Stage {
    position: i32,
    task_id: i32,
}

impl Default for Stage {
    fn default() -> Self {
        Self { position: -1, task_id: INVALID_TASK }
    }
}

#[derive(Default)]
struct State {
    ordered_tasks: VecDeque<TaskInfo>,
    main: Stage,
    side: Stage,
}

pub(crate) struct TopTaskTracker {
    context: InwardApplicationContext,
    state: Mutex<State>,
    binder: Mutex<Option<WpIBinder>>,
    same: Weak<Self>,
}

impl TopTaskTracker {
    pub(crate) fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let tracker = Arc::new_cyclic(|same| Self {
            context,
            state: Mutex::new(State::default()),
            binder: Mutex::new(None),
            same: same.clone(),
        });
        let listener = Listener::new(tracker.clone(), Arc::as_ptr(&tracker) as usize);
        // MAIN initialization retains the current Launcher image and the tracker callback.
        task_stack_change_listeners::get_instance()?.register_listener(Some(&listener))?;
        crate::image::class_fields()?.system_ui_proxy(&tracker.context)?
            .register_split_screen_listener(Some(&tracker))?;
        Ok(tracker)
    }

    pub(super) fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        let mut binder = self.binder.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(peer) = binder.as_ref().and_then(WpIBinder::promote) {
            return Ok(peer);
        }
        let source = self.context.rooted()?.application_reference();
        let callback = SplitListener(self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        let mut peer = new_attached_rooted(callback, BinderFeatures::default(), &source,
            wire::LISTENER_DESCRIPTOR, "com.android.quickstep.TopTaskTracker", &METHODS)?;
        *binder = Some(peer.downgrade());
        Ok(peer)
    }

    fn on_stage_event(&self, event: StageEvent) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            StageEvent::Position { stage, position } => state.stage_mut(stage).position = position,
            StageEvent::Task { task_id, stage, visible } => {
                if visible && stage != wire::STAGE_UNDEFINED {
                    state.stage_mut(stage).task_id = task_id;
                } else if state.main.task_id == task_id {
                    state.main.task_id = INVALID_TASK;
                } else if state.side.task_id == task_id {
                    state.side.task_id = INVALID_TASK;
                }
            }
        }
    }
}

impl State {
    fn stage_mut(&mut self, stage: i32) -> &mut Stage {
        if stage == wire::STAGE_MAIN { &mut self.main } else { &mut self.side }
    }

    fn task_moved_to_front(&mut self, info: &TaskInfo) {
        let current = info.task_id();
        self.ordered_tasks.retain(|task| task.task_id() != current);
        self.ordered_tasks.push_front(info.clone());

        if info.display_id() != DEFAULT_DISPLAY {
            if let Some(index) = self.ordered_tasks.iter().position(|task| task.display_id() == DEFAULT_DISPLAY) {
                let home_display_task = self.ordered_tasks.remove(index).expect("selected Home display task");
                self.ordered_tasks.push_front(home_display_task);
            }
        }

        if self.ordered_tasks.len() >= HISTORY_SIZE {
            let victim = self.ordered_tasks.iter().rposition(|task| {
                let id = task.task_id();
                id != current && id != self.main.task_id && id != self.side.task_id
            });
            if let Some(index) = victim {
                self.ordered_tasks.remove(index);
            }
        }
    }
}

struct SplitListener(Arc<TopTaskTracker>);

impl BinderImplementation for SplitListener {
    fn on_transact(&self, code: u32, input: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        let Some(event) = StageEvent::read(code, input)? else {
            return Ok(Err(StatusCode::UNKNOWN_TRANSACTION));
        };
        self.0.on_stage_event(event);
        Ok(Ok(()))
    }
}

impl TaskStackChangeListener for TopTaskTracker {
    fn on_task_removed(&self, _main: &MainDispatch, id: i32) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
            .ordered_tasks.retain(|task| task.task_id() != id);
        Ok(())
    }

    fn on_task_moved_to_front_info(&self, _main: &MainDispatch, info: Option<&TaskInfo>) -> Result<(), CallbackFailure> {
        let task = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.state.lock().unwrap_or_else(PoisonError::into_inner).task_moved_to_front(task);
        Ok(())
    }
}
