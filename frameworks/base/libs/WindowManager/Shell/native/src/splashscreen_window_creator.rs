// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original AbsSplashWindowCreator, SplashscreenWindowCreator, SplashWindowRecord,
//! and SplashScreenViewSupplier.
use crate::{
    handler_executor::{HandlerExecutor, Runnable},
    splashscreen_content_drawer::{framework_r, SplashscreenContentDrawer},
    starting_surface_drawer::{StartingWindowRecord, StartingWindowRecordManager},
    starting_window_type_algorithm::types,
};
use binder::SpIBinder;
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_choreographer_client::{Choreographer, RunnableCallback};
use native_context_sdk::{Context, DisplayManager};
use native_display_client::Display;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables;
use native_task_organizer_sdk::{
    ActivityInfo, StartingWindowInfo, StartingWindowRemovalInfo,
};
use native_view_client::{AttachAction, SplashContent, View, ViewCallbackSource};
use native_window_layout_params_sdk::{IntField, LayoutParams};
use native_window_manager_service_sdk::WindowManagerGlobal;
use once_cell::sync::OnceCell;
use std::{
    any::Any,
    ffi::c_void,
    sync::{Arc, Condvar, Mutex, PoisonError, Weak},
};

const TAG: &str = "ShellStartingWindow";
const PIXEL_FORMAT_OPAQUE: i32 = -1;
const PIXEL_FORMAT_TRANSLUCENT: i32 = -3;
const CALLBACK_INSETS_ANIMATION: i32 = 2;
const VIEW_GONE: i32 = 8;
const FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS: i32 = 0x8000_0000_u32 as i32;
// WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS (8) | APPEARANCE_LIGHT_NAVIGATION_BARS (16)
const APPEARANCE_LIGHT_STATUS_BARS: i32 = 1 << 3;
const APPEARANCE_LIGHT_NAVIGATION_BARS: i32 = 1 << 4;
const LIGHT_BARS_MASK: i32 = APPEARANCE_LIGHT_STATUS_BARS | APPEARANCE_LIGHT_NAVIGATION_BARS;

/// Optional SystemUI top-UI proxy callback (`StartingSurface.SysuiProxy.requestTopUi`).
pub type SysuiProxy = Arc<dyn Fn(bool, &str) -> Result<(), CallbackFailure> + Send + Sync>;

extern "C" {
    fn native_splash_screen_view_sdk_init_background_color(
        view: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
}

fn check_ffi(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

fn init_background_color(view: &View) -> Result<i32, CallbackFailure> {
    let mut color = 0;
    check_ffi(unsafe {
        native_splash_screen_view_sdk_init_background_color(view.as_reference(), &mut color)
    })?;
    Ok(color)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_runtime_exception(failure: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(failure)
        .map_or(false, |readout| readout.operations.runtime_exception)
}

fn log_warn(message: &str) {
    let _ = native_log_output::warning(native_log_output::SYSTEM, TAG, message);
}

fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}"),
    ))
}

pub(crate) struct AbsSplashWindowCreator {
    content: Arc<SplashscreenContentDrawer>,
    context: InwardApplicationContext,
    display_manager: DisplayManager,
    executor: Arc<HandlerExecutor>,
    records: Arc<StartingWindowRecordManager>,
    sysui_proxy: Mutex<Option<SysuiProxy>>,
}

impl AbsSplashWindowCreator {
    pub(crate) fn new(
        content: Arc<SplashscreenContentDrawer>,
        context: InwardApplicationContext,
        executor: Arc<HandlerExecutor>,
        display_manager: DisplayManager,
        records: Arc<StartingWindowRecordManager>,
    ) -> Self {
        Self {
            content,
            context,
            display_manager,
            executor,
            records,
            sysui_proxy: Mutex::new(None),
        }
    }

    pub(crate) fn set_sysui_proxy(&self, proxy: Option<SysuiProxy>) {
        *lock(&self.sysui_proxy) = proxy;
    }

    pub(crate) fn request_top_ui(&self, request_top_ui: bool) -> Result<(), CallbackFailure> {
        let proxy = lock(&self.sysui_proxy).clone();
        if let Some(proxy) = proxy {
            proxy(request_top_ui, TAG)?;
        }
        Ok(())
    }

    pub(crate) fn get_display(&self, display_id: i32) -> Result<Option<Display>, CallbackFailure> {
        self.display_manager.get_display(display_id)
    }

    pub(crate) fn get_splash_screen_theme(
        &self,
        splash_screen_theme_res_id: i32,
        activity_info: &ActivityInfo,
    ) -> Result<i32, CallbackFailure> {
        if splash_screen_theme_res_id != 0 {
            return Ok(splash_screen_theme_res_id);
        }
        let (_, fields) = activity_info.fields()?;
        if fields.theme_resource != 0 {
            Ok(fields.theme_resource)
        } else {
            Ok(framework_r::THEME_DEVICE_DEFAULT_DAY_NIGHT as i32)
        }
    }
}

// ---------------------------------------------------------------------------
// SplashScreenViewSupplier
// ---------------------------------------------------------------------------

struct SupplierState {
    // The drawing worker publishes the detached allocation. The original
    // splash Choreographer takes it after the UI-thread initialization task.
    view: Option<SplashContent>,
    is_view_set: bool,
    ui_thread_init_task: Option<Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>>,
}

struct SplashScreenViewSupplier {
    state: Mutex<SupplierState>,
    condvar: Condvar,
}

impl SplashScreenViewSupplier {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SupplierState {
                view: None,
                is_view_set: false,
                ui_thread_init_task: None,
            }),
            condvar: Condvar::new(),
        })
    }

    fn set_view(&self, view: Option<SplashContent>) {
        let mut state = lock(&self.state);
        // A detached View can be handed over before the original UI-thread init.
        state.view = view;
        state.is_view_set = true;
        self.condvar.notify_all();
    }

    fn set_ui_thread_init_task(
        &self,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
    ) {
        let mut state = lock(&self.state);
        state.ui_thread_init_task = Some(task);
    }

    fn get(&self) -> Result<Option<SplashContent>, CallbackFailure> {
        let (view, init_task) = {
            let mut state = lock(&self.state);
            while !state.is_view_set {
                state = self
                    .condvar
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            (state.view.clone(), state.ui_thread_init_task.take())
        };
        if let Some(task) = init_task {
            task()?;
        }
        Ok(view)
    }
}

// ---------------------------------------------------------------------------
// Attach listener for light status/nav bars on SplashScreenView
// ---------------------------------------------------------------------------

struct SplashAttachListener {
    bg_color: i32,
}

impl AttachAction for SplashAttachListener {
    fn attached(&self, view: &View<'_>) -> Result<(), CallbackFailure> {
        let light_bar_appearance = if native_contrast_color_util_sdk::is_color_light(self.bg_color) {
            LIGHT_BARS_MASK
        } else {
            0
        };
        if let Some(controller) = view.window_insets_controller()? {
            // Dispatch is on the attached View's Looper, with its window held.
            unsafe {
                controller.set_system_bars_appearance(light_bar_appearance, LIGHT_BARS_MASK)?;
            }
        }
        Ok(())
    }

    fn detached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// SplashWindowRecord
// ---------------------------------------------------------------------------

struct RecordState {
    splash_view: Option<SplashContent>,
    bg_color: i32,
    set_splash_screen: bool,
    draws_system_bar_background_apps: bool,
    system_bar_appearance: i32,
}

struct SplashWindowRecord {
    creator: Weak<SplashscreenWindowCreator>,
    _task_id: i32,
    app_token: Option<SpIBinder>,
    root_view: ViewCallbackSource,
    suggest_type: i32,
    state: Mutex<RecordState>,
}

impl SplashWindowRecord {
    fn new(
        creator: Weak<SplashscreenWindowCreator>,
        task_id: i32,
        app_token: Option<SpIBinder>,
        root_view: ViewCallbackSource,
        suggest_type: i32,
    ) -> Arc<Self> {
        Arc::new(Self {
            creator,
            _task_id: task_id,
            app_token,
            // Construction and window operations run on the original SplashScreenThread.
            root_view,
            suggest_type,
            state: Mutex::new(RecordState {
                splash_view: None,
                bg_color: 0,
                set_splash_screen: false,
                draws_system_bar_background_apps: false,
                system_bar_appearance: 0,
            }),
        })
    }

    fn set_bg_color(&self, color: i32) {
        lock(&self.state).bg_color = color;
    }

    fn set_splash_screen_view(&self, view: Option<SplashContent>) -> Result<(), CallbackFailure> {
        let mut state = lock(&self.state);
        if state.set_splash_screen {
            return Ok(());
        }
        // Keep the View on the same splash Looper through readout and retirement.
        state.splash_view = view;
        if let Some(view) = state.splash_view.as_ref() {
            state.bg_color = view.with_view(init_background_color)?;
        } else {
            state.bg_color = 0;
        }
        state.set_splash_screen = true;
        Ok(())
    }

    fn parse_app_system_bar_color(&self, context: &Context) -> Result<(), CallbackFailure> {
        let theme = context.theme()?;
        let mut ta = theme.obtain_styled_attributes_null_classified(&styleables::WINDOW, 0, 0)?;
        let draws_bg = ta.get_boolean_classified(
            styleables::WINDOW_WINDOWDRAWSSYSTEMBARBACKGROUNDS,
            false,
        )?;
        let mut appearance = 0;
        if ta.get_boolean_classified(styleables::WINDOW_WINDOWLIGHTSTATUSBAR, false)? {
            appearance |= APPEARANCE_LIGHT_STATUS_BARS;
        }
        if ta.get_boolean_classified(styleables::WINDOW_WINDOWLIGHTNAVIGATIONBAR, false)? {
            appearance |= APPEARANCE_LIGHT_NAVIGATION_BARS;
        }
        ta.recycle_classified()?;
        let mut state = lock(&self.state);
        state.draws_system_bar_background_apps = draws_bg;
        state.system_bar_appearance = appearance;
        Ok(())
    }

    #[allow(dead_code)]
    fn clear_system_bar_color(&self) -> Result<(), CallbackFailure> {
        let (draws_bg, appearance) = {
            let state = lock(&self.state);
            (state.draws_system_bar_background_apps, state.system_bar_appearance)
        };
        self.root_view.with_view(|root_view| {
            if let Some(lp) = root_view.window_layout_params()? {
                let mut flags = lp.integer(IntField::Flags)?;
                if draws_bg {
                    flags |= FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS;
                } else {
                    flags &= !FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS;
                }
                lp.set_integer(IntField::Flags, flags)?;
                root_view.set_window_layout_params(&lp)?;
            }
            if let Some(controller) = root_view.window_insets_controller()? {
                unsafe {
                    controller.set_system_bars_appearance(appearance, LIGHT_BARS_MASK)?;
                }
            }
            Ok(())
        })
    }
}

impl StartingWindowRecord for SplashWindowRecord {
    fn bg_color(&self) -> i32 {
        lock(&self.state).bg_color
    }

    fn remove_if_possible(
        &self,
        info: &StartingWindowRemovalInfo,
        immediately: bool,
    ) -> Result<bool, CallbackFailure> {
        let Some(creator) = self.creator.upgrade() else {
            return Ok(true);
        };
        let fields = info.fields()?;
        let has_splash_view = lock(&self.state).splash_view.is_some();
        // StartingWindowController dispatches removal on this splash owner.
        self.root_view.with_view(|root_view| {
            if !has_splash_view {
                log_warn("Found empty splash screen, remove!");
                creator.remove_window_inner(root_view, false)?;
                return Ok(true);
            }
            if immediately
                || self.suggest_type == types::LEGACY_SPLASH_SCREEN
                || fields.remove_immediately
            {
                creator.remove_window_inner(root_view, false)?;
                Ok(true)
            } else if fields.play_reveal_animation {
                Err(diagnostic(
                    "SplashscreenWindowCreator.removeIfPossible reveal animation is not paired",
                ))
            } else {
                creator.remove_window_inner(root_view, true)?;
                Ok(true)
            }
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

// ---------------------------------------------------------------------------
// SplashscreenWindowCreator
// ---------------------------------------------------------------------------

/// Same original creator, with nullable Choreographer assigned only by its real
/// splash-executor task and the canonical shared WindowManagerGlobal getter.
pub struct SplashscreenWindowCreator {
    base: AbsSplashWindowCreator,
    _animated_surface_hosts: Mutex<Vec<(i32, native_application_abi::LocalFieldValue)>>,
    choreographer: Mutex<Option<Choreographer>>,
    global: OnceCell<WindowManagerGlobal>,
    same: Weak<Self>,
}

impl SplashscreenWindowCreator {
    /// Original superclass -> SparseArray(1) -> execute Choreographer task ->
    /// WindowManagerGlobal.getInstance. Inline versus queued behavior is retained.
    pub(crate) fn new(
        content: Arc<SplashscreenContentDrawer>,
        context: InwardApplicationContext,
        executor: Arc<HandlerExecutor>,
        display_manager: DisplayManager,
        records: Arc<StartingWindowRecordManager>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let creator = Arc::new_cyclic(|same| Self {
            base: AbsSplashWindowCreator::new(
                content,
                context,
                executor.clone(),
                display_manager,
                records,
            ),
            _animated_surface_hosts: Mutex::new(Vec::with_capacity(1)),
            choreographer: Mutex::new(None),
            global: OnceCell::new(),
            same: same.clone(),
        });
        let same = creator.clone();
        executor.execute(Runnable::new(move || {
            let actual = Choreographer::get_instance()?;
            let retired = lock(&same.choreographer).replace(actual);
            drop(retired);
            Ok(())
        }))?;
        // Never use Context's WindowManager or allocate another singleton here.
        let actual = WindowManagerGlobal::get_instance();
        assert!(
            creator.global.set(actual).is_ok(),
            "original global final assignment once"
        );
        Ok(creator)
    }

    pub(crate) fn set_sysui_proxy(&self, proxy: Option<SysuiProxy>) {
        self.base.set_sysui_proxy(proxy);
    }

    fn global(&self) -> &WindowManagerGlobal {
        self.global
            .get()
            .expect("original final WindowManagerGlobal initialized")
    }

    /// Original SplashscreenWindowCreator.addSplashScreenStartingWindow.
    pub(crate) fn add_splash_screen_starting_window(
        self: &Arc<Self>,
        window_info: &StartingWindowInfo,
        suggest_type: i32,
    ) -> Result<(), CallbackFailure> {
        let task_info = window_info
            .task_info()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let activity_info = match window_info.target_activity_info()? {
            Some(ai) => Some(ai),
            None => task_info.top_activity_info()?,
        };
        let Some(activity_info) = activity_info else {
            return Ok(());
        };
        let (pkg_utf16, _) = activity_info.fields()?;
        if pkg_utf16.is_empty() {
            return Ok(());
        }
        let info_fields = window_info.fields()?;
        let theme = self
            .base
            .get_splash_screen_theme(info_fields.splash_screen_theme_res_id, &activity_info)?;
        let shell_app = self.base.context.rooted()?;
        let shell_ctx = Context::from_borrowed(shell_app.as_abi());
        let Some(context) = SplashscreenContentDrawer::create_context(
            &shell_ctx,
            window_info,
            theme,
            suggest_type,
            &self.base.display_manager,
        )?
        else {
            return Ok(());
        };

        let pkg_name = String::from_utf16_lossy(&pkg_utf16);
        let pixel_format = if suggest_type == types::LEGACY_SPLASH_SCREEN {
            PIXEL_FORMAT_OPAQUE
        } else {
            PIXEL_FORMAT_TRANSLUCENT
        };
        let app_token = window_info.app_token()?;
        let params = SplashscreenContentDrawer::create_layout_parameters(
            &context,
            window_info,
            suggest_type,
            &pkg_name,
            pixel_format,
            app_token.as_ref(),
        )?;

        let display_id = task_info.display_id();
        let task_id = task_info.task_id();
        let user_id = task_info.user_id();
        let Some(display) = self.base.get_display(display_id)? else {
            return Ok(());
        };

        let view_supplier = SplashScreenViewSupplier::new();
        let view_ctx = self.base.content.create_view_context_wrapper(&context)?;
        let root_layout = FrameLayout::new_context(&view_ctx)?.into_view();
        {
            root_layout.set_padding([0, 0, 0, 0])?;
            root_layout.set_fits_system_windows(false)?;
        }

        let sync_supplier = view_supplier.clone();
        let sync_records = self.base.records.clone();
        let sync_token = app_token.clone();
        let sync_root = root_layout.callback_source();
        let set_view_synchronized = RunnableCallback::new(move || {
            let mut content_view = sync_supplier.get()?;
            if let Some(s_record) = sync_records.get_record(task_id) {
                if let Some(record) = s_record.as_any().downcast_ref::<SplashWindowRecord>() {
                    if sync_token == record.app_token {
                        if let Some(ref cv) = content_view {
                            let added = cv.with_view(|content| {
                                sync_root.with_view(|root| root.add_view_default(Some(content)))
                            });
                            match added {
                                Ok(()) => {}
                                Err(err) if is_runtime_exception(&err) => {
                                    log_warn(&format!(
                                        "failed set content view to starting window at taskId: {task_id}"
                                    ));
                                    content_view = None;
                                }
                                Err(err) => return Err(err),
                            }
                        }
                        record.set_splash_screen_view(content_view)?;
                    }
                }
            }
            Ok(())
        });

        self.base.request_top_ui(true)?;

        let supplier_for_view = view_supplier.clone();
        let supplier_for_task = view_supplier.clone();
        self.base.content.create_content_view(
            Context::from_borrowed(context.as_abi()),
            suggest_type,
            window_info.clone(),
            self.base.executor.handler().clone(),
            Box::new(move |view| {
                supplier_for_view.set_view(view);
                Ok(())
            }),
            Box::new(move |task| {
                supplier_for_task.set_ui_thread_init_task(task);
            }),
        )?;

        let added = self.add_window(
            task_id,
            app_token,
            &root_layout,
            &display,
            &params,
            suggest_type,
            user_id,
        );
        match added {
            Ok(true) => {
                let choreographer = lock(&self.choreographer)
                    .clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                choreographer.post_callback(CALLBACK_INSETS_ANIMATION, &set_view_synchronized, 0)?;

                if let Some(s_record) = self.base.records.get_record(task_id) {
                    if let Some(record) = s_record.as_any().downcast_ref::<SplashWindowRecord>() {
                        record.parse_app_system_bar_color(&context)?;
                        // Block until we get the background color.
                        let content_view = view_supplier.get()?;
                        if let Some(ref cv) = content_view {
                            let bg_color = cv.with_view(init_background_color)?;
                            record.set_bg_color(bg_color);
                            if suggest_type != types::LEGACY_SPLASH_SCREEN {
                                cv.add_attach_action(SplashAttachListener { bg_color })?;
                            }
                        } else {
                            log_warn(&format!(
                                "SplashScreenView creation returned null for taskId: {task_id}"
                            ));
                            self.base.records.remove_window_by_id(task_id, true)?;
                        }
                    }
                }
                Ok(())
            }
            Ok(false) => {
                self.base.request_top_ui(false)?;
                Ok(())
            }
            Err(err) if is_runtime_exception(&err) => {
                log_warn(&format!(
                    "failed creating starting window at taskId: {task_id}"
                ));
                self.base.request_top_ui(false)?;
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_window(
        &self,
        task_id: i32,
        app_token: Option<SpIBinder>,
        view: &View<'static>,
        display: &Display,
        params: &LayoutParams,
        suggest_type: i32,
        user_id: i32,
    ) -> Result<bool, CallbackFailure> {
        let mut should_save_view = true;
        let add_res = unsafe {
            self.global()
                .add_view(view.as_reference(), params.as_reference(), Some(display), user_id)
        };
        let post_err = match add_res {
            Ok(()) => None,
            Err(err)
                if native_throwable_sdk::has_catch_membership(
                    &err,
                    native_throwable_sdk::CatchMembership::WindowManagerBadToken,
                ) =>
            {
                log_warn(&format!(
                    "Failed creating starting window for task {task_id}: BadTokenException"
                ));
                should_save_view = false;
                None
            }
            Err(err) => Some(err),
        };

        // Original finally block: if view.getParent() == null, removeView(view, true).
        if view.parent()?.is_none() {
            log_warn("view not successfully added to wm, removing view");
            let _ = unsafe { self.global().remove_view(view.as_reference(), true) };
            should_save_view = false;
        }
        if let Some(err) = post_err {
            return Err(err);
        }
        if should_save_view {
            self.base.records.remove_window_by_id(task_id, true)?;
            let record = SplashWindowRecord::new(
                self.same.clone(),
                task_id,
                app_token,
                view.callback_source(),
                suggest_type,
            );
            self.base.records.add_record(task_id, record)?;
        }
        Ok(should_save_view)
    }

    fn remove_window_inner(&self, decor_view: &View, hide_view: bool) -> Result<(), CallbackFailure> {
        self.base.request_top_ui(false)?;
        if !decor_view.is_attached_to_window()? {
            return Ok(());
        }
        if hide_view {
            {
                decor_view.set_visibility(VIEW_GONE)?;
            }
        }
        unsafe { self.global().remove_view(decor_view.as_reference(), false) }
    }
}
