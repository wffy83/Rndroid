// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherModel as LauncherApps.Callback. The adapter has only an
//! inward relation to that SAME model; Frame publication and each MODEL task
//! independently retain its enclosing original Application through retirement.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{LauncherModel, lock};
use super::package_events::{PackageOperation, package_operation};
use native_application_abi::Reference;
use native_context_sdk::{LauncherAppsCallback, LauncherCallback, LauncherPackageEventLoan, ShortcutInfo};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Weak}};

struct ModelCallback(Weak<LauncherModel>);
struct PublishedModel {
    _model: Arc<LauncherModel>,
    // Last: APP/model destruction returns before the complete Application.
    _application: Reference,
}
impl LauncherModel {
    pub fn on_broadcast_intent(&self,intent:&native_context_sdk::Intent)->Result<(),CallbackFailure>{
        match intent.action.as_deref(){
            Some("android.intent.action.LOCALE_CHANGED")=>self.original_app()?.model().force_reload(),
            Some(action @ ("android.intent.action.MANAGED_PROFILE_AVAILABLE"
                |"android.intent.action.MANAGED_PROFILE_UNAVAILABLE"
                |"android.intent.action.MANAGED_PROFILE_UNLOCKED"
                |"android.intent.action.PROFILE_INACCESSIBLE"))=>{
                let Some(user)=intent.extra_user.flatten() else{return Ok(());};
                let model=self.original_app()?.model();
                if matches!(action,"android.intent.action.MANAGED_PROFILE_AVAILABLE"
                    |"android.intent.action.MANAGED_PROFILE_UNAVAILABLE"){
                    model.enqueue_package_callback(PackageCallback::Package{
                        operation: PackageOperation::UserAvailability, packages: Vec::new(), user })?;
                }
                let locked=if crate::utilities::Utilities::get()?.atleast_u{
                    "android.intent.action.PROFILE_INACCESSIBLE"
                }else{"android.intent.action.MANAGED_PROFILE_UNAVAILABLE"};
                if action==locked||action=="android.intent.action.MANAGED_PROFILE_UNLOCKED"{
                    model.enqueue_package_callback(PackageCallback::UserLock{
                        _user:user,_unlocked:action=="android.intent.action.MANAGED_PROFILE_UNLOCKED"})?;
                }
                Ok(())
            },
            Some("android.app.action.DEVICE_POLICY_RESOURCE_UPDATED")=>
                self.original_app()?.model().enqueue_package_callback(PackageCallback::ReloadStrings),
            _=>Ok(()),
        }
    }
    pub fn on_app_icon_changed(self:&Arc<Self>,package:&[u16],user:i32)->Result<(),CallbackFailure>{
        self.enqueue_package_callback(PackageCallback::Package{
            operation: PackageOperation::Update, packages: vec![package.to_vec()], user })?;
        // The original next operation is a package-constrained PINNED query,
        // not the existing default/global query or an APP filter over it.
        // This positive icon event is not an admitted first-Home event yet.
        Err(crate::boundary("onAppIconChanged package-constrained pinned ShortcutRequest is not paired"))
    }
    pub fn launcher_callback(self: &Arc<Self>) -> Result<LauncherCallback, CallbackFailure> {
        let model = Arc::downgrade(self);
        Ok(LauncherCallback::new(Arc::new(ModelCallback(model.clone())), Arc::new(move || {
            let model = model.upgrade().expect("registering original model owns its Callback");
            let application = model.context.rooted()?.application_reference();
            Ok(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(PublishedModel {
                _model: model, _application: application })).cast(), retain, release ) })
        })))
    }
    fn enqueue_package_callback(self: &Arc<Self>, event: PackageCallback)
        -> Result<(), CallbackFailure> {
        // Original enqueueModelUpdateTask tests destroyed BEFORE task.init and
        // MODEL.execute; BaseModelUpdateTask.run tests loaded at execution time.
        if lock(&self.loader).model_destroyed { return Ok(()); }
        let app = self.original_app()?;
        let application = self.context.rooted()?;
        let source = application.shared_application_reference();
        let model = self.clone();
        app.executors()?.model.execute(crate::util::looper_executor::Runnable::new(move || {
            if !model.is_model_loaded() { return Ok(()); }
            match &event {
                PackageCallback::Shortcuts { package, shortcuts, user } =>
                    model.apply_shortcuts_changed(package.as_deref(), shortcuts, *user),
                PackageCallback::ReloadStrings=>{
                    let _monitor=model.bg_data_model.monitor.enter();
                    model.delegate.load_string_cache()?;
                    let cache=model.bg_data_model.string_cache();
                    model.schedule_callback_task(Arc::new(move|callback|callback.bind_string_cache(cache.clone())))
                },
                PackageCallback::Package { operation: PackageOperation::Update, packages, user } =>
                    model.apply_package_updates(packages, *user),
                PackageCallback::Package { .. } | PackageCallback::Loading { .. }
                |PackageCallback::UserLock{..} =>
                    Err(CallbackFailure::new(UnpairedPackageUpdateTask)),
            }
        }), &source)
    }

    fn apply_package_updates(self: &Arc<Self>, packages: &[Vec<u16>], user: i32)
        -> Result<(), CallbackFailure> {
        let app = self.original_app()?;
        let application = self.context.rooted()?;
        let context = native_context_sdk::Context::from(&application);
        let users = context.user_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let quiet = users.is_quiet_mode_enabled(Some(user)).map_err(native_context_sdk::Error::into_callback_failure)?;
        let cache = app.icon_cache();
        for package in packages {
            let activities = cache.refresh_package(package, user)?;
            crate::model::all_apps_list::AllAppsList::update_package(self.all_apps(), package, user,
                &activities, quiet)?;
            if self.has_callbacks() {
                let key = crate::model::bg_data_model::PackageUserKey { package_name: package.clone(), user };
                self.refresh_and_bind_widgets_and_shortcuts(Some(key))?;
            }
        }
        crate::model::cache_data_updated_task::CacheDataUpdatedTask {
            user, packages: Arc::new(std::sync::Mutex::new(packages.iter().cloned().collect())),
        }.execute(self)
    }
    fn apply_shortcuts_changed(self: &Arc<Self>, package: Option<&[u16]>, shortcuts: &[ShortcutInfo], user: i32)
        -> Result<(), CallbackFailure> {
        let app = self.original_app()?;
        let _context = app.application_context();
        let mut matching = Vec::new();
        {
            let _monitor = self.bg_data_model.monitor.enter();
            self.bg_data_model.for_all_workspace_item_infos(user, |item| {
                let (kind, intent) = {
                    let item = item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (item.icon_info.info.item_type, item.intent.clone())
                };
                if kind == crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT {
                    let package = package.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if intent.get_package()?.as_deref() == Some(package) { matching.push(item.clone()); }
                }
                Ok(())
            })?;
        }
        if !matching.is_empty() {
            // The original nonempty-workspace branch queries full details for
            // those actual IDs, updates/pins/deletes SAME rows and then binds.
            // It is not represented by key-only event values or an empty query.
            return Err(CallbackFailure::new(UnpairedWorkspaceShortcutChange));
        }
        self.bg_data_model.update_deep_shortcut_counts(package, user, shortcuts)?;
        // BaseModelUpdateTask.bindDeepShortcuts makes a shallow HashMap copy
        // without an extra synchronized(dataModel) not present in that method.
        let counts = self.bg_data_model.deep_shortcut_map.snapshot()?;
        self.schedule_callback_task(Arc::new(move |callback| callback.bind_deep_shortcut_map(&counts)))
    }
}
enum PackageCallback {
    ReloadStrings,
    UserLock{_user:i32,_unlocked:bool},
    Shortcuts { package: Option<Vec<u16>>, shortcuts: Vec<ShortcutInfo>, user: i32 },
    Package { operation: PackageOperation, packages: Vec<Vec<u16>>, user: i32 },
    Loading { _package: Vec<u16>, _user: i32, _progress: f32 },
}
impl LauncherAppsCallback for ModelCallback {
    fn on_package_event(&self, event: &LauncherPackageEventLoan) -> Result<(), CallbackFailure> {
        let model = self.0.upgrade().expect("Frame Callback publication/delivery holds SAME original model");
        let single = || unsafe { event.package_name.borrowed() }
            .map(<[u16]>::to_vec).ok_or_else(native_throwable_sdk::null_pointer_failure);
        let multiple = || -> Result<Vec<Vec<u16>>, CallbackFailure> {
            let names = if event.package_names_length == 0 { &[][..] } else { unsafe {
                std::slice::from_raw_parts(event.package_names, event.package_names_length) } };
            names.iter().map(|name| unsafe { name.borrowed() }.map(<[u16]>::to_vec)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)).collect()
        };
        let user = event.user_id;
        if let Some((operation, array)) = package_operation(event.kind, event.replacing) {
            let packages = if array { multiple()? } else { vec![single()?] };
            if operation == PackageOperation::Remove {
                let mut text = "package removed received ".to_utf16_vec();
                text.extend_from_slice(&packages[0]);
                crate::logging::file_log::FileLog::d_units(&model.context, "Launcher.Model", &text)?;
            }
            return model.enqueue_package_callback(PackageCallback::Package { operation, packages, user });
        }
        let value = match event.kind {
            8 => PackageCallback::Shortcuts { package: unsafe { event.package_name.borrowed() }.map(<[u16]>::to_vec),
                shortcuts: unsafe { event.shortcut_infos() }, user },
            9 if crate::utilities::Utilities::get()?.atleast_s => PackageCallback::Loading {
                _package: single()?, _user: user, _progress: event.loading_progress },
            _ => return Ok(()),
        };
        model.enqueue_package_callback(value)
    }
}
// API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
unsafe extern "C" fn retain(data: *const c_void) { unsafe { Arc::increment_strong_count(data.cast::<PublishedModel>()) }; }
// API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
unsafe extern "C" fn release(data: *const c_void) { drop(unsafe { Arc::from_raw(data.cast::<PublishedModel>()) }); }
#[derive(Debug)] struct UnpairedPackageUpdateTask;
impl std::fmt::Display for UnpairedPackageUpdateTask {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: loaded-model PackageUpdated/IncrementalDownload task is not paired")
    }
}
impl std::error::Error for UnpairedPackageUpdateTask {}
#[derive(Debug)] struct UnpairedWorkspaceShortcutChange;
impl std::fmt::Display for UnpairedWorkspaceShortcutChange {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: actual nonempty workspace-shortcut change requires full-detail query/update/delete consumers")
    }
}
impl std::error::Error for UnpairedWorkspaceShortcutChange {}
