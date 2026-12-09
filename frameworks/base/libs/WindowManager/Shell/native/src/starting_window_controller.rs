// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/startingsurface/StartingWindowController.java
// Copyright (C) 2020 The Android Open Source Project

//! Original StartingWindowController registration and StartingSurface owner.
use crate::{
    handler_executor::{HandlerExecutor, Runnable},
    shell_controller::{ExternalInterfaceBinder, ShellController},
    shell_init::ShellInit,
    shell_task_organizer::{ShellTaskOrganizer, StartingWindows},
    single_instance_remote_listener::SingleInstanceRemoteListener,
    starting_surface_drawer::StartingSurfaceDrawer,
    starting_window_type_algorithm::{types, StartingWindowTypeAlgorithm},
    transaction_pool::TransactionPool,
};
use native_task_organizer_sdk::{StartingWindowInfo, StartingWindowRemovalInfo};
use binder::{binder_impl::BorrowedParcel, BinderFeatures, SpIBinder, StatusCode, WpIBinder};
use native_application_abi::{SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_binder_constructor_sdk::{new_attached_rooted, BinderImplementation, TransactionMetadata};
use native_binder_failure_sdk::{enforce_no_data_avail, status_to_callback_failure};
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use native_iconloader_base_sysui::IconProvider;
use native_wm_shell_starting_window_listener as wire;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

const SET_LISTENER: &str = "setStartingWindowListener";
const METHODS: [TransactionMetadata; 1] = [TransactionMetadata {
    code: wire::SET_LISTENER,
    method_name: SET_LISTENER,
    trace_name: "AIDL::java::IStartingWindow::setStartingWindowListener::server",
}];

struct StartingSurfaceImpl {
    _controller: Weak<StartingWindowController>,
}

/// Same final implementation held only by the APP-local constructor graph.
/// It has no foreign/API conversion or operations; real escaping callers use
/// as_starting_surface and its same strong controller instead.
pub struct StartingSurfaceResident {
    _implementation: Arc<StartingSurfaceImpl>,
    _controller: Arc<StartingWindowController>,
}
/// Original final StartingSurfaceImpl outward view, retaining this same enclosing
/// controller while its resident backedge stays weak.
pub struct StartingSurface {
    implementation: Arc<StartingSurfaceImpl>,
    _controller: Arc<StartingWindowController>,
}
impl StartingSurface {
    /// Same implementation identity across repeated escaping getters.
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.implementation) as usize
    }
}
/// Original controller field set and same initialization callback. Registered
/// organizer/supplier callbacks hold it; their inverse resident edges are weak.
pub struct StartingWindowController {
    implementation: Arc<StartingSurfaceImpl>,
    outward: Mutex<Weak<StartingSurface>>,
    context: InwardApplicationContext,
    shell_controller: Weak<ShellController>,
    organizer: Weak<ShellTaskOrganizer>,
    drawer: OnceCell<Arc<StartingSurfaceDrawer>>,
    algorithm: OnceCell<Arc<dyn StartingWindowTypeAlgorithm>>,
    executor: OnceCell<Arc<HandlerExecutor>>,
    task_launching_callback: Mutex<Option<Arc<SingleInstanceRemoteListener>>>,
    task_background_colors: Mutex<Vec<(i32, i32)>>,
    same: Weak<Self>,
}
impl StartingWindowController {
    /// Internal same-mImpl binding for the enclosing WM/SysUI component only.
    /// No parallel controller/state or strong Application backedge is created.
    pub(crate) fn as_resident(self: &Arc<Self>) -> Arc<StartingSurfaceResident> {
        Arc::new(StartingSurfaceResident {
            _implementation: self.implementation.clone(),
            _controller: self.clone(),
        })
    }
    /// Original eight business constructor inputs plus the existing Native
    /// code/source lease; drawer precedes final algorithm/executor assignment.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        context: InwardApplicationContext,
        shell_init: &Arc<ShellInit>,
        shell_controller: &Arc<ShellController>,
        organizer: &Arc<ShellTaskOrganizer>,
        splash_executor: Arc<HandlerExecutor>,
        algorithm: Arc<dyn StartingWindowTypeAlgorithm>,
        icon_provider: Arc<IconProvider>,
        pool: Arc<TransactionPool>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let controller = Arc::new_cyclic(|same| Self {
            implementation: Arc::new(StartingSurfaceImpl {
                _controller: same.clone(),
            }),
            outward: Mutex::new(Weak::new()),
            context: context.clone(),
            shell_controller: Arc::downgrade(shell_controller),
            organizer: Arc::downgrade(organizer),
            drawer: OnceCell::new(),
            algorithm: OnceCell::new(),
            executor: OnceCell::new(),
            task_launching_callback: Mutex::new(None),
            task_background_colors: Mutex::new(Vec::with_capacity(10)),
            same: same.clone(),
        });
        {
            let drawer = StartingSurfaceDrawer::new(
                context,
                splash_executor.clone(),
                icon_provider,
                pool,
                source,
            )?;
            assert!(
                controller.drawer.set(drawer).is_ok(),
                "original final drawer assignment once"
            );
            assert!(
                controller.algorithm.set(algorithm).is_ok(),
                "original final algorithm assignment once"
            );
            assert!(
                controller.executor.set(splash_executor).is_ok(),
                "original final executor assignment once"
            );
            let same = controller.clone();
            shell_init.add_init_callback(
                Runnable::new(move || same.on_init()),
                "StartingWindowController",
            )?;
        }
        Ok(controller)
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.organizer
            .upgrade()
            .ok_or_else(retired)?
            .init_starting_windows(self.clone());
        // Original supplier is retained, never called/evaluated on registration.
        let owner = self.clone();
        self.shell_controller
            .upgrade()
            .ok_or_else(retired)?
            .add_external_interface(
                "extra_shell_starting_window",
                Arc::new(move || Ok(StartingWindowExternal::new(owner.clone()))),
                "StartingWindowController",
            )
    }
    fn drawer(&self) -> &Arc<StartingSurfaceDrawer> {
        self.drawer.get().expect("original final drawer before registration")
    }
    /// Original addStartingWindow body, on the splash-screen executor.
    fn add_starting_window_on_splash(&self, info: &StartingWindowInfo) -> Result<(), CallbackFailure> {
        let algorithm = self.algorithm.get().expect("original final algorithm before registration");
        let suggestion = algorithm.suggested_window_type(info)?;
        let task = info.task_info()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if suggestion == types::WINDOWLESS {
            return Err(diagnostic("StartingSurfaceDrawer.addWindowlessStartingSurface is not paired"));
        } else if is_splash_screen_type(suggestion) {
            self.drawer().add_splash_screen_starting_window(info, suggestion)?;
        } else if suggestion == types::SNAPSHOT {
            return Err(diagnostic("StartingSurfaceDrawer.makeTaskSnapshotWindow is not paired"));
        }
        if suggestion != types::NONE && suggestion != types::WINDOWLESS {
            let task_id = task.task_id();
            let color = self.drawer().starting_window_background_color_for_task(task_id)?;
            if color != 0 {
                let mut colors = lock(&self.task_background_colors);
                match colors.iter_mut().find(|(task, _)| *task == task_id) {
                    Some(entry) => entry.1 = color,
                    None => { colors.push((task_id, color)); colors.sort_by_key(|(task, _)| *task); }
                }
            }
            if lock(&self.task_launching_callback).is_some() && is_splash_screen_type(suggestion) {
                self.notify_task_launching(task_id, suggestion, color)?;
            }
        }
        Ok(())
    }
    fn splash_executor(&self) -> &Arc<HandlerExecutor> {
        self.executor.get().expect("original final executor before registration")
    }
    fn enforce_remote_call(&self) -> Result<(), CallbackFailure> {
        let context = self.context.rooted()?;
        Context::from_borrowed(context.as_abi())
            .enforce_calling_permission("android.permission.MANAGE_ACTIVITY_TASKS", Some(SET_LISTENER))
            .map_err(Error::into_callback_failure)
    }
    fn install_listener(&self, listener: &Arc<SingleInstanceRemoteListener>) {
        let previous = lock(&self.task_launching_callback).replace(listener.clone());
        drop(previous);
    }
    fn remove_listener(&self, listener: &Arc<SingleInstanceRemoteListener>) {
        let mut installed = lock(&self.task_launching_callback);
        if installed.as_ref().is_some_and(|active| Arc::ptr_eq(active, listener)) {
            let retired = installed.take();
            drop(installed);
            drop(retired);
        }
    }
    /// Original splash draw result sent to the registered Launcher listener.
    pub fn notify_task_launching(&self, task: i32, kind: i32, color: i32) -> Result<(), CallbackFailure> {
        let listener = lock(&self.task_launching_callback).clone();
        if let Some(listener) = listener {
            listener.call(|peer| wire::on_task_launching(peer, task, kind, color))?;
        }
        Ok(())
    }
    /// Original getter returns the same final implementation, never successful None.
    pub fn as_starting_surface(self: &Arc<Self>) -> Result<Arc<StartingSurface>, CallbackFailure> {
        let mut slot = self
            .outward
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(value) = slot.upgrade() {
            return Ok(value);
        }
        let value = Arc::new(StartingSurface {
            implementation: self.implementation.clone(),
            _controller: self.clone(),
        });
        *slot = Arc::downgrade(&value);
        Ok(value)
    }
}

struct StartingWindowExternal {
    controller: Mutex<Option<Arc<StartingWindowController>>>,
    listener: Arc<SingleInstanceRemoteListener>,
    peer: Mutex<Option<WpIBinder>>,
    same: Weak<Self>,
}

struct Registration {
    _external: Arc<StartingWindowExternal>,
    _application: SharedReference,
}

impl StartingWindowExternal {
    fn new(controller: Arc<StartingWindowController>) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| {
            let enclosing = same.clone();
            let listener = SingleInstanceRemoteListener::new(controller.splash_executor().clone(), move || {
                if let Some(external) = enclosing.upgrade() {
                    if let Some(controller) = lock(&external.controller).as_ref() {
                        controller.remove_listener(&external.listener);
                    }
                }
                Ok(())
            });
            Self {
                controller: Mutex::new(Some(controller)),
                listener,
                peer: Mutex::new(None),
                same: same.clone(),
            }
        })
    }

    fn set_listener(self: &Arc<Self>, remote: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let Some(controller) = lock(&self.controller).clone() else { return Ok(()); };
        controller.enforce_remote_call()?;
        let external = self.clone();
        let application = controller.context.rooted()?.shared_application_reference();
        controller.splash_executor().execute(Runnable::new(move || {
            // Invalidation runs on Shell MAIN; the accept executes on SplashScreenThread.
            // Hold the live slot through callback installation so they cannot interleave.
            let controller = lock(&external.controller);
            let Some(controller) = controller.as_ref() else { return Ok(()); };
            if let Some(remote) = remote.as_ref() {
                if external.listener.register(Some(remote), || Ok(Arc::new(Registration {
                    _external: external.clone(),
                    _application: application.clone(),
                })))? {
                    controller.install_listener(&external.listener);
                }
            } else {
                external.listener.unregister()?;
                controller.remove_listener(&external.listener);
            }
            Ok(())
        }))
    }
}

impl ExternalInterfaceBinder for StartingWindowExternal {
    fn invalidate(&self) -> Result<(), CallbackFailure> {
        let controller = lock(&self.controller).take();
        self.listener.unregister()?;
        if let Some(controller) = controller {
            controller.remove_listener(&self.listener);
        }
        Ok(())
    }

    fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        let mut peer = lock(&self.peer);
        if let Some(active) = peer.as_ref().and_then(WpIBinder::promote) {
            return Ok(active);
        }
        let controller = lock(&self.controller).clone().ok_or_else(retired)?;
        let application = controller.context.rooted()?.application_reference();
        let receiver = self.same.upgrade().ok_or_else(retired)?;
        let mut binder = new_attached_rooted(StartingWindowBinder(receiver), BinderFeatures::default(),
            &application, wire::CONTROLLER_DESCRIPTOR,
            "com.android.wm.shell.startingsurface.StartingWindowController$IStartingWindowImpl", &METHODS)?;
        *peer = Some(binder.downgrade());
        Ok(binder)
    }
}

struct StartingWindowBinder(Arc<StartingWindowExternal>);

impl BinderImplementation for StartingWindowBinder {
    fn on_transact(&self, code: u32, input: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        if code != wire::SET_LISTENER {
            return Ok(Err(StatusCode::UNKNOWN_TRANSACTION));
        }
        let listener = input.read::<Option<SpIBinder>>()
            .map_err(|status| status_to_callback_failure(status.into()))?;
        enforce_no_data_avail(input)?;
        self.0.set_listener(listener)?;
        Ok(Ok(()))
    }
}

fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(PoisonError::into_inner)
}
/// Original StartingWindowInfo.isSplashScreenType helper.
fn is_splash_screen_type(kind: i32) -> bool {
    matches!(kind, types::SPLASH_SCREEN | types::SOLID_COLOR_SPLASH_SCREEN | types::LEGACY_SPLASH_SCREEN)
}
const TASK_BG_COLOR_RETAIN_TIME_MS: i64 = 5000;
impl StartingWindows for StartingWindowController {
    fn add_starting_window(&self, info: StartingWindowInfo) -> Result<(), CallbackFailure> {
        let same = self.same.upgrade().ok_or_else(retired)?;
        self.splash_executor().execute(Runnable::new(move || same.add_starting_window_on_splash(&info)))
    }
    fn remove_starting_window(&self, info: StartingWindowRemovalInfo) -> Result<(), CallbackFailure> {
        let same = self.same.upgrade().ok_or_else(retired)?;
        let removal = info.clone();
        self.splash_executor().execute(Runnable::new(move || same.drawer().remove_starting_window(&removal)))?;
        let fields = info.fields()?;
        if !fields.windowless_surface {
            let same = self.same.upgrade().ok_or_else(retired)?;
            let task_id = fields.task_id;
            self.splash_executor().execute_delayed(Runnable::new(move || {
                lock(&same.task_background_colors).retain(|(task, _)| *task != task_id);
                Ok(())
            }), TASK_BG_COLOR_RETAIN_TIME_MS)?;
        }
        Ok(())
    }
    fn clear_all_windows(&self) -> Result<(), CallbackFailure> {
        let same = self.same.upgrade().ok_or_else(retired)?;
        self.executor.get().expect("original final executor before registration")
            .execute(Runnable::new(move || same.drawer().clear_all_windows()))
    }
}
fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}"),
    ))
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: StartingWindowController original graph/source was retired",
    ))
}
