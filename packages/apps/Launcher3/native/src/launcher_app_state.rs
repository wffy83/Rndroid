// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher class-static original MainThreadInitializedObject fields.
//! The default Application image component owns these lazy slots; no Android
//! Application subclass, process registry or independent ready state is created.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod state;
pub use state::LauncherAppState;

use crate::{invariant_device_profile::InvariantDeviceProfile, launcher_prefs::LauncherPrefs,
    pm::user_cache::UserCache,
    util::{display_controller::DisplayController, executors::Executors,
        window::window_manager_proxy::WindowManagerProxy,
        main_thread_initialized_object::MainThreadInitializedObject}};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::{config::feature_flags::FeatureFlags, uioverrides::flags::flags_factory::FlagsFactory};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

pub struct LauncherClassFields {
    idp: Arc<MainThreadInitializedObject<InvariantDeviceProfile>>,
    app_state: Arc<MainThreadInitializedObject<LauncherAppState>>,
    user_cache: Arc<MainThreadInitializedObject<UserCache>>,
    display_controller: Arc<MainThreadInitializedObject<DisplayController>>,
    window_manager_proxy: Arc<MainThreadInitializedObject<WindowManagerProxy>>,
    launcher_prefs: Arc<MainThreadInitializedObject<LauncherPrefs>>,
    boot_aware_startup_data: AtomicBool,
    feature_flags_initialization: Monitor,
    feature_flags: Mutex<Option<Arc<FeatureFlags>>>,
    flags_factory_initialization: Monitor,
    flags_factory: Mutex<Option<Arc<FlagsFactory>>>,
    screen_on_tracker: Arc<MainThreadInitializedObject<crate::util::screen_on_tracker::ScreenOnTracker>>,
    rotation_touch_helper: Arc<MainThreadInitializedObject<crate::quickstep::rotation_touch_helper::RotationTouchHelper>>,
    executors_initialization: Monitor,
    executors: Mutex<Option<Arc<Executors>>>,
    icon_provider_initialization: Monitor,
    icon_provider_statics: Mutex<Option<crate::icons::icon_provider::IconProviderStatics>>,
    bitmap_info_initialization: Monitor,
    bitmap_info_low_res: Mutex<Option<Arc<crate::icons::bitmap_info::BitmapInfo>>>,
    utilities_initialization: Monitor,
    utilities: Mutex<Option<Arc<crate::utilities::Utilities>>>,
    transient_taskbar_for_tests: AtomicBool,
    locked_user_state: Arc<MainThreadInitializedObject<crate::util::locked_user_state::LockedUserState>>,
    file_log_initialization: Monitor,
    file_log: Mutex<Option<Arc<crate::logging::file_log::FileLogClass>>>,
    launcher_icons_pool: crate::icons::launcher_icons::LauncherIconsPool,
    icon_shape: Mutex<Option<Arc<crate::graphics::icon_shape::IconShape>>>,
    icon_normalization_scale: Mutex<f32>,
    install_session_helper: Arc<MainThreadInitializedObject<crate::pm::install_session_helper::InstallSessionHelper>>,
    settings_cache: Arc<MainThreadInitializedObject<crate::util::settings_cache::SettingsCache>>,
    settings_cache_initialization: Monitor,
    settings_cache_statics: Mutex<Option<Arc<crate::util::settings_cache::SettingsCacheStatics>>>,
    launcher_atom_default_container_info: Mutex<Option<Arc<crate::logger::launcher_atom::ContainerInfo>>>,
    icon_update_token: Mutex<Option<Arc<crate::icons::icon_cache_update_handler::IconUpdateToken>>>,
    widget_sections: crate::widget::widget_sections::WidgetSectionsStatics,
    plugin_manager_wrapper: Arc<MainThreadInitializedObject<crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper>>,
    custom_widget_manager: Arc<MainThreadInitializedObject<crate::widget::custom::custom_widget_manager::CustomWidgetManager>>,
    plugin_pre_handler_initialization: Monitor,
    plugin_pre_handler_manager: Mutex<Option<Arc<native_systemui_shared::uncaught_exception_pre_handler_manager::UncaughtExceptionPreHandlerManager>>>,
    stats_log_compat_initialization: Monitor,
    stats_log_compat: Mutex<Option<Arc<crate::logging::stats_log_compat_manager::StatsLogCompatFields>>>,
    item_info_initialization: Monitor,
    item_info_kids_mode: Mutex<Option<Arc<native_context_sdk::ContentUri>>>,
    item_install_queue:Arc<MainThreadInitializedObject<crate::model::item_install_queue::ItemInstallQueue>>,
}

impl Default for LauncherClassFields {
    fn default() -> Self { Self::new() }
}
impl LauncherClassFields {
    /// Only empty original static fields. Context/Resources/receivers/threads
    /// are not touched while the image's default Application is being made.
    pub fn new() -> Self {
        Self {
            idp: Arc::new(MainThreadInitializedObject::new(InvariantDeviceProfile::new)),
            app_state: Arc::new(MainThreadInitializedObject::new(LauncherAppState::new)),
            user_cache: Arc::new(MainThreadInitializedObject::new(create_user_cache)),
            display_controller: Arc::new(MainThreadInitializedObject::new(DisplayController::new)),
            window_manager_proxy: Arc::new(MainThreadInitializedObject::new(WindowManagerProxy::new)),
            launcher_prefs: Arc::new(MainThreadInitializedObject::new(LauncherPrefs::new)),
            boot_aware_startup_data: AtomicBool::new(false),
            feature_flags_initialization: Monitor::new(), feature_flags: Mutex::new(None),
            flags_factory_initialization: Monitor::new(), flags_factory: Mutex::new(None),
            screen_on_tracker: Arc::new(MainThreadInitializedObject::new(
                crate::util::screen_on_tracker::ScreenOnTracker::new)),
            rotation_touch_helper:Arc::new(MainThreadInitializedObject::new(
                crate::quickstep::rotation_touch_helper::RotationTouchHelper::new)),
            executors_initialization: Monitor::new(), executors: Mutex::new(None),
            icon_provider_initialization: Monitor::new(), icon_provider_statics: Mutex::new(None),
            bitmap_info_initialization: Monitor::new(), bitmap_info_low_res: Mutex::new(None),
            utilities_initialization: Monitor::new(), utilities: Mutex::new(None),
            transient_taskbar_for_tests: AtomicBool::new(false),
            locked_user_state: Arc::new(MainThreadInitializedObject::new(
                crate::util::locked_user_state::LockedUserState::new)),
            file_log_initialization: Monitor::new(), file_log: Mutex::new(None),
            launcher_icons_pool: crate::icons::launcher_icons::LauncherIconsPool::new(),
            icon_shape: Mutex::new(None),
            icon_normalization_scale: Mutex::new(crate::icons::icon_normalizer::ICON_VISIBLE_AREA_FACTOR),
            install_session_helper: Arc::new(MainThreadInitializedObject::new(
                crate::pm::install_session_helper::InstallSessionHelper::new)),
            settings_cache: Arc::new(MainThreadInitializedObject::new(crate::util::settings_cache::SettingsCache::new)),
            settings_cache_initialization: Monitor::new(), settings_cache_statics: Mutex::new(None),
            launcher_atom_default_container_info: Mutex::new(None),
            icon_update_token: Mutex::new(None),
            widget_sections: crate::widget::widget_sections::WidgetSectionsStatics::new(),
            plugin_manager_wrapper: Arc::new(MainThreadInitializedObject::new(
                crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper::new)),
            custom_widget_manager: Arc::new(MainThreadInitializedObject::new(
                crate::widget::custom::custom_widget_manager::CustomWidgetManager::new)),
            plugin_pre_handler_initialization: Monitor::new(), plugin_pre_handler_manager: Mutex::new(None),
            stats_log_compat_initialization: Monitor::new(), stats_log_compat: Mutex::new(None),
            item_info_initialization: Monitor::new(), item_info_kids_mode: Mutex::new(None),
            item_install_queue:Arc::new(MainThreadInitializedObject::new(crate::model::item_install_queue::ItemInstallQueue::new)),
        }
    }

    pub fn invariant_device_profile(&self, context: &InwardApplicationContext)
        -> Result<Arc<InvariantDeviceProfile>, CallbackFailure> { self.idp.get(context) }
    pub(crate) fn item_install_queue(&self,context:&InwardApplicationContext)
        ->Result<Arc<crate::model::item_install_queue::ItemInstallQueue>,CallbackFailure>{self.item_install_queue.get(context)}

    pub(crate) fn icon_update_token(&self)->Arc<crate::icons::icon_cache_update_handler::IconUpdateToken>{
        self.icon_update_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(crate::icons::icon_cache_update_handler::IconUpdateToken::new).clone()
    }

    pub(crate) fn launcher_icons_pool(&self) -> &crate::icons::launcher_icons::LauncherIconsPool {
        &self.launcher_icons_pool
    }
    pub(crate) fn widget_sections_fields(&self) -> &crate::widget::widget_sections::WidgetSectionsStatics {
        &self.widget_sections
    }
    pub(crate) fn stats_log_compat_fields(&self, _context: &InwardApplicationContext)
        -> Result<Arc<crate::logging::stats_log_compat_manager::StatsLogCompatFields>, CallbackFailure> {
        let _initialization = self.stats_log_compat_initialization.enter();
        if let Some(fields) = self.stats_log_compat.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(fields); }
        let fields = Arc::new(crate::logging::stats_log_compat_manager::StatsLogCompatFields::new()?);
        let retired = self.stats_log_compat.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(fields.clone());
        drop(retired);
        Ok(fields)
    }
    pub(crate) fn item_info_kids_mode_uri(&self)
        -> Result<Arc<native_context_sdk::ContentUri>, CallbackFailure> {
        let _initialization = self.item_info_initialization.enter();
        if let Some(uri) = self.item_info_kids_mode.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(uri); }
        let original = native_settings_app_sdk::secure_uri_for("nav_bar_kids_mode");
        let uri = Arc::new(native_context_sdk::ContentUri::from_uri(&original)
            .map_err(native_context_sdk::Error::into_callback_failure)?);
        let retired = self.item_info_kids_mode.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(uri.clone());
        drop(retired);
        Ok(uri)
    }
    pub(crate) fn settings_cache_no_create(&self) -> Option<Arc<crate::util::settings_cache::SettingsCache>> {
        self.settings_cache.get_no_create()
    }
    pub(crate) fn plugin_pre_handler_manager(&self)
        ->Result<Arc<native_systemui_shared::uncaught_exception_pre_handler_manager::UncaughtExceptionPreHandlerManager>,CallbackFailure>{
        let _initialization=self.plugin_pre_handler_initialization.enter();
        if let Some(value)=self.plugin_pre_handler_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        // Keep the original class initialization monitor, but no static-field
        // storage borrow across Core construction, source retention, or CF.
        let value=native_systemui_shared::uncaught_exception_pre_handler_manager::UncaughtExceptionPreHandlerManager::new()?;
        let retired=self.plugin_pre_handler_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }
    pub fn plugin_manager_wrapper(&self,context:&InwardApplicationContext)
        ->Result<Arc<crate::uioverrides::plugins::plugin_manager_wrapper::PluginManagerWrapper>,CallbackFailure>{
        // Original PluginManagerWrapper class initialization completes its
        // static manager field BEFORE any constructor registers Thread's root.
        self.plugin_pre_handler_manager()?;
        self.plugin_manager_wrapper.get(context)
    }
    pub fn custom_widget_manager(&self,context:&InwardApplicationContext)
        ->Result<Arc<crate::widget::custom::custom_widget_manager::CustomWidgetManager>,CallbackFailure>{
        self.custom_widget_manager.get(context)
    }
    /// Same original IconShape static fields, owned/updated by its original
    /// APP class. No second UI/Factory copy or class-selector cache is created.
    pub(crate) fn icon_shape_fields(&self) -> (
        &Mutex<Option<Arc<crate::graphics::icon_shape::IconShape>>>, &Mutex<f32>) {
        (&self.icon_shape, &self.icon_normalization_scale)
    }

    pub fn launcher_app_state(&self, context: &InwardApplicationContext)
        -> Result<Arc<LauncherAppState>, CallbackFailure> {
        let value=self.app_state.get(context)?;
        Ok(value)
    }

    pub(crate) fn launcher_atom_default_container_info(&self)->Arc<crate::logger::launcher_atom::ContainerInfo>{
        let mut field=self.launcher_atom_default_container_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        field.get_or_insert_with(||Arc::new(crate::logger::launcher_atom::ContainerInfo::empty())).clone()
    }

    pub fn install_session_helper(&self, context: &InwardApplicationContext)
        -> Result<Arc<crate::pm::install_session_helper::InstallSessionHelper>, CallbackFailure> {
        self.install_session_helper.get(context)
    }
    pub fn settings_cache(&self, context: &InwardApplicationContext)
        -> Result<Arc<crate::util::settings_cache::SettingsCache>, CallbackFailure> {
        self.settings_cache_statics()?;
        self.settings_cache.get(context)
    }
    pub(crate) fn settings_cache_statics(&self)
        -> Result<Arc<crate::util::settings_cache::SettingsCacheStatics>, CallbackFailure> {
        if let Some(value) = self.settings_cache_statics.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _initialization = self.settings_cache_initialization.enter();
        if let Some(value) = self.settings_cache_statics.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let value = crate::util::settings_cache::SettingsCacheStatics::new()?;
        let retired = self.settings_cache_statics.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }

    pub fn launcher_app_state_no_create(&self) -> Option<Arc<LauncherAppState>> {
        self.app_state.get_no_create()
    }

    pub fn user_cache(&self, context: &InwardApplicationContext)
        -> Result<Arc<UserCache>, CallbackFailure> {
        let value=self.user_cache.get(context)?;
        Ok(value)
    }

    pub fn display_controller(&self, context: &InwardApplicationContext)
        -> Result<Arc<DisplayController>, CallbackFailure> { self.display_controller.get(context) }

    pub fn locked_user_state(&self, context: &InwardApplicationContext)
        -> Result<Arc<crate::util::locked_user_state::LockedUserState>, CallbackFailure> {
        self.locked_user_state.get(context)
    }
    /// Same MTIO cached value; the original pre-super query must not create it.
    pub(crate) fn locked_user_state_no_create(&self)
        ->Option<Arc<crate::util::locked_user_state::LockedUserState>>{
        self.locked_user_state.get_no_create()
    }

    pub(crate) fn file_log(&self) -> Result<Arc<crate::logging::file_log::FileLogClass>, CallbackFailure> {
        if let Some(value) = self.file_log.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _class_initialization = self.file_log_initialization.enter();
        if let Some(value) = self.file_log.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        
        let value = crate::logging::file_log::FileLogClass::new()?;
        let retired = self.file_log.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }

    pub fn utilities(&self) -> Result<Arc<crate::utilities::Utilities>, CallbackFailure> {
        if let Some(value) = self.utilities.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _initialization = self.utilities_initialization.enter();
        if let Some(value) = self.utilities.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let value = crate::utilities::Utilities::new()?;
        let retired = self.utilities.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }
    pub(crate) fn transient_taskbar_for_tests(&self) -> bool {
        self.transient_taskbar_for_tests.load(Ordering::Relaxed)
    }

    pub fn window_manager_proxy(&self, context: &InwardApplicationContext)
        -> Result<Arc<WindowManagerProxy>, CallbackFailure> { self.window_manager_proxy.get(context) }

    pub fn launcher_prefs(&self, context: &InwardApplicationContext)
        -> Result<Arc<LauncherPrefs>, CallbackFailure> { self.launcher_prefs.get(context) }

    pub(crate) fn boot_aware_startup_data_enabled(&self) -> bool {
        self.boot_aware_startup_data.load(Ordering::Relaxed)
    }

    pub fn feature_flags(&self, context: &InwardApplicationContext)
        -> Result<Arc<FeatureFlags>, CallbackFailure> {
        if let Some(value) = self.feature_flags.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _initialization = self.feature_flags_initialization.enter();
        if let Some(value) = self.feature_flags.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let value = FeatureFlags::new(context)?;
        let retired = self.feature_flags.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }

    pub fn flags_factory(&self, context: &InwardApplicationContext)
        -> Result<Arc<FlagsFactory>, CallbackFailure> {
        if let Some(value) = self.flags_factory.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _initialization = self.flags_factory_initialization.enter();
        if let Some(value) = self.flags_factory.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let value = FlagsFactory::new(context)?;
        let retired = self.flags_factory.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }

    pub fn screen_on_tracker(&self, context: &InwardApplicationContext)
        -> Result<Arc<crate::util::screen_on_tracker::ScreenOnTracker>, CallbackFailure> {
        let value=self.screen_on_tracker.get(context)?;
        Ok(value)
    }
    pub fn rotation_touch_helper(&self,context:&InwardApplicationContext)
        ->Result<Arc<crate::quickstep::rotation_touch_helper::RotationTouchHelper>,CallbackFailure>{
        let value=self.rotation_touch_helper.get(context)?;
        Ok(value)
    }

    #[cfg(test)]
    pub fn set_boot_aware_startup_data_enabled(&self, enabled: bool) {
        self.boot_aware_startup_data.store(enabled, Ordering::Relaxed);
    }

    pub fn executors(&self, _context: &InwardApplicationContext)
        -> Result<Arc<Executors>, CallbackFailure> {
        self.executors_static()
    }
    /// Original static Executors class access. Its same field/monitor never
    /// reads a Context; callers must not evaluate an invented Application getter.
    pub fn executors_static(&self)->Result<Arc<Executors>,CallbackFailure>{
        if let Some(value) = self.executors.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _class_initialization = self.executors_initialization.enter();
        if let Some(value) = self.executors.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let value = Executors::new()?;
        let retired = self.executors.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(value.clone());
        drop(retired);
        Ok(value)
    }

    pub(crate) fn icon_mask_resource_id(&self) -> Result<u32, CallbackFailure> {
        Ok(self.icon_provider_statics()?.config_icon_mask_res_id)
    }
    pub(crate) fn bitmap_info_low_res(&self)
        -> Result<Arc<crate::icons::bitmap_info::BitmapInfo>, CallbackFailure> {
        if let Some(value) = self.bitmap_info_low_res.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let _class_initialization = self.bitmap_info_initialization.enter();
        if let Some(value) = self.bitmap_info_low_res.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(value); }
        let value = crate::icons::bitmap_info::BitmapInfo::initialize_low_res()?;
        let retired = self.bitmap_info_low_res.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).replace(value.clone());
        drop(retired);
        Ok(value)
    }
    pub(crate) fn icon_provider_statics(&self)
        -> Result<crate::icons::icon_provider::IconProviderStatics, CallbackFailure> {
        if let Some(value) = *self.icon_provider_statics.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner) { return Ok(value); }
        let _class_initialization = self.icon_provider_initialization.enter();
        if let Some(value) = *self.icon_provider_statics.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner) { return Ok(value); }
        let value = crate::icons::icon_provider::initialize_statics()?;
        *self.icon_provider_statics.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner) = Some(value);
        Ok(value)
    }
}

fn create_user_cache(context: InwardApplicationContext) -> Result<Arc<UserCache>, CallbackFailure> {
    let application = context.rooted()?;
    UserCache::new(application, context.source_binding())
}
