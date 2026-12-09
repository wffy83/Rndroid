// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsInitialize's original matched system-user receiver and captured background work.
use native_handler_runtime::CallbackFailure;
use native_initialize_sdk_client::{PackageManager, ReceiverContext, ShortcutManager, UserManager};
use native_shortcut_info_client::{Builder, Intent, ShortcutInfo};
use native_thread_pool_executor_client::{Completion, Value};
use std::ffi::c_void;

#[derive(Debug)]
struct Boundary(&'static str);
impl std::fmt::Display for Boundary {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for Boundary {}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(Boundary(message))
}

/// Original onReceive ordering. No synthetic user type, nullable PM, or quiet receiver result.
pub fn on_receive(context: ReceiverContext) -> Result<(), CallbackFailure> {
    let user_manager = context.user_manager().map_err(|error| error.into_callback_failure())?;
    extern "C" { fn getuid() -> u32; }
    let process_user = (unsafe { getuid() } / 100_000) as i32;
    let user_info = UserManager::get_user_info(user_manager.as_ref(), process_user)
        .map_err(|error| error.into_callback_failure())?;
    // Even a nullable UserInfo does not skip this original getPackageManager call.
    let package_manager = context.package_manager().map_err(|error| error.into_callback_failure())?;
    if user_info.as_ref().map_or(false, |info| info.is_managed_profile()) {
        return Err(boundary("SettingsInitialize managed-profile forwarding is outside matched user0"));
    }
    if user_info.as_ref().map_or(false, |info| info.is_clone_profile()) {
        let package = context.package_name();
        for class in ["com.android.settings.Settings", "com.android.settings.Settings$CreateShortcutActivity"] {
            PackageManager::set_component_enabled_setting(package_manager.as_ref(), &package,
                class, 2, 1).map_err(|error| error.into_callback_failure())?;
        }
    }
    if let Some(info) = user_info {
        PackageManager::set_component_enabled_setting(package_manager.as_ref(),
            "com.android.settings", "com.android.settings.WebViewImplementation",
            if info.is_admin() { 1 } else { 2 }, 1)
            .map_err(|error| error.into_callback_failure())?;
    }
    let background_context = context.clone();
    // Real FutureTask captures body failures. The synchronous submit error still leaves onReceive.
    let runnable = unsafe { native_thread_pool_executor_client::runnable_body(
        Box::new(move |_| match refresh_existing_shortcuts(&background_context) {
            Ok(()) => Completion::normal(Value::null()),
            Err(error) => error.into_future_completion(),
        }), native_settings_initialize_runnable_run) };
    let future = unsafe { native_settingslib_thread_utils::post_on_background_thread(runnable) }
        .map_err(|error| error.into_callback_failure())?;
    drop(future); // Ignoring the Future does not cancel the already accepted Runnable.

    // Original ComponentName(Context,Class) constructors each evaluate packageName
    // BEFORE ActivityEmbeddingUtils's property/backend lookup, after submit above.
    let deep_link_package = context.package_name();
    let search_state_package = context.package_name();
    let enable_state = if crate::activity_embedding::settings_split_enabled(context.borrowed_sdk_view())? {
        1
    } else {
        2
    };
    for (package, class) in [(deep_link_package, "com.android.settings.homepage.DeepLinkHomepageActivity"),
        (search_state_package, "com.android.settings.search.SearchStateReceiver")] {
        PackageManager::set_component_enabled_setting(package_manager.as_ref(), &package,
            class, enable_state, 1).map_err(|error| error.into_callback_failure())?;
    }
    Ok(())
}

fn refresh_existing_shortcuts(context: &ReceiverContext) -> Result<(), CallbackFailure> {
    let manager = context.shortcut_manager().map_err(|error| error.into_callback_failure())?;
    let pinned = ShortcutManager::get_pinned_shortcuts(manager.as_ref())
        .map_err(|error| error.into_callback_failure())?;
    let mut updates = Vec::new();
    for info in pinned {
        let info = ShortcutInfo::from_snapshot(info);
        if info.is_immutable() { continue; }
        let mut intent = info.get_intent()?;
        Intent::set_flags(intent.as_mut(), 0x1000_0000 | 0x0400_0000)?;
        let id = info.get_id()?;
        let mut builder = Builder::new(context, Some(&id))?;
        builder.set_intent(intent.as_ref())?;
        updates.push(builder.build()?.into_snapshot());
    }
    let _updated = ShortcutManager::update_shortcuts(manager.as_ref(), &updates)
        .map_err(|error| error.into_callback_failure())?;
    Ok(())
}

/// Genuine Runnable.run callback; the shared executor receives only its existing C carrier.
///
/// # Safety
/// Context is the live producer-owned Runnable payload and Thread is a borrowed original view.
// API: M:java.lang.Runnable#run()
#[no_mangle]
pub unsafe extern "C" fn native_settings_initialize_runnable_run(
    context: *mut c_void, thread: *const c_void,
) -> Completion {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        unsafe { native_thread_pool_executor_client::invoke_runnable_body(context, thread) }
    })) {
        Ok(completion) => completion,
        Err(_) => boundary("SettingsInitialize Runnable panicked")
            .into_future_completion(),
    }
}
