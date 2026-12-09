// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/compatui/CompatUIController.java
// Copyright (C) 2021 The Android Open Source Project

//! Original CompatUIController constructor, registrations and current removal notifications.
use crate::{
    compat_ui_configuration::CompatUIConfiguration,
    compat_ui_shell_command_handler::CompatUIShellCommandHandler,
    display_controller::{DisplayController, OnDisplaysChangedListener},
    display_ime_controller::{DisplayImeController, ImePositionProcessor},
    display_insets_controller::{DisplayInsetsController, OnInsetsChangedListener},
    display_layout::DisplayLayout,
    dock_state_reader::DockStateReader,
    handler_executor::{HandlerExecutor, Runnable},
    shell_controller::{KeyguardChangeListener, ShellController},
    shell_init::ShellInit,
    shell_task_organizer::{CompatUI, ShellTaskOrganizer, TaskListener},
    sync_transaction_queue::SyncTransactionQueue,
    transitions::Transitions,
};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_display_window_insets_sdk::ControlArray;
use native_handler_runtime::CallbackFailure;
use native_insets_state_sdk::InsetsState;
use native_task_organizer_sdk::TaskInfo;
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, Weak},
};
const TAG: &str = "CompatUIController";
/// Original unevaluated Transitions Lazy. The real WM provider supplies its SAME cached getter.
pub type TransitionsLazy = dyn Fn() -> Result<Arc<Transitions>, CallbackFailure> + Send + Sync;
// Original CompatUIWindowManagerAbstract operations. There is no layout producer
// in this constructor/removal batch: concrete UI owners must implement these before issuance.
trait Layout: Send + Sync {
    fn task_id(&self) -> i32;
    fn display_id(&self) -> i32;
    fn update_display_layout(
        &self,
        layout: Option<Arc<DisplayLayout>>,
    ) -> Result<(), CallbackFailure>;
    fn update_visibility(&self, visible: bool) -> Result<(), CallbackFailure>;
    fn release(&self) -> Result<(), CallbackFailure>;
}
struct Hints {
    _size_compat_shown: bool,
    _camera_compat_shown: bool,
}
struct Fields {
    displays_with_ime: HashSet<i32>,
    insets: BTreeMap<i32, Arc<PerDisplay>>,
    compat_layouts: BTreeMap<i32, Arc<dyn Layout>>,
    restart_layouts: BTreeMap<i32, Arc<dyn Layout>>,
    restart_requests: HashSet<i32>,
    letterbox_layout: Option<Arc<dyn Layout>>,
    reachability_layout: Option<Arc<dyn Layout>>,
    display_contexts: BTreeMap<i32, Weak<Context>>,
    callback: Option<Weak<ShellTaskOrganizer>>,
    keyguard_showing: bool,
}
/// Same original controller, retaining inward dependencies where registered callbacks point back.
pub struct CompatUIController {
    _context: InwardApplicationContext,
    shell: Weak<ShellController>,
    display: Weak<DisplayController>,
    insets: Weak<DisplayInsetsController>,
    ime: Weak<DisplayImeController>,
    _sync: Arc<SyncTransactionQueue>,
    _main_executor: Arc<HandlerExecutor>,
    _transitions_lazy: Arc<TransitionsLazy>,
    _hints: Hints,
    _dock: Arc<DockStateReader>,
    _configuration: Arc<CompatUIConfiguration>,
    command: Arc<CompatUIShellCommandHandler>,
    fields: Mutex<Fields>,
    same: Weak<Self>,
    registration: Mutex<Weak<Registration>>,
    source: SourceBinding,
}
// SAME this identity across the three escaping registration projections; resident
// controller stores only its weak facet. Application/code root releases last.
struct Registration {
    owner: Arc<CompatUIController>,
    _application: SharedReference,
}
struct PerDisplay {
    id: i32,
    state: InsetsState,
    enclosing: Weak<CompatUIController>,
    registration: Mutex<Weak<InsetsRegistration>>,
}
struct InsetsRegistration {
    inner: Arc<PerDisplay>,
    outer: Arc<CompatUIController>,
    _application: SharedReference,
}
impl CompatUIController {
    /// Original twelve graph inputs plus native source metadata, with no Lazy.get or UI creation.
    #[allow(clippy::too_many_arguments)] // Original constructor graph, not metadata moved to class state.
    pub fn new(
        context: InwardApplicationContext,
        init: &Arc<ShellInit>,
        shell: &Arc<ShellController>,
        display: &Arc<DisplayController>,
        insets: &Arc<DisplayInsetsController>,
        ime: &Arc<DisplayImeController>,
        sync: Arc<SyncTransactionQueue>,
        main_executor: Arc<HandlerExecutor>,
        transitions_lazy: Arc<TransitionsLazy>,
        dock: Arc<DockStateReader>,
        configuration: Arc<CompatUIConfiguration>,
        command: Arc<CompatUIShellCommandHandler>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same: &Weak<Self>| Self {
            _context: context,
            shell: Arc::downgrade(shell),
            display: Arc::downgrade(display),
            insets: Arc::downgrade(insets),
            ime: Arc::downgrade(ime),
            _sync: sync,
            _main_executor: main_executor,
            _transitions_lazy: transitions_lazy,
            _hints: Hints {
                _size_compat_shown: false,
                _camera_compat_shown: false,
            },
            _dock: dock,
            _configuration: configuration,
            command,
            fields: Mutex::new(Fields {
                displays_with_ime: HashSet::with_capacity(1),
                insets: BTreeMap::new(),
                compat_layouts: BTreeMap::new(),
                restart_layouts: BTreeMap::new(),
                restart_requests: HashSet::new(),
                letterbox_layout: None,
                reachability_layout: None,
                display_contexts: BTreeMap::new(),
                callback: None,
                keyguard_showing: false,
            }),
            same: same.clone(),
            registration: Mutex::new(Weak::new()),
            source,
        });
        let same = owner.clone();
        init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?;
        Ok(owner)
    }
    fn registered(self: &Arc<Self>) -> Result<Arc<Registration>, CallbackFailure> {
        let current = lock(&self.registration).upgrade();
        if let Some(same) = current {
            return Ok(same);
        }
        // No Rust guard spans the original foreign source acquire/retain/release.
        let root = self.source.rooted_shared().ok_or_else(retired)?;
        let next = Arc::new(Registration {
            owner: self.clone(),
            _application: root,
        });
        let current = {
            let mut registered = lock(&self.registration);
            let current = registered.upgrade();
            if current.is_none() { *registered = Arc::downgrade(&next); }
            current
        };
        Ok(current.unwrap_or(next))
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let same = self.registered()?;
        self.shell
            .upgrade()
            .ok_or_else(retired)?
            .add_keyguard_change_listener(same.clone());
        self.display
            .upgrade()
            .ok_or_else(retired)?
            .add_display_window_listener(same.clone())?;
        self.ime
            .upgrade()
            .ok_or_else(retired)?
            .add_position_processor(same);
        self.command.on_init()
    }
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        let outer = self.same.upgrade().ok_or_else(retired)?;
        let inner = Arc::new(PerDisplay {
            id,
            state: InsetsState::new()?,
            enclosing: self.same.clone(),
            registration: Mutex::new(Weak::new()),
        });
        let registration = Arc::new(InsetsRegistration {
            inner: inner.clone(),
            _application: self.source.rooted_shared().ok_or_else(retired)?,
            outer,
        });
        *lock(&inner.registration) = Arc::downgrade(&registration);
        self.insets
            .upgrade()
            .ok_or_else(retired)?
            .add_insets_changed_listener(id, registration);
        // Original put occurs only after register and keeps any old registration's lifetime.
        let old = lock(&self.fields).insets.insert(id, inner);
        drop(old);
        Ok(())
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        let context = lock(&self.fields).display_contexts.remove(&id);
        drop(context);
        let inner = lock(&self.fields).insets.get(&id).cloned();
        if let Some(inner) = inner {
            let registration = lock(&inner.registration).upgrade();
            if let Some(registration) = registration {
                let listener: Arc<dyn OnInsetsChangedListener> = registration;
                self.insets
                    .upgrade()
                    .ok_or_else(retired)?
                    .remove_insets_changed_listener(id, &listener);
            }
            let old = lock(&self.fields).insets.remove(&id);
            drop(old);
        }
        let mut task_ids = Vec::new();
        self.for_layouts(Some(id), |layout| {
            task_ids.push(layout.task_id());
            Ok(())
        })?;
        for task in task_ids.into_iter().rev() {
            self.remove_layouts(task)?;
        }
        Ok(())
    }
    fn update_display_layout(&self, id: i32) -> Result<(), CallbackFailure> {
        // Lookup precedes iteration even when the current original layout lists are empty.
        let layout = self
            .display
            .upgrade()
            .ok_or_else(retired)?
            .get_display_layout(id);
        self.for_layouts(Some(id), |current| {
            current.update_display_layout(layout.clone())
        })
    }
    fn show_on_display(&self, id: i32) -> bool {
        let fields = lock(&self.fields);
        !fields.keyguard_showing && !fields.displays_with_ime.contains(&id)
    }
    fn on_ime_visibility_changed(&self, id: i32, showing: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = lock(&self.fields);
            if showing {
                fields.displays_with_ime.insert(id);
            } else {
                fields.displays_with_ime.remove(&id);
            }
        }
        self.for_layouts(Some(id), |layout| {
            layout.update_visibility(self.show_on_display(id))
        })
    }
    fn on_keyguard_visibility_changed(&self, visible: bool) -> Result<(), CallbackFailure> {
        lock(&self.fields).keyguard_showing = visible;
        self.for_layouts(None, |layout| {
            layout.update_visibility(self.show_on_display(layout.display_id()))
        })
    }
    fn for_layouts(
        &self,
        display: Option<i32>,
        mut call: impl FnMut(&dyn Layout) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        // SparseArray iterations are live in ascending key order; no Rust guard
        // spans virtual callbacks, release or reentrant mutation.
        for restart in [false, true] {
            let mut index = 0;
            loop {
                let layout = {
                    let fields = lock(&self.fields);
                    let map = if restart {
                        &fields.restart_layouts
                    } else {
                        &fields.compat_layouts
                    };
                    map.values().nth(index).cloned()
                };
                let Some(layout) = layout else { break; };
                if display.map_or(true, |id| id == layout.display_id()) {
                    call(layout.as_ref())?;
                }
                index += 1;
            }
            let layout = {
                let fields = lock(&self.fields);
                if restart {
                    fields.reachability_layout.clone()
                } else {
                    fields.letterbox_layout.clone()
                }
            };
            if let Some(layout) = layout {
                if display.map_or(true, |id| id == layout.display_id()) {
                    call(layout.as_ref())?;
                }
            }
        }
        Ok(())
    }
    fn remove_layouts(&self, task: i32) -> Result<(), CallbackFailure> {
        let layout = lock(&self.fields).compat_layouts.get(&task).cloned();
        if let Some(layout) = layout {
            layout.release()?;
            let retired = lock(&self.fields).compat_layouts.remove(&task);
            drop(retired);
        }
        let layout = lock(&self.fields).letterbox_layout.clone();
        if let Some(layout) = layout.filter(|layout| layout.task_id() == task) {
            layout.release()?;
            let retired = lock(&self.fields).letterbox_layout.take();
            drop(retired);
        }
        let layout = lock(&self.fields).restart_layouts.get(&task).cloned();
        if let Some(layout) = layout {
            layout.release()?;
            let retired = lock(&self.fields).restart_layouts.remove(&task);
            drop(retired);
            lock(&self.fields).restart_requests.remove(&task);
        }
        let layout = lock(&self.fields).reachability_layout.clone();
        if let Some(layout) = layout.filter(|layout| layout.task_id() == task) {
            layout.release()?;
            let retired = lock(&self.fields).reachability_layout.take();
            drop(retired);
        }
        Ok(())
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(retired)
    }
}
impl CompatUI for CompatUIController {
    fn set_callback(&self, organizer: Weak<ShellTaskOrganizer>) {
        lock(&self.fields).callback = Some(organizer);
    }
    fn on_info_changed(
        &self,
        info: &TaskInfo,
        listener: Option<Arc<dyn TaskListener>>,
    ) -> Result<(), CallbackFailure> {
        if !info.top_activity_in_size_compat() {
            lock(&self.fields).restart_requests.remove(&info.task_id());
        }
        // TaskInfo.configuration is final nonnull in AOSP and the actual
        // Framework snapshot owner; no nullable test is invented from fields.
        if listener.is_none() {
            return self.remove_layouts(info.task_id());
        }
        // The four original layout constructors are not supplied by this
        // registration batch. A positive producer is never an empty success.
        Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "NativeBoundary: actual positive CompatUI layout constructors are not paired",
        )))
    }
}
impl OnDisplaysChangedListener for Registration {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.owner
            .on_display_added(id)
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.owner
            .on_display_removed(id)
    }
    fn on_display_configuration_changed(
        &self,
        id: i32,
        _configuration: Option<&Configuration>,
    ) -> Result<(), CallbackFailure> {
        self.owner
            .update_display_layout(id)
    }
}
impl ImePositionProcessor for Registration {
    fn on_ime_visibility_changed(&self, id: i32, showing: bool) -> Result<(), CallbackFailure> {
        self.owner
            .on_ime_visibility_changed(id, showing)
    }
}
impl KeyguardChangeListener for Registration {
    fn on_keyguard_visibility_changed(
        &self,
        visible: bool,
        _occluded: bool,
        _animating_dismiss: bool,
    ) -> Result<(), CallbackFailure> {
        self.owner
            .on_keyguard_visibility_changed(visible)
    }
}
impl OnInsetsChangedListener for InsetsRegistration {
    fn insets_changed(&self, state: Option<&InsetsState>) -> Result<(), CallbackFailure> {
        if self.inner.state.equals(state)? {
            return Ok(());
        }
        self.inner.state.set(state, false)?;
        // Keep both the actual inner identity and same enclosing object. The
        // weak resident edge must not be used as a replacement registration.
        let same = self.inner.enclosing.upgrade().ok_or_else(retired)?;
        debug_assert!(Arc::ptr_eq(&same, &self.outer));
        same.update_display_layout(self.inner.id)
    }
    fn insets_control_changed(
        &self,
        state: Option<&InsetsState>,
        _controls: Option<&ControlArray>,
    ) -> Result<(), CallbackFailure> {
        self.insets_changed(state)
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original CompatUI component/Application graph retired",
    ))
}
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
