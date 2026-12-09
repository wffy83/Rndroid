// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherAppState constructors, registrations and explicit close.
//! The already initialized IDP class-static slot owns mIDP; its original
//! strong change listener owns this SAME AppState even if a later constructor
//! statement throws before INSTANCE is assigned. Only the reverse mIDP edge is
//! inward. Public/registered/queued calls retain the original Application.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::util::trace_helper::allow_ipcs;
use crate::{app_filter::AppFilter, invariant_device_profile::{InvariantDeviceProfile, OnIdpChangeListener},
    icons::{icon_cache::IconCache, launcher_icon_provider::{IconChangeListener, LauncherIconProvider},
        launcher_icons::LauncherIcons}, launcher_model::LauncherModel,
    util::{runnable_list::RunnableList, settings_cache::{OnChangeListener, SettingsCache},
        simple_broadcast_receiver::SimpleBroadcastReceiver}};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, LauncherCallback};
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::{NativeSharedPreferences, OnSharedPreferenceChange, PreferenceChangeListener};
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};

type Termination = Box<dyn Fn() -> Result<(), CallbackFailure> + Send>;
#[derive(Default)]
struct Constructed {
    idp: Option<Weak<InvariantDeviceProfile>>,
    icon_provider: Option<Arc<LauncherIconProvider>>,
    icon_cache: Option<Arc<IconCache>>,
    model: Option<Arc<LauncherModel>>,
    launcher_callback: Option<LauncherCallback>,
}
pub struct LauncherAppState {
    context: InwardApplicationContext,
    fields: Mutex<Constructed>,
    on_terminate: RunnableList<Termination>,
    // The same RemoteViews retentions and synchronized cache monitor.
    cached_remote_views: Mutex<BTreeMap<i32, SharedReference>>,
    cached_remote_views_monitor: native_monitor_client::Monitor,
}
impl LauncherAppState {
    pub(crate) fn with_cached_remote_views<T>(&self, operation: impl FnOnce() -> T) -> T {
        let _monitor = self.cached_remote_views_monitor.enter();
        operation()
    }

    pub(crate) fn remove_cached_remote_view(&self, widget_id: i32) {
        self.with_cached_remote_views(|| {
            let retired = lock(&self.cached_remote_views).remove(&widget_id);
            drop(retired);
        });
    }
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let _application = context.rooted()?;
        let this = Self::new_with_icon_cache(context, Some(&"app_icons.db".to_utf16_vec()))?;
        native_log_output::verbose_nullable(native_log_output::MAIN,
            Some(&"Launcher".to_utf16_vec()),
            Some(&"LauncherAppState initiated".to_utf16_vec()))?;
        // Preconditions.assertUIThread is guarded by the real release product's
        // IS_STUDIO_BUILD=false. It does not read/start MODEL_EXECUTOR here.
        this.invariant_device_profile().add_on_change_listener(Some(Arc::new(
            IdpListener(this.clone()))))?;
        let application = this.context.rooted()?;
        let context = Context::from(&application);
        let callback = this.model().launcher_callback()?;
        // Keep the original callback identity even if the register IPC throws.
        lock(&this.fields).launcher_callback = Some(callback.clone());
        context.launcher_apps()?.register_callback(Some(&callback), None,
            this.context.source_binding())?;
        let model = this.model();
        let receiver = SimpleBroadcastReceiver::new(Arc::downgrade(&model),
            LauncherModel::on_broadcast_intent, this.context.source_binding());
        receiver.bind_source(this.context.source_binding())?;
        receiver.register(&context, &["android.intent.action.LOCALE_CHANGED",
            "android.intent.action.MANAGED_PROFILE_AVAILABLE",
            "android.intent.action.MANAGED_PROFILE_UNAVAILABLE",
            "android.intent.action.MANAGED_PROFILE_UNLOCKED",
            "android.intent.action.PROFILE_INACCESSIBLE",
            "android.app.action.DEVICE_POLICY_RESOURCE_UPDATED"])?;
        // The original studio-only extra registration is not selected by this
        // build. This callback closes the SAME receiver, not a replacement.
        let inward = this.context.clone();
        this.on_terminate.add(Some(Box::new(move || {
            let application = inward.rooted()?;
            receiver.unregister_receiver(&Context::from(&application))
        })))?;
        let model = this.model();
        let user_change = crate::image::class_fields()?.user_cache(&this.context)?
            .add_user_change_listener(Some(Arc::new(move || model.force_reload())))?;
        // The termination runnable owns the registration until it runs.
        this.on_terminate.add(Some(Box::new(move || user_change.close())))?;
        let after_unlock = this.clone();
        crate::image::class_fields()?.locked_user_state(&this.context)?
            .run_on_user_unlocked(Box::new(move || after_unlock.on_user_unlocked()))?;
        let settings = SettingsCache::get(&this.context)?;
        // This adapter is inward to AppState, already strongly held by the
        // original IDP listener above (also on constructor failure). The list
        // still owns its actual listener object strongly; no weak registration.
        let listener: Arc<dyn OnChangeListener> = Arc::new(NotificationSettingsListener(
            Arc::downgrade(&this)));
        let uri = SettingsCache::notification_badging_uri()?;
        settings.register(&uri, listener.clone())?;
        this.on_notification_settings_changed(settings.value(&uri, 1)?)?;
        this.on_terminate.add(Some(Box::new(move || settings.unregister(&uri, &listener))))?;
        Ok(this)
    }

    pub fn new_with_icon_cache(context: InwardApplicationContext, file: Option<&[u16]>)
        -> Result<Arc<Self>, CallbackFailure> {
        let _application = context.rooted()?;
        // The Java object exists while its final fields are assigned. Keeping
        // these slots preserves that ordered constructor prefix; it is NOT an
        // early INSTANCE publication or a second readiness/cache protocol.
        let on_terminate=RunnableList::default();
        let cached_remote_views = Mutex::new(BTreeMap::new());
        let this = Arc::new(Self { context: context.clone(), fields: Mutex::new(Constructed::default()),
            on_terminate,cached_remote_views,cached_remote_views_monitor:native_monitor_client::Monitor::new() });
        let idp = allow_ipcs("LauncherAppState.InvariantDeviceProfile", || {
            crate::image::class_fields()?.invariant_device_profile(&context)
        })?;
        lock(&this.fields).idp = Some(Arc::downgrade(&idp));
        let provider = allow_ipcs("LauncherAppState.IconProvider", || {
            LauncherIconProvider::new(context.clone())
        })?;
        lock(&this.fields).icon_provider = Some(provider.clone());
        let cache = allow_ipcs("LauncherAppState.IconCache", || {
            IconCache::new(context.clone(), &idp, file, provider)
        })?;
        lock(&this.fields).icon_cache = Some(cache.clone());
        let model = allow_ipcs("LauncherAppState.LauncherModel", || {
            LauncherModel::new(context.clone(), Arc::downgrade(&this), cache.clone(),
                AppFilter::new(&context)?, file.is_some())
        })?;
        lock(&this.fields).model = Some(model);
        this.on_terminate.add(Some(Box::new(move || cache.close())))?;
        Ok(this)
    }
    pub fn get(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        crate::image::class_fields()?.launcher_app_state(context)
    }
    pub fn application_context(&self) -> &InwardApplicationContext { &self.context }
    pub fn invariant_device_profile(&self) -> Arc<InvariantDeviceProfile> {
        lock(&self.fields).idp.as_ref().expect("original mIDP has been assigned")
            .upgrade().expect("same Application/class-static IDP outlives the outward AppState source")
    }
    pub fn icon_provider(&self) -> Arc<LauncherIconProvider> {
        lock(&self.fields).icon_provider.clone().expect("original mIconProvider assigned")
    }
    pub fn icon_cache(&self) -> Arc<IconCache> {
        lock(&self.fields).icon_cache.clone().expect("original mIconCache assigned")
    }
    pub fn model(&self) -> Arc<LauncherModel> {
        lock(&self.fields).model.clone().expect("original mModel assigned")
    }
    pub fn executors(&self) -> Result<Arc<crate::util::executors::Executors>, CallbackFailure> {
        crate::image::class_fields()?.executors(&self.context)
    }
    pub fn item_install_queue(&self) -> Result<Arc<crate::model::item_install_queue::ItemInstallQueue>, CallbackFailure> {
        crate::model::item_install_queue::ItemInstallQueue::get(&self.context)
    }
    fn on_user_unlocked(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _application = self.context.rooted()?;
        crate::widget::custom::custom_widget_manager::CustomWidgetManager::get(&self.context)?
            .set_widget_refresh_callback(Some(self.model().widgets_refresh_callback()));
        let observer = Arc::new(IconObserver { app: Arc::downgrade(self) });
        let tracker = self.icon_provider().register_icon_change_listener(observer.clone(),
            self.executors()?.model.handler())?;
        self.on_terminate.add(Some(Box::new(move || tracker.close())))?;
        let queued = observer.clone();
        let application = self.context.rooted()?;
        let source = application.shared_application_reference();
        self.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move ||
            queued.verify_icon_changed()), &source)?;
        let prefs = crate::image::class_fields()?.launcher_prefs(&self.context)?;
        let listener = observer.preference_listener();
        prefs.add_listener(&listener, &[&crate::launcher_prefs::THEMED_ICONS])?;
        self.on_terminate.add(Some(Box::new(move || prefs.remove_listener(&listener,
            &[&crate::launcher_prefs::THEMED_ICONS]))))?;
        let tracker = crate::pm::install_session_helper::InstallSessionHelper::get(&self.context)?
            .register_install_tracker(&self.model())?;
        self.on_terminate.add(Some(Box::new(move || tracker.unregister())))
    }
    fn on_notification_settings_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let _application = self.context.rooted()?;
        if enabled {
            let context = self.context.rooted()?;
            let package = Context::from_borrowed(context.as_abi()).package_name().to_utf16_vec();
            let component = native_component_name_sdk::ComponentName::new(Some(&package),
                Some(&"com.android.launcher3.notification.NotificationListener".to_utf16_vec()))?;
            native_notification_assistant_sdk::request_rebind(Some(&component))?;
        }
        Ok(())
    }
    fn refresh_and_reload_launcher(&self) -> Result<(), CallbackFailure> {
        let _application = self.context.rooted()?;
        LauncherIcons::clear_pool()?;
        let idp = self.invariant_device_profile();
        let dpi = idp.fields().fill_res_icon_dpi;
        let size = idp.fields().icon_bitmap_size;
        self.icon_cache().update_icon_params(dpi, size)?;
        self.model().force_reload()
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        self.model().destroy()?;
        let callback = lock(&self.fields).launcher_callback.clone();
        Context::from(&application).launcher_apps()?
            .unregister_callback(callback.as_ref())?;
        crate::widget::custom::custom_widget_manager::CustomWidgetManager::get(&self.context)?
            .set_widget_refresh_callback(None);
        self.on_terminate.execute_all_and_destroy()
    }
}
struct IdpListener(Arc<LauncherAppState>);
impl OnIdpChangeListener for IdpListener {
    fn on_idp_changed(&self, changed: bool) -> Result<(), CallbackFailure> {
        let _application = self.0.context.rooted()?;
        if changed { self.0.refresh_and_reload_launcher()?; }
        Ok(())
    }
}
struct NotificationSettingsListener(Weak<LauncherAppState>);
impl OnChangeListener for NotificationSettingsListener {
    fn on_settings_changed(&self, value: bool) -> Result<(), CallbackFailure> {
        self.0.upgrade().expect("IDP's same strong AppState listener and observer Application source")
            .on_notification_settings_changed(value)
    }
}
struct IconObserver { app: Weak<LauncherAppState> }
impl IconObserver {
    fn app(&self) -> Arc<LauncherAppState> {
        self.app.upgrade().expect("original IDP listener and published observer source hold this AppState")
    }
    fn verify_icon_changed(&self) -> Result<(), CallbackFailure> {
        let app = self.app();
        let _application = app.context.rooted()?;
        let state = app.icon_provider().get_system_icon_state()?;
        let stored = crate::image::class_fields()?.launcher_prefs(&app.context)?
            .get(&crate::launcher_prefs::ICON_STATE)?;
        if stored.as_deref().map(|value| value.to_utf16_vec()).as_deref()
            != Some(state.as_slice()) { self.on_system_icon_state_changed(&state)?; }
        Ok(())
    }
    fn preference_listener(self: &Arc<Self>) -> Arc<crate::launcher_prefs::PreferenceListener> {
        let app = self.app();
        crate::launcher_prefs::PreferenceListener::new(PreferenceChangeListener::for_application_with_owner(
            self, app.context.source_binding(), self.app.clone(),
        ))
    }
}
impl OnSharedPreferenceChange for IconObserver {
    fn on_shared_preference_changed(self: &Arc<Self>, _preferences: &NativeSharedPreferences,
        key: Option<&str>) -> Result<(), CallbackFailure> {
        if key == Some("themed_icons") {
            let app = self.app();
            let enabled = crate::image::class_fields()?.launcher_prefs(&app.context)?
                .get(&crate::launcher_prefs::THEMED_ICONS)?;
            app.icon_provider().set_icon_theme_supported(enabled)?;
            self.verify_icon_changed()?;
        }
        Ok(())
    }
}
impl IconChangeListener for IconObserver {
    fn original_root(&self) -> Result<Reference, CallbackFailure> {
        let app = self.app();
        let application = app.context.rooted()?.application_reference();
        Ok(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(PublishedApp { _app: app, _application: application })).cast(),
            retain_app, release_app ) })
    }
    fn on_app_icon_changed(&self, package: &[u16], user: i32) -> Result<(), CallbackFailure> {
        let app = self.app();
        let _application = app.context.rooted()?;
        app.model().on_app_icon_changed(package, user)
    }
    fn on_system_icon_state_changed(&self, state: &[u16]) -> Result<(), CallbackFailure> {
        let app = self.app();
        let _application = app.context.rooted()?;
        crate::graphics::icon_shape::IconShape::init(&app.context)?;
        app.refresh_and_reload_launcher()?;
        let value = String::from_utf16(state).map_err(CallbackFailure::new)?;
        crate::image::class_fields()?.launcher_prefs(&app.context)?
            .put(&crate::launcher_prefs::ICON_STATE, Some(value))
    }
}
struct PublishedApp {
    _app: Arc<LauncherAppState>,
    // LAST: APP owner fields and all release calls return before the full source.
    _application: Reference,
}
// API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
unsafe extern "C" fn retain_app(data: *const c_void) { unsafe { Arc::increment_strong_count(data.cast::<PublishedApp>()) }; }
// API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
unsafe extern "C" fn release_app(data: *const c_void) { drop(unsafe { Arc::from_raw(data.cast::<PublishedApp>()) }); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
