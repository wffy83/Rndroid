// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/taskview/TaskViewFactoryController.java
// Copyright (C) 2020 The Android Open Source Project

//! Original TaskViewFactoryController/TaskViewTransitions construction and the
//! typed WMComponent getter. Creating a TaskView is a separate, unreached UI path.
use crate::{
    handler_executor::HandlerExecutor, shell_task_organizer::ShellTaskOrganizer,
    sync_transaction_queue::SyncTransactionQueue, transitions::Transitions,
};
use native_application_abi::{SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_rect_client::Rect;
use std::sync::{Arc, Mutex, Weak};

/// The original TaskView transition handler's constructor fields. No handler
/// registration occurs until addTaskView, which is outside this startup prefix.
pub struct TaskViewTransitions {
    // Keys retain the TaskViewTaskController allocation. The registered
    // transition handler is the only consumer of its requested state.
    _task_views: Mutex<Vec<(native_application_abi::SharedReference, TaskViewRequestedState)>>,
    // Original constructor-empty ArrayList; no pending TaskView transition is
    // fabricated or claimed to have been read/restored here.
    _pending: Vec<native_application_abi::LocalFieldValue>,
    _transitions: Arc<Transitions>,
    _registered: Mutex<bool>,
}
struct TaskViewRequestedState {
    _visible: bool,
    _bounds: Rect,
}

impl TaskViewTransitions {
    /// Original field initializers then the same Transitions constructor input.
    pub fn new(transitions: &Arc<Transitions>) -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            _task_views: Mutex::new(Vec::new()),
            _pending: Vec::new(),
            _transitions: transitions.clone(),
            _registered: Mutex::new(false),
        }))
    }
}

struct TaskViewFactoryImpl {
    _controller: Weak<TaskViewFactoryController>,
}

/// Same final implementation retained only inside this APP's WM/SysUI graph.
/// This graph-only view has no foreign/API conversion or public operations.
/// The actual outward getter below acquires the original Application root.
pub struct TaskViewFactoryResident {
    _implementation: Arc<TaskViewFactoryImpl>,
    _controller: Arc<TaskViewFactoryController>,
}

/// The original final TaskViewFactoryImpl, with a strong outward enclosing lease
/// and a weak resident backedge. The WM getter never creates another controller.
pub struct TaskViewFactory {
    implementation: Arc<TaskViewFactoryImpl>,
    _controller: Arc<TaskViewFactoryController>,
    // Last field: original Application/code source remains resident through
    // both implementation and controller/dependency release callbacks.
    _source: SharedReference,
}
impl TaskViewFactory {
    /// Same original implementation allocation identity across repeated getters.
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.implementation) as usize
    }
}

/// Original TaskViewFactoryController constructor fields, all belonging to this
/// same WM component. No TaskView, Surface or executor work is created here.
pub struct TaskViewFactoryController {
    _organizer: Arc<ShellTaskOrganizer>,
    _executor: Arc<HandlerExecutor>,
    _sync: Arc<SyncTransactionQueue>,
    _transitions: Arc<TaskViewTransitions>,
    implementation: Arc<TaskViewFactoryImpl>,
    outward: Mutex<Weak<TaskViewFactory>>,
    source: SourceBinding,
}
impl TaskViewFactoryController {
    /// Internal constructor binding, not an escaped APP/API object. The WM
    /// component caches this same mImpl/controller view without rooting its
    /// enclosing Application back through that Application's own component.
    pub(crate) fn as_resident(self: &Arc<Self>) -> Arc<TaskViewFactoryResident> {
        Arc::new(TaskViewFactoryResident {
            _implementation: self.implementation.clone(),
            _controller: self.clone(),
        })
    }
    /// Actual WMShellBaseModule four-argument constructor. The unused legacy
    /// three-argument/null-transition constructor is not selected by this graph.
    pub fn new(
        organizer: &Arc<ShellTaskOrganizer>,
        executor: Arc<HandlerExecutor>,
        sync: &Arc<SyncTransactionQueue>,
        transitions: &Arc<TaskViewTransitions>,
        source: SourceBinding,
    ) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            _organizer: organizer.clone(),
            _executor: executor,
            _sync: sync.clone(),
            _transitions: transitions.clone(),
            implementation: Arc::new(TaskViewFactoryImpl {
                _controller: same.clone(),
            }),
            outward: Mutex::new(Weak::new()),
            source,
        })
    }
    /// Original asTaskViewFactory maps the same final inner object. Only an
    /// escaping view retains the controller; its resident cache is not a ring.
    pub fn as_task_view_factory(self: &Arc<Self>) -> Result<Arc<TaskViewFactory>, CallbackFailure> {
        // Original escaping object/code lease, separate from resident weak
        // Application bindings. No successful absent-source factory is made.
        let source = self.source.rooted_shared().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "NativeBoundary: TaskViewFactory's original Application source was retired",
            ))
        })?;
        let mut slot = self
            .outward
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = slot.upgrade() {
            return Ok(existing);
        }
        let view = Arc::new(TaskViewFactory {
            implementation: self.implementation.clone(),
            _controller: self.clone(),
            _source: source,
        });
        *slot = Arc::downgrade(&view);
        Ok(view)
    }
}
