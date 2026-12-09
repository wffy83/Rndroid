// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SplashscreenContentDrawer, ColorCache, DrawableColorTester,
//! SplashViewBuilder, and HighResIconProvider.
use crate::{
    splashscreen_icon_drawable_factory::{make_icon_drawable, post_on_handler},
    starting_window_type_algorithm::types,
    transaction_pool::TransactionPool,
};
use native_application_abi::{Reference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_array_map::ArrayMap;
use native_bitmap_client::{Bitmap, Config as BitmapConfig};
use native_canvas_sdk::Canvas;
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Context, DisplayManager, Error as ContextError,
    IntentFilter, NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
    ReceiverRegistrationSpec,
};
use native_drawable_client::Drawable;
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, Handler, HandlerThread};
use native_iconloader_base_sysui::IconProvider;
use native_system_resources_client::{styleables, Theme};
use native_task_organizer_sdk::{ActivityInfo, StartingWindowInfo};
use native_view_client::{ConstructorContext, SplashContent, SplashContentParams};
use native_window_layout_params_sdk::{IntField, LayoutParams};
use once_cell::sync::OnceCell;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    sync::{Arc, Mutex, PoisonError, Weak},
};

mod shell_r {
    include!(concat!(env!("OUT_DIR"), "/starting_surface_resource_ids.rs"));
}

pub(crate) mod framework_r {
    include!(concat!(env!("OUT_DIR"), "/starting_surface_framework_resource_ids.rs"));
}

const TAG: &str = "ShellStartingWindow";
const TYPE_APPLICATION_STARTING: i32 = 3;
const CONTEXT_RESTRICTED: i32 = 4;

// WindowManager.LayoutParams flags
const FLAG_NOT_FOCUSABLE: i32 = 0x0000_0008;
const FLAG_NOT_TOUCHABLE: i32 = 0x0000_0010;
const FLAG_ALT_FOCUSABLE_IM: i32 = 0x0002_0000;
const FLAG_SHOW_WHEN_LOCKED: i32 = 0x0008_0000;
const FLAG_SHOW_WALLPAPER: i32 = 0x0010_0000;
const FLAG_HARDWARE_ACCELERATED: i32 = 0x0100_0000;
const FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS: i32 = 0x8000_0000_u32 as i32;
const SYSTEM_FLAG_SHOW_FOR_ALL_USERS: i32 = 0x0000_0010;
const PRIVATE_FLAG_COMPATIBLE_WINDOW: i32 = 0x2000_0000;
const LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS: i32 = 3;

const NO_BACKGROUND_SCALE: f32 = 1.2;
const MAX_BITMAP_SIZE: i32 = 40;
const FILTER_TRANSPARENT: i32 = 1;
const FILTER_NON_TRANSPARENT: i32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct PaletteSwatch {
    color: i32,
    population: i32,
}

type SwatchReceiver = unsafe extern "C" fn(*mut c_void, *const PaletteSwatch, usize, bool);

#[repr(C)]
struct QuantizerCallbacks {
    object: *const c_void,
    quantize: unsafe extern "C" fn(*const c_void, *const i32, usize, i32) -> *mut c_void,
    quantized_colors: unsafe extern "C" fn(*const c_void, SwatchReceiver, *mut c_void) -> *mut c_void,
}

extern "C" {
    fn native_context_theme_wrapper_sdk_new_with_theme(
        base: *const ConstructorContext,
        theme: *const Theme,
        output: *mut ConstructorContext,
    ) -> *mut c_void;
    fn native_variational_kmeans_quantizer_sdk_new(output: *mut Reference);
    fn native_variational_kmeans_quantizer_sdk_quantize(
        value: *const Reference,
        pixels: *const i32,
        length: usize,
        max_colors: i32,
    ) -> *mut c_void;
    fn native_variational_kmeans_quantizer_sdk_quantized_colors(
        value: *const Reference,
        receive: SwatchReceiver,
        context: *mut c_void,
    ) -> *mut c_void;
    fn native_palette_sdk_generate(
        bitmap: *const Reference,
        max_colors: i32,
        quantizer: *const QuantizerCallbacks,
        receive: unsafe extern "C" fn(*mut c_void, *const PaletteSwatch, usize, usize),
        context: *mut c_void,
    ) -> *mut c_void;
}

fn check_ffi(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_runtime_exception(failure: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(failure)
        .map_or(false, |readout| readout.operations.runtime_exception)
}

fn is_not_found_or_runtime(failure: &CallbackFailure) -> bool {
    native_throwable_sdk::has_catch_membership(
        failure,
        native_throwable_sdk::CatchMembership::ResourcesNotFound,
    ) || is_runtime_exception(failure)
}

fn diagnostic(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: {message}"),
    ))
}

fn log_warn(message: &str) {
    let _ = native_log_output::warning(native_log_output::SYSTEM, TAG, message);
}

#[derive(Default)]
struct SplashScreenWindowAttrs {
    window_bg_res_id: i32,
    window_bg_color: i32,
    splash_screen_icon: Option<Drawable>,
    branding_image: Option<Drawable>,
    icon_bg_color: i32,
}

struct HighResIconProvider {
    context: InwardApplicationContext,
    shared_icon_provider: Arc<IconProvider>,
    load_in_detail: bool,
    standalone_context: Option<Context>,
    standalone_icon_provider: Option<Arc<IconProvider>>,
}

impl HighResIconProvider {
    fn new(context: InwardApplicationContext, provider: Arc<IconProvider>) -> Self {
        Self {
            context,
            shared_icon_provider: provider,
            load_in_detail: false,
            standalone_context: None,
            standalone_icon_provider: None,
        }
    }

    fn get_icon(
        &mut self,
        activity_info: &ActivityInfo,
        current_dpi: i32,
        icon_dpi: i32,
    ) -> Result<Option<Drawable>, CallbackFailure> {
        self.load_in_detail = false;
        let icon = if current_dpi < icon_dpi && current_dpi < 320 {
            self.load_from_standalone(activity_info, current_dpi, icon_dpi)?
        } else {
            self.shared_icon_provider.get_icon(activity_info, icon_dpi)?
        };
        if icon.is_some() {
            return Ok(icon);
        }
        let app = self.context.rooted()?;
        let sdk = Context::from_borrowed(app.as_abi());
        let pm = sdk
            .package_manager()
            .map_err(ContextError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        pm.default_activity_icon()
    }

    fn load_from_standalone(
        &mut self,
        activity_info: &ActivityInfo,
        current_dpi: i32,
        icon_dpi: i32,
    ) -> Result<Option<Drawable>, CallbackFailure> {
        if self.standalone_context.is_none() {
            let app = self.context.rooted()?;
            let sdk = Context::from_borrowed(app.as_abi());
            let resources = sdk
                .context_resources()
                .map_err(|e| e.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let config = resources.configuration()?;
            let standalone = sdk
                .create_configuration_context(Some(&config))
                .map_err(ContextError::into_callback_failure)?;
            let provider = IconProvider::new_for_context(
                Context::from_borrowed(standalone.as_abi()),
                self.shared_icon_provider.class(),
            )?;
            self.standalone_context = Some(standalone);
            self.standalone_icon_provider = Some(provider);
        }
        let standalone = self.standalone_context.as_ref().unwrap();
        let app_info = activity_info.application_info()?;
        let resources = standalone
            .package_manager()
            .map_err(ContextError::into_callback_failure)?
            .and_then(|pm| pm.resources_for_application_info(&app_info).ok());
        if let Some(ref res) = resources {
            Self::update_resources_dpi(res, icon_dpi)?;
        }
        let icon = self
            .standalone_icon_provider
            .as_ref()
            .unwrap()
            .get_icon(activity_info, icon_dpi)?;
        if let Some(ref res) = resources {
            Self::update_resources_dpi(res, current_dpi)?;
        }
        self.load_in_detail = true;
        Ok(icon)
    }

    fn update_resources_dpi(
        resources: &native_system_resources_client::Resources,
        density_dpi: i32,
    ) -> Result<(), CallbackFailure> {
        let config = resources.configuration()?;
        let metrics = resources.display_metrics()?;
        config.set_density_dpi(density_dpi)?;
        metrics.set_density_dpi(density_dpi);
        resources.update_configuration(Some(&config), Some(&metrics))
    }
}

struct DrawerWorkerState {
    tmp_attrs: SplashScreenWindowAttrs,
    high_res_icon_provider: HighResIconProvider,
    icon_size: i32,
    default_icon_size: i32,
    branding_image_width: i32,
    branding_image_height: i32,
    main_window_shift_length: i32,
    last_package_context_config_hash: i32,
}

/// Original content drawer. It stores the same shared provider/pool and the one
/// actual splash-worker Handler, not another Handler or another worker queue.
pub struct SplashscreenContentDrawer {
    context: InwardApplicationContext,
    worker_state: Mutex<DrawerWorkerState>,
    _transaction_pool: Arc<TransactionPool>,
    worker_handler: Handler,
    source: SourceBinding,
    color_cache: Arc<ColorCache>,
}

impl SplashscreenContentDrawer {
    /// Original attrs initializer, Context/provider/pool, construct/start worker,
    /// getThreadHandler on that same Thread, then ColorCache registration.
    pub fn new(
        context: InwardApplicationContext,
        icon_provider: Arc<IconProvider>,
        pool: Arc<TransactionPool>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let attrs = SplashScreenWindowAttrs::default();
        let high_res = HighResIconProvider::new(context.clone(), icon_provider);
        let thread = HandlerThread::construct("wmshell.splashworker", -10)
            .map_err(callback_failure_from_io)?;
        thread
            .start_constructed()
            .map_err(callback_failure_from_io)?;
        let handler = thread.thread_handler()?;
        let color_cache = ColorCache::new(&context, &handler, source.clone())?;
        Ok(Arc::new(Self {
            context,
            worker_state: Mutex::new(DrawerWorkerState {
                tmp_attrs: attrs,
                high_res_icon_provider: high_res,
                icon_size: 0,
                default_icon_size: 0,
                branding_image_width: 0,
                branding_image_height: 0,
                main_window_shift_length: 0,
                last_package_context_config_hash: 0,
            }),
            _transaction_pool: pool,
            worker_handler: handler,
            source,
            color_cache,
        }))
    }

    /// Original SplashscreenContentDrawer.createContext.
    pub(crate) fn create_context(
        context: &Context,
        window_info: &StartingWindowInfo,
        theme: i32,
        suggest_type: i32,
        display_manager: &DisplayManager,
    ) -> Result<Option<Context>, CallbackFailure> {
        let task_info = window_info
            .task_info()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target_activity_info = match window_info.target_activity_info()? {
            Some(info) => Some(info),
            None => task_info.top_activity_info()?,
        };
        let Some(target_activity_info) = target_activity_info else {
            return Ok(None);
        };
        let (pkg_utf16, _) = target_activity_info.fields()?;
        if pkg_utf16.is_empty() {
            return Ok(None);
        }
        let display_id = task_info.display_id();
        let display = display_manager.get_display(display_id)?;
        let Some(display) = display else {
            return Ok(None);
        };
        let mut ctx = if display_id == 0 {
            Context::from_borrowed(context.as_abi())
        } else {
            context
                .create_display_context(Some(&display))
                .map_err(ContextError::into_callback_failure)?
        };
        if suggest_type == types::LEGACY_SPLASH_SCREEN {
            return Ok(Some(ctx));
        }
        if theme != ctx.theme_resource_id()? as i32 {
            let pkg_str = String::from_utf16_lossy(&pkg_utf16);
            match ctx.create_package_context_as_user(&pkg_str, CONTEXT_RESTRICTED, task_info.user_id()) {
                Ok(pkg_ctx) => {
                    pkg_ctx.set_theme(theme as u32)?;
                    ctx = pkg_ctx;
                }
                Err(ContextError::NameNotFound(_)) => {
                    log_warn(&format!(
                        "Failed creating package context with package name {pkg_str}"
                    ));
                    return Ok(None);
                }
                Err(err) => {
                    let failure = err.into_callback_failure();
                    if native_throwable_sdk::has_catch_membership(
                        &failure,
                        native_throwable_sdk::CatchMembership::NameNotFound,
                    ) {
                        log_warn(&format!(
                            "Failed creating package context with package name {pkg_str}"
                        ));
                        return Ok(None);
                    }
                    return Err(failure);
                }
            }
        }
        let task_config = task_info.configuration();
        let ctx_resources = ctx
            .context_resources()
            .map_err(|e| e.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ctx_config = ctx_resources.configuration()?;
        if task_config.diff_public_only(&ctx_config)? != 0 {
            let display_ctx = ctx
                .create_configuration_context(Some(&task_config))
                .map_err(ContextError::into_callback_failure)?;
            display_ctx.set_theme(theme as u32)?;
            let display_theme = display_ctx.theme()?;
            let mut ta = display_theme
                .obtain_styled_attributes_null_classified(&styleables::WINDOW, 0, 0)?;
            let res_id = ta.get_resource_id_classified(styleables::WINDOW_WINDOWBACKGROUND, 0)?;
            let mut valid = false;
            if res_id != 0 {
                if let Some(display_res) = display_ctx
                    .context_resources()
                    .map_err(|e| e.into_callback_failure())?
                {
                    match display_res.drawable_for_density(res_id as u32, 0, Some(&display_theme)) {
                        Ok(Some(_)) => valid = true,
                        Ok(None) => {}
                        Err(err) if is_not_found_or_runtime(&err) => {
                            log_warn("failed creating starting window for overrideConfig");
                        }
                        Err(err) => {
                            let _ = ta.recycle_classified();
                            return Err(err);
                        }
                    }
                }
            }
            ta.recycle_classified()?;
            if valid {
                ctx = display_ctx;
            }
        }
        Ok(Some(ctx))
    }

    /// Original SplashscreenContentDrawer.createLayoutParameters.
    pub(crate) fn create_layout_parameters(
        context: &Context,
        window_info: &StartingWindowInfo,
        suggest_type: i32,
        title: &str,
        pixel_format: i32,
        app_token: Option<&binder::SpIBinder>,
    ) -> Result<LayoutParams, CallbackFailure> {
        let params = LayoutParams::new(-1, -1, TYPE_APPLICATION_STARTING, 0, pixel_format)?;
        params.set_integer(IntField::FitInsetsSides, 0)?;
        params.set_integer(IntField::FitInsetsTypes, 0)?;
        let mut window_flags = FLAG_ALT_FOCUSABLE_IM | FLAG_NOT_FOCUSABLE | FLAG_NOT_TOUCHABLE;
        if suggest_type != types::LEGACY_SPLASH_SCREEN {
            window_flags |= FLAG_HARDWARE_ACCELERATED;
        }
        let theme = context.theme()?;
        let mut ta = theme.obtain_styled_attributes_null_classified(&styleables::WINDOW, 0, 0)?;
        if ta.get_boolean_classified(styleables::WINDOW_WINDOWSHOWWALLPAPER, false)? {
            window_flags |= FLAG_SHOW_WALLPAPER;
        }
        if ta.get_boolean_classified(styleables::WINDOW_WINDOWDRAWSSYSTEMBARBACKGROUNDS, false)? {
            window_flags |= FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS;
        }
        let cutout_mode = ta.get_int(
            styleables::WINDOW_WINDOWLAYOUTINDISPLAYCUTOUTMODE,
            LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS,
        )?;
        params.set_integer(IntField::CutoutMode, cutout_mode)?;
        let animations = ta.get_resource_id_classified(styleables::WINDOW_WINDOWANIMATIONSTYLE, 0)?;
        params.set_integer(IntField::WindowAnimations, animations)?;
        ta.recycle_classified()?;

        let task_info = window_info
            .task_info()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields = window_info.fields()?;
        if task_info.display_id() == 0 && fields.is_keyguard_occluded {
            window_flags |= FLAG_SHOW_WHEN_LOCKED;
        }
        params.set_integer(IntField::Flags, window_flags)?;
        params.set_token(app_token)?;
        let pkg: Vec<u16> = context.package_name().encode_utf16().collect();
        params.set_package(Some(&pkg))?;

        let mut private_flags = params.integer(IntField::PrivateFlags)? | SYSTEM_FLAG_SHOW_FOR_ALL_USERS;
        if let Some(resources) = context
            .context_resources()
            .map_err(|e| e.into_callback_failure())?
        {
            if !resources.compatibility_supports_screen()? {
                private_flags |= PRIVATE_FLAG_COMPATIBLE_WINDOW;
            }
        }
        params.set_integer(IntField::PrivateFlags, private_flags)?;

        let title_str = format!("Splash Screen {title}");
        let title_utf16: Vec<u16> = title_str.encode_utf16().collect();
        params.set_title(Some(&title_utf16))?;
        Ok(params)
    }

    /// Original SplashscreenContentDrawer.createViewContextWrapper.
    pub(crate) fn create_view_context_wrapper(
        &self,
        app_context: &Context,
    ) -> Result<ConstructorContext, CallbackFailure> {
        let base = app_context.constructor_context()?;
        let shell_app = self.context.rooted()?;
        let shell_ctx = Context::from_borrowed(shell_app.as_abi());
        let shell_theme = shell_ctx.theme()?;
        let mut output = MaybeUninit::uninit();
        check_ffi(unsafe {
            native_context_theme_wrapper_sdk_new_with_theme(&base, &shell_theme, output.as_mut_ptr())
        })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Original SplashscreenContentDrawer.createContentView: posts onto wmshell.splashworker.
    pub(crate) fn create_content_view(
        self: &Arc<Self>,
        context: Context,
        suggest_type: i32,
        info: StartingWindowInfo,
        owner: Handler,
        splash_screen_consumer: Box<dyn FnOnce(Option<SplashContent>) -> Result<(), CallbackFailure> + Send>,
        ui_thread_init_consumer: Box<
            dyn FnOnce(Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>) + Send,
        >,
    ) -> Result<(), CallbackFailure> {
        let drawer = self.clone();
        post_on_handler(&self.worker_handler, &self.source, move || {
            let content_view = match drawer.make_splash_screen_content_view(
                &context,
                &info,
                suggest_type,
                owner,
                ui_thread_init_consumer,
            ) {
                Ok(view) => Some(view),
                Err(err) if is_runtime_exception(&err) => {
                    let task_id = info
                        .task_info()
                        .ok()
                        .flatten()
                        .map_or(-1, |t| t.task_id());
                    log_warn(&format!(
                        "failed creating starting window content at taskId: {task_id}"
                    ));
                    None
                }
                Err(err) => {
                    let _ = splash_screen_consumer(None);
                    return Err(err);
                }
            };
            splash_screen_consumer(content_view)
        })
    }

    fn update_density(&self, state: &mut DrawerWorkerState) -> Result<(), CallbackFailure> {
        let app = self.context.rooted()?;
        let sdk = Context::from_borrowed(app.as_abi());
        let res = sdk
            .context_resources()
            .map_err(|e| e.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        state.icon_size = res
            .dimension(framework_r::STARTING_SURFACE_ICON_SIZE)
            .map_err(|e| e.into_callback_failure())?;
        state.default_icon_size = res
            .dimension(framework_r::STARTING_SURFACE_DEFAULT_ICON_SIZE)
            .map_err(|e| e.into_callback_failure())?;
        state.branding_image_width = res
            .dimension(shell_r::STARTING_SURFACE_BRAND_IMAGE_WIDTH)
            .map_err(|e| e.into_callback_failure())?;
        state.branding_image_height = res
            .dimension(shell_r::STARTING_SURFACE_BRAND_IMAGE_HEIGHT)
            .map_err(|e| e.into_callback_failure())?;
        state.main_window_shift_length = res
            .dimension(shell_r::STARTING_SURFACE_EXIT_ANIMATION_WINDOW_SHIFT_LENGTH)
            .map_err(|e| e.into_callback_failure())?;
        Ok(())
    }

    fn get_system_bg_color(&self) -> Result<i32, CallbackFailure> {
        let app = self.context.rooted()?;
        let sdk = Context::from_borrowed(app.as_abi());
        let res = sdk
            .context_resources()
            .map_err(|e| e.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color = res
            .color_with_theme(shell_r::SPLASH_WINDOW_BACKGROUND_DEFAULT, None)
            .map_err(|e| e.into_callback_failure())?;
        Ok(color as i32)
    }

    fn get_window_attrs(
        context: &Context,
        attrs: &mut SplashScreenWindowAttrs,
    ) -> Result<(), CallbackFailure> {
        let theme = context.theme()?;
        let mut ta = theme.obtain_styled_attributes_null_classified(&styleables::WINDOW, 0, 0)?;
        attrs.window_bg_res_id =
            ta.get_resource_id_classified(styleables::WINDOW_WINDOWBACKGROUND, 0)?;
        attrs.window_bg_color = safe_return_attr_default(
            || ta.get_color(framework_r::WINDOW_WINDOWSPLASHSCREENBACKGROUND, 0),
            0,
        )?;
        attrs.splash_screen_icon = safe_return_attr_default(
            || ta.drawable(framework_r::WINDOW_WINDOWSPLASHSCREENANIMATEDICON),
            None,
        )?;
        attrs.branding_image = safe_return_attr_default(
            || ta.drawable(framework_r::WINDOW_WINDOWSPLASHSCREENBRANDINGIMAGE),
            None,
        )?;
        attrs.icon_bg_color = safe_return_attr_default(
            || ta.get_color(framework_r::WINDOW_WINDOWSPLASHSCREENICONBACKGROUNDCOLOR, 0),
            0,
        )?;
        ta.recycle_classified()?;
        Ok(())
    }

    fn peek_legacy_splashscreen_content(
        context: &Context,
        attrs: &SplashScreenWindowAttrs,
    ) -> Result<Option<Drawable>, CallbackFailure> {
        let theme = context.theme()?;
        let mut ta = theme.obtain_styled_attributes_null_classified(&styleables::WINDOW, 0, 0)?;
        let res_id =
            ta.get_resource_id_classified(framework_r::WINDOW_WINDOWSPLASHSCREENCONTENT, 0)?;
        ta.recycle_classified()?;
        let _ = attrs;
        if res_id != 0 {
            if let Some(res) = context
                .context_resources()
                .map_err(|e| e.into_callback_failure())?
            {
                return match res.drawable_for_density(res_id as u32, 0, Some(&theme)) {
                    Ok(drawable) => Ok(drawable),
                    Err(err) if is_not_found_or_runtime(&err) => Ok(None),
                    Err(err) => Err(err),
                };
            }
        }
        Ok(None)
    }

    fn estimate_window_bg_color(
        &self,
        context: &Context,
        attrs: &SplashScreenWindowAttrs,
    ) -> Result<i32, CallbackFailure> {
        if attrs.window_bg_color != 0 {
            return Ok(attrs.window_bg_color);
        }
        if attrs.window_bg_res_id != 0 {
            let theme = context.theme()?;
            if let Some(res) = context
                .context_resources()
                .map_err(|e| e.into_callback_failure())?
            {
                let drawable = match res.drawable_for_density(
                    attrs.window_bg_res_id as u32,
                    0,
                    Some(&theme),
                ) {
                    Ok(drawable) => drawable,
                    Err(err) if is_not_found_or_runtime(&err) => None,
                    Err(err) => return Err(err),
                };
                if let Some(drawable) = drawable {
                    let tester = DrawableColorTester::new(&drawable, FILTER_TRANSPARENT)?;
                    if tester.pass_filter_ratio() == 0.0 {
                        log_warn("Window background is transparent, fill background with black color");
                        return self.get_system_bg_color();
                    }
                    return Ok(tester.dominant_color());
                }
            }
        }
        self.get_system_bg_color()
    }

    fn make_splash_screen_content_view(
        &self,
        context: &Context,
        info: &StartingWindowInfo,
        suggest_type: i32,
        owner: Handler,
        ui_thread_init_consumer: Box<
            dyn FnOnce(Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>) + Send,
        >,
    ) -> Result<SplashContent, CallbackFailure> {
        let mut state = lock(&self.worker_state);
        self.update_density(&mut state)?;
        Self::get_window_attrs(context, &mut state.tmp_attrs)?;
        let res = context
            .context_resources()
            .map_err(|e| e.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config = res.configuration()?;
        state.last_package_context_config_hash = config.hash_code()?;

        let legacy_drawable = if suggest_type == types::LEGACY_SPLASH_SCREEN {
            Self::peek_legacy_splashscreen_content(context, &state.tmp_attrs)?
        } else {
            None
        };

        let task_info = info
            .task_info()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let activity_info = match info.target_activity_info()? {
            Some(ai) => ai,
            None => task_info
                .top_activity_info()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        };
        let (pkg_utf16, _) = activity_info.fields()?;

        let theme_bg_color = if legacy_drawable.is_some() {
            self.get_system_bg_color()?
        } else {
            let bg_color_res = state.tmp_attrs.window_bg_color;
            let bg_res_id = state.tmp_attrs.window_bg_res_id;
            let config_hash = state.last_package_context_config_hash;
            self.color_cache.get_window_color(
                &pkg_utf16,
                config_hash,
                bg_color_res,
                bg_res_id,
                || self.estimate_window_bg_color(context, &state.tmp_attrs),
            )?
        };

        let allow_handle_solid_color = info.allow_handle_solid_color_splash_screen()?;
        self.build_splash_view(
            &mut state,
            context,
            &activity_info,
            &pkg_utf16,
            suggest_type,
            theme_bg_color,
            legacy_drawable,
            allow_handle_solid_color,
            owner,
            ui_thread_init_consumer,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_splash_view(
        &self,
        state: &mut DrawerWorkerState,
        context: &Context,
        activity_info: &ActivityInfo,
        pkg_utf16: &[u16],
        suggest_type: i32,
        theme_color: i32,
        overlay_drawable: Option<Drawable>,
        allow_handle_solid_color: bool,
        owner: Handler,
        _ui_thread_init_consumer: Box<
            dyn FnOnce(Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>) + Send,
        >,
    ) -> Result<SplashContent, CallbackFailure> {
        let mut final_icon_size = state.icon_size;
        let mut final_icon_drawables: Option<[Option<Drawable>; 2]> = None;

        if suggest_type == types::SOLID_COLOR_SPLASH_SCREEN
            || suggest_type == types::LEGACY_SPLASH_SCREEN
        {
            final_icon_size = 0;
        } else if let Some(ref custom_icon) = state.tmp_attrs.splash_screen_icon {
            let icon_bg = state.tmp_attrs.icon_bg_color;
            if icon_bg == 0 || icon_bg == theme_color {
                final_icon_size = (0.5 + state.icon_size as f32 * NO_BACKGROUND_SCALE) as i32;
            }
            final_icon_drawables = Some(make_icon_drawable(
                theme_color,
                icon_bg,
                custom_icon,
                state.default_icon_size,
                final_icon_size,
                false,
                &self.worker_handler,
                &self.source,
            )?);
        } else {
            let icon_scale = if state.default_icon_size > 0 {
                state.icon_size as f32 / state.default_icon_size as f32
            } else {
                1.0
            };
            let res = context
                .context_resources()
                .map_err(|e| e.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let current_dpi = res.configuration()?.density_dpi()?;
            let icon_dpi = (0.5 + icon_scale * current_dpi as f32 * NO_BACKGROUND_SCALE) as i32;
            let icon = state
                .high_res_icon_provider
                .get_icon(activity_info, current_dpi, icon_dpi)?;
            if let Some(icon) = icon {
                let load_in_detail = state.high_res_icon_provider.load_in_detail;
                if icon.is_adaptive()? {
                    let (scaled_size, drawables) = self.process_adaptive_icon(
                        state,
                        &icon,
                        activity_info,
                        pkg_utf16,
                        theme_color,
                        load_in_detail,
                    )?;
                    final_icon_size = scaled_size;
                    final_icon_drawables = Some(drawables);
                } else {
                    return Err(diagnostic(
                        "SplashscreenContentDrawer non-adaptive ShapeIconFactory.createScaledBitmap is not paired",
                    ));
                }
            }
        }

        let branding = state.tmp_attrs.branding_image.as_ref();
        let (branding_w, branding_h) = if let Some(branding_drawable) = branding {
            let bw = branding_drawable.intrinsic_width()?;
            let bh = branding_drawable.intrinsic_height()?;
            if bw > 0 && bh > 0 {
                (
                    bw.min(state.branding_image_width),
                    bh.min(state.branding_image_height),
                )
            } else {
                (0, 0)
            }
        } else {
            (0, 0)
        };

        let center_drawable = final_icon_drawables
            .as_ref()
            .and_then(|pair| pair[0].as_ref());
        let icon_background = final_icon_drawables
            .as_ref()
            .and_then(|pair| pair[1].as_ref());

        let ctor_ctx = context.constructor_context()?;
        let params = SplashContentParams {
            background_color: theme_color,
            overlay: overlay_drawable.as_ref(),
            icon_size: final_icon_size,
            icon_background,
            center_drawable,
            branding,
            branding_size: [branding_w, branding_h],
            allow_handle_solid_color,
        };
        SplashContent::build(&ctor_ctx, &params, owner)
    }

    fn process_adaptive_icon(
        &self,
        state: &DrawerWorkerState,
        adaptive_icon: &Drawable,
        activity_info: &ActivityInfo,
        pkg_utf16: &[u16],
        theme_color: i32,
        load_in_detail: bool,
    ) -> Result<(i32, [Option<Drawable>; 2]), CallbackFailure> {
        let icon_foreground = adaptive_icon.adaptive_foreground()?;
        let icon_background = adaptive_icon.adaptive_background()?;
        let (_, ai_fields) = activity_info.fields()?;
        let icon_color = self.color_cache.get_icon_color(
            pkg_utf16,
            ai_fields.icon_resource,
            state.last_package_context_config_hash,
            || {
                let fg_drawable = icon_foreground
                    .as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                DrawableColorTester::new(fg_drawable, FILTER_NON_TRANSPARENT)
            },
            || {
                let bg_drawable = icon_background
                    .as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                DrawableColorTester::new(bg_drawable, FILTER_TRANSPARENT)
            },
        )?;

        let mut final_icon_size = state.icon_size;
        let drawables = if !icon_color.background_complex
            && state.tmp_attrs.icon_bg_color == 0
            && (is_rgb_similar_in_hsv(theme_color, icon_color.background)?
                || (icon_color.background_grayscale
                    && !is_rgb_similar_in_hsv(theme_color, icon_color.foreground)?))
        {
            let no_bg_scale = if icon_color.foreground_non_translucent_ratio < 0.44444445 {
                NO_BACKGROUND_SCALE
            } else {
                1.0
            };
            final_icon_size = (0.5 + state.icon_size as f32 * no_bg_scale) as i32;
            let fg_drawable = icon_foreground
                .as_ref()
                .unwrap_or(adaptive_icon);
            make_icon_drawable(
                theme_color,
                0,
                fg_drawable,
                state.default_icon_size,
                final_icon_size,
                load_in_detail,
                &self.worker_handler,
                &self.source,
            )?
        } else {
            make_icon_drawable(
                theme_color,
                state.tmp_attrs.icon_bg_color,
                adaptive_icon,
                state.default_icon_size,
                final_icon_size,
                load_in_detail,
                &self.worker_handler,
                &self.source,
            )?
        };
        Ok((final_icon_size, drawables))
    }
}

fn safe_return_attr_default<T>(
    reader: impl FnOnce() -> Result<T, CallbackFailure>,
    default: T,
) -> Result<T, CallbackFailure> {
    match reader() {
        Ok(value) => Ok(value),
        Err(err) if is_runtime_exception(&err) => {
            log_warn("Get attribute fail, return default");
            Ok(default)
        }
        Err(err) => Err(err),
    }
}

/// Original SplashscreenContentDrawer.isRgbSimilarInHsv.
fn is_rgb_similar_in_hsv(a: i32, b: i32) -> Result<bool, CallbackFailure> {
    if a == b {
        return Ok(true);
    }
    let lum_a = native_graphics_color_client::luminance(a);
    let lum_b = native_graphics_color_client::luminance(b);
    let contrast_ratio = if lum_a > lum_b {
        (lum_a + 0.05) / (lum_b + 0.05)
    } else {
        (lum_b + 0.05) / (lum_a + 0.05)
    };
    if contrast_ratio < 2.0 {
        return Ok(true);
    }
    let mut a_hsv = [0.0_f32; 3];
    let mut b_hsv = [0.0_f32; 3];
    native_graphics_color_client::color_to_hsv(a, Some(&mut a_hsv))?;
    native_graphics_color_client::color_to_hsv(b, Some(&mut b_hsv))?;
    let mut min_angle = (a_hsv[0] - b_hsv[0]).abs() as i32;
    min_angle = (min_angle + 180) % 360 - 180;
    let normalize_h = min_angle as f32 / 180.0;
    let x1 = normalize_h * normalize_h;
    let x2 = (a_hsv[1] - b_hsv[1]) * (a_hsv[1] - b_hsv[1]);
    let x3 = (a_hsv[2] - b_hsv[2]) * (a_hsv[2] - b_hsv[2]);
    let normalize_l = (x1 + x2 + x3) / 3.0;
    Ok(normalize_l < 0.1)
}

// ---------------------------------------------------------------------------
// DrawableColorTester
// ---------------------------------------------------------------------------

enum ColorTesterImpl {
    Single(i32),
    Complex {
        swatches: Vec<PaletteSwatch>,
        dominant: Option<PaletteSwatch>,
        pass_filter_ratio: f32,
    },
}

struct DrawableColorTester(ColorTesterImpl);

impl DrawableColorTester {
    fn new(drawable: &Drawable, filter_type: i32) -> Result<Self, CallbackFailure> {
        let mut target = drawable.clone();
        if target.is_layer_drawable()? {
            let count = target.layer_count()?;
            if count > 0 {
                if let Some(first) = target.layer_drawable(0)? {
                    target = first;
                }
            }
        }
        if let Some(color) = target.color_drawable_color()? {
            return Ok(Self(ColorTesterImpl::Single(color as i32)));
        }
        let mut w = target.intrinsic_width()?;
        let mut h = target.intrinsic_height()?;
        if w <= 0 || h <= 0 {
            w = MAX_BITMAP_SIZE;
            h = MAX_BITMAP_SIZE;
        } else {
            let mut scale = 1.0_f32;
            if w > MAX_BITMAP_SIZE || h > MAX_BITMAP_SIZE {
                scale = (MAX_BITMAP_SIZE as f32 / w as f32).min(MAX_BITMAP_SIZE as f32 / h as f32);
            }
            w = ((w as f32 * scale) as i32).max(1);
            h = ((h as f32 * scale) as i32).max(1);
        }
        let bitmap = Bitmap::create(w, h, Some(BitmapConfig::Argb8888))?;
        let canvas = Canvas::with_bitmap(Some(&bitmap))?;
        target.set_bounds([0, 0, w, h])?;
        target.draw(&canvas)?;
        let result = run_alpha_filter_palette(&bitmap, filter_type);
        let _ = bitmap.recycle();
        let (swatches, dominant, pass_filter_ratio) = result?;
        Ok(Self(ColorTesterImpl::Complex {
            swatches,
            dominant,
            pass_filter_ratio,
        }))
    }

    fn pass_filter_ratio(&self) -> f32 {
        match &self.0 {
            ColorTesterImpl::Single(c) => (((*c as u32) >> 24) & 0xff) as f32 / 255.0,
            ColorTesterImpl::Complex {
                pass_filter_ratio, ..
            } => *pass_filter_ratio,
        }
    }

    fn is_complex_color(&self) -> bool {
        match &self.0 {
            ColorTesterImpl::Single(_) => false,
            ColorTesterImpl::Complex { swatches, .. } => swatches.len() > 1,
        }
    }

    fn dominant_color(&self) -> i32 {
        match &self.0 {
            ColorTesterImpl::Single(c) => *c,
            ColorTesterImpl::Complex { dominant, .. } => {
                dominant.map_or(0xff00_0000_u32 as i32, |s| s.color)
            }
        }
    }

    fn is_grayscale(&self) -> bool {
        match &self.0 {
            ColorTesterImpl::Single(c) => is_color_grayscale(*c),
            ColorTesterImpl::Complex { swatches, .. } => {
                swatches.iter().all(|s| is_color_grayscale(s.color))
            }
        }
    }
}

fn is_color_grayscale(color: i32) -> bool {
    let r = (color >> 16) & 0xff;
    let g = (color >> 8) & 0xff;
    let b = color & 0xff;
    r == g && g == b
}

struct AlphaFilterQuantizer {
    inner: Reference,
    filter_type: i32,
    pass_filter_ratio: Mutex<f32>,
    had_pixels: Mutex<bool>,
}

// API: M:com.android.internal.graphics.palette.Quantizer#quantize(int[],int)
unsafe extern "C" fn alpha_filter_quantize(
    object: *const c_void,
    pixels: *const i32,
    length: usize,
    max_colors: i32,
) -> *mut c_void {
    let q = &*object.cast::<AlphaFilterQuantizer>();
    *lock(&q.pass_filter_ratio) = 0.0;
    *lock(&q.had_pixels) = false;
    if length == 0 || pixels.is_null() {
        return std::ptr::null_mut();
    }
    let slice = std::slice::from_raw_parts(pixels, length);
    let predicate = |pixel: i32| -> bool {
        let alpha = (pixel as u32) & 0xff00_0000;
        match q.filter_type {
            FILTER_NON_TRANSPARENT => alpha == 0xff00_0000,
            _ => alpha != 0,
        }
    };
    let mut filtered = Vec::new();
    for &pixel in slice.iter().rev() {
        if predicate(pixel) {
            filtered.push(pixel);
        }
    }
    if filtered.is_empty() {
        return std::ptr::null_mut();
    }
    *lock(&q.pass_filter_ratio) = filtered.len() as f32 / slice.len() as f32;
    *lock(&q.had_pixels) = true;
    native_variational_kmeans_quantizer_sdk_quantize(
        &q.inner,
        filtered.as_ptr(),
        filtered.len(),
        max_colors,
    )
}

// API: M:com.android.internal.graphics.palette.Quantizer#getQuantizedColors()
unsafe extern "C" fn alpha_filter_quantized_colors(
    object: *const c_void,
    receive: SwatchReceiver,
    context: *mut c_void,
) -> *mut c_void {
    let q = &*object.cast::<AlphaFilterQuantizer>();
    if !*lock(&q.had_pixels) {
        receive(context, std::ptr::null(), 0, true);
        return std::ptr::null_mut();
    }
    native_variational_kmeans_quantizer_sdk_quantized_colors(&q.inner, receive, context)
}

fn run_alpha_filter_palette(
    bitmap: &Bitmap,
    filter_type: i32,
) -> Result<(Vec<PaletteSwatch>, Option<PaletteSwatch>, f32), CallbackFailure> {
    let mut inner = MaybeUninit::uninit();
    unsafe {
        native_variational_kmeans_quantizer_sdk_new(inner.as_mut_ptr());
    }
    let inner = unsafe { inner.assume_init() };
    let filter = AlphaFilterQuantizer {
        inner,
        filter_type,
        pass_filter_ratio: Mutex::new(0.0),
        had_pixels: Mutex::new(false),
    };
    let callbacks = QuantizerCallbacks {
        object: (&filter as *const AlphaFilterQuantizer).cast(),
        quantize: alpha_filter_quantize,
        quantized_colors: alpha_filter_quantized_colors,
    };
    struct CollectOutput {
        swatches: Vec<PaletteSwatch>,
        dominant: Option<PaletteSwatch>,
    }
    // API: M:com.android.internal.graphics.palette.Palette.Builder#generate()
    unsafe extern "C" fn receive_palette(
        context: *mut c_void,
        data: *const PaletteSwatch,
        length: usize,
        dominant_idx: usize,
    ) {
        let out = &mut *context.cast::<CollectOutput>();
        if length > 0 && !data.is_null() {
            out.swatches = std::slice::from_raw_parts(data, length).to_vec();
            if dominant_idx < out.swatches.len() {
                out.dominant = Some(out.swatches[dominant_idx]);
            }
        }
    }
    let mut collected = CollectOutput {
        swatches: Vec::new(),
        dominant: None,
    };
    check_ffi(unsafe {
        native_palette_sdk_generate(
            bitmap.as_reference(),
            5,
            &callbacks,
            receive_palette,
            (&mut collected as *mut CollectOutput).cast(),
        )
    })?;
    let ratio = *lock(&filter.pass_filter_ratio);
    Ok((collected.swatches, collected.dominant, ratio))
}

// ---------------------------------------------------------------------------
// ColorCache
// ---------------------------------------------------------------------------

// This original static nested subclass has no enclosing ContentDrawer backedge.
// The same ColorCache fields are retained by the real escaping receiver record.
struct ColorCache {
    map: OnceCell<Mutex<ArrayMap<Vec<u16>, Colors>>>,
    receiver: NativeBroadcastReceiverObject,
    source: SourceBinding,
}

#[derive(Default)]
struct Colors {
    window: [Option<WindowColor>; 2],
    icon: [Option<IconColor>; 2],
}

#[derive(Clone, Copy)]
struct WindowColor {
    hash: i32,
    reuse_count: i32,
    background: i32,
}

#[derive(Clone, Copy)]
struct IconColor {
    hash: i32,
    reuse_count: i32,
    foreground: i32,
    background: i32,
    background_complex: bool,
    background_grayscale: bool,
    foreground_non_translucent_ratio: f32,
}

struct ColorReceiver(Weak<ColorCache>);
struct RegistrationRoot {
    _cache: Arc<ColorCache>,
    // Last: keep image code alive through cache/map/receiver foreign release.
    _source: Reference,
}

impl ColorCache {
    fn new(
        context: &InwardApplicationContext,
        handler: &Handler,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        // Original BroadcastReceiver superclass before mColorMap initializer.
        let cache = Arc::new_cyclic(|same| Self {
            map: OnceCell::new(),
            receiver: NativeBroadcastReceiverObject::new_with_source(
                "com.android.wm.shell.startingsurface.SplashscreenContentDrawer$ColorCache",
                Box::new(ColorReceiver(same.clone())),
                Some(source.reference()),
            ),
            source,
        });
        {
            let map = Mutex::new(ArrayMap::new());
            assert!(
                cache.map.set(map).is_ok(),
                "original ColorCache final map assignment once"
            );
            let mut filter = IntentFilter::default();
            filter.add_action("android.intent.action.PACKAGE_REMOVED");
            filter.add_data_scheme("package");
            let app = context.rooted()?;
            Context::from_borrowed(app.as_abi())
                .register_receiver_for_all_users(
                    &cache.receiver,
                    ReceiverRegistrationSpec {
                        filter,
                        required_permission: None,
                        flags: 0,
                    },
                    Some(handler),
                )
                .map(drop)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        Ok(cache)
    }

    fn get_window_color(
        &self,
        package_name: &[u16],
        config_hash: i32,
        window_bg_color: i32,
        window_bg_res_id: i32,
        supplier: impl FnOnce() -> Result<i32, CallbackFailure>,
    ) -> Result<i32, CallbackFailure> {
        let mut hash = 31_i32.wrapping_mul(config_hash).wrapping_add(window_bg_color);
        hash = 31_i32.wrapping_mul(hash).wrapping_add(window_bg_res_id);
        let key = package_name.to_vec();
        {
            let map = self.map.get().expect("ColorCache map initialized");
            let mut guard = lock(map);
            if let Some(colors) = guard.get_mut(&key) {
                for slot in colors.window.iter_mut().flatten() {
                    if slot.hash == hash {
                        slot.reuse_count = slot.reuse_count.wrapping_add(1);
                        return Ok(slot.background);
                    }
                }
            }
        }
        let background = supplier()?;
        let map = self.map.get().expect("ColorCache map initialized");
        let mut guard = lock(map);
        if guard.get(&key).is_none() {
            guard.insert(key.clone(), Colors::default());
        }
        let colors = guard.get_mut(&key).unwrap();
        let target_idx = match (&colors.window[0], &colors.window[1]) {
            (None, _) => 0,
            (_, None) => 1,
            (Some(a), Some(b)) => {
                if a.reuse_count <= b.reuse_count {
                    0
                } else {
                    1
                }
            }
        };
        colors.window[target_idx] = Some(WindowColor {
            hash,
            reuse_count: 0,
            background,
        });
        Ok(background)
    }

    fn get_icon_color(
        &self,
        package_name: &[u16],
        icon_res_id: i32,
        config_hash: i32,
        fg_supplier: impl FnOnce() -> Result<DrawableColorTester, CallbackFailure>,
        bg_supplier: impl FnOnce() -> Result<DrawableColorTester, CallbackFailure>,
    ) -> Result<IconColor, CallbackFailure> {
        let hash = 31_i32.wrapping_mul(icon_res_id).wrapping_add(config_hash);
        let key = package_name.to_vec();
        {
            let map = self.map.get().expect("ColorCache map initialized");
            let mut guard = lock(map);
            if let Some(colors) = guard.get_mut(&key) {
                for slot in colors.icon.iter_mut().flatten() {
                    if slot.hash == hash {
                        slot.reuse_count = slot.reuse_count.wrapping_add(1);
                        return Ok(*slot);
                    }
                }
            }
        }
        let fg_tester = fg_supplier()?;
        let bg_tester = bg_supplier()?;
        let entry = IconColor {
            hash,
            reuse_count: 0,
            foreground: fg_tester.dominant_color(),
            background: bg_tester.dominant_color(),
            background_complex: bg_tester.is_complex_color(),
            background_grayscale: bg_tester.is_grayscale(),
            foreground_non_translucent_ratio: fg_tester.pass_filter_ratio(),
        };
        let map = self.map.get().expect("ColorCache map initialized");
        let mut guard = lock(map);
        if guard.get(&key).is_none() {
            guard.insert(key.clone(), Colors::default());
        }
        let colors = guard.get_mut(&key).unwrap();
        let target_idx = match (&colors.icon[0], &colors.icon[1]) {
            (None, _) => 0,
            (_, None) => 1,
            (Some(a), Some(b)) => {
                if a.reuse_count <= b.reuse_count {
                    0
                } else {
                    1
                }
            }
        };
        colors.icon[target_idx] = Some(entry);
        Ok(entry)
    }
}

impl NativeBroadcastReceiver for ColorReceiver {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        let cache = self.0.upgrade().ok_or_else(retired_source)?;
        let source = cache.source.rooted().ok_or_else(retired_source)?;
        let root = Arc::new(RegistrationRoot {
            _cache: cache,
            _source: source,
        });
        Ok(Some(unsafe { Reference::from_raw_parts(
            Arc::into_raw(root).cast(),
            retain,
            release,
        ) }))
    }
    fn on_receive(
        &self,
        _receiver: &NativeBroadcastReceiverObject,
        _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _outer: &Reference,
    ) -> Result<(), ReceiverCallbackError> {
        let _same_cache = self
            .0
            .upgrade()
            .ok_or_else(|| ReceiverCallbackError::Original(retired_source()))?;
        Err(ReceiverCallbackError::Diagnostic(
            "NativeBoundary: ColorCache PACKAGE_REMOVED original Intent.getData/Uri capability is not paired".into(),
        ))
    }
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RegistrationRoot>());
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RegistrationRoot>()));
}
fn retired_source() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: splash drawer original Application source was retired",
    ))
}
