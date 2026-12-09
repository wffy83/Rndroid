// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/sysui/ShellController.java
// Copyright (C) 2022 The Android Open Source Project

//! Original ShellController constructor/onInit/handleInit and ShellInterface
//! blocking admission. Required graph instances are passed by the actual WM
//! component; neither callback registration nor timeout is fabricated readiness.
use crate::{handler_executor::{BlockingFailure, HandlerExecutor, Runnable}, shell_init::ShellInit,
    shell_command_handler::ShellCommandHandler, shell_protolog::ShellProtoLog};
use native_application_client::InwardApplicationContext;
use native_bundle_object_client::Bundle;
use native_context_sdk::Context;
use native_configuration_client::Configuration;
use native_context_sdk::UserProfile;
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use std::sync::{Arc, Weak, Mutex, MutexGuard};

/// Original external interface object; construction is deferred by its real Supplier.
pub trait ExternalInterfaceBinder: Send + Sync {
    /// Original invalidation, including listener unlink/unregister effects.
    fn invalidate(&self) -> Result<(), CallbackFailure>;
    /// Original holder's asBinder, lazily producing its actual same-version carrier.
    fn as_binder(&self) -> Result<binder::SpIBinder, CallbackFailure>;
}
/// Original Supplier.get; the caller stores the actual returned interface object.
pub type ExternalSupplier = dyn Fn() -> Result<Arc<dyn ExternalInterfaceBinder>, CallbackFailure> + Send + Sync;
struct ExternalEntry { hash: i32, key: String, supplier: Arc<ExternalSupplier> }
struct ExternalFields {
    suppliers: Vec<ExternalEntry>,
    interfaces: Vec<(i32, String, Arc<dyn ExternalInterfaceBinder>)>,
}

/// Original ShellInterface's initialization entry used by WMComponent.init.
/// The component must return the real ShellController-backed interface; there
/// is no successful no-op interface for a production graph.
pub trait ShellInterface: Send + Sync {
    /// Original interface entry, dispatching this controller's handleInit.
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure>;
    /// Delivers the same Configuration on the Shell main executor.
    fn on_configuration_changed(self: &Arc<Self>, config: Configuration) -> Result<(), CallbackFailure>;
    /// Original same ShellExecutor admission of the keyguard visibility notification.
    fn on_keyguard_visibility_changed(self: &Arc<Self>, visible: bool, occluded: bool,
        animating_dismiss: bool) -> Result<(), CallbackFailure>;
    /// Original same ShellExecutor admission of the dismiss-completion notification.
    fn on_keyguard_dismiss_animation_finished(self: &Arc<Self>) -> Result<(), CallbackFailure>;
    /// Delivers the switched Context on the Shell main executor.
    fn on_user_changed(self: &Arc<Self>, user: i32, context: Context) -> Result<(), CallbackFailure>;
    /// Delivers the profile list accepted from the UserTracker callback.
    fn on_user_profiles_changed(self: &Arc<Self>, profiles: Arc<Vec<UserProfile>>)
        -> Result<(), CallbackFailure>;
    /// Adds current Shell external interfaces to the caller's original Bundle.
    fn create_external_interfaces(self: &Arc<Self>, bundle: &Bundle) -> Result<(), CallbackFailure>;
}

/// Original KeyguardChangeListener defaults, overridden only by actual consumers.
pub trait KeyguardChangeListener: Send + Sync {
    /// Original default empty callback.
    fn on_keyguard_visibility_changed(&self, _visible: bool, _occluded: bool,
        _animating_dismiss: bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default empty callback.
    fn on_keyguard_dismiss_animation_finished(&self) -> Result<(), CallbackFailure> { Ok(()) }
}

/// Original Shell configuration listener. Registration itself makes no replay.
pub trait ConfigurationChangeListener: Send + Sync {
    /// Original default callback, before the individual change callbacks.
    fn on_configuration_changed(&self, _configuration: &Configuration)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default density/font-scale change callback.
    fn on_density_or_font_scale_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default smallest-screen-width change callback.
    fn on_smallest_screen_width_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default theme change callback.
    fn on_theme_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default locale/layout-direction change callback.
    fn on_locale_or_layout_direction_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
}

/// Original user listener with its same Context object; add does not call it.
pub trait UserChangeListener: Send + Sync {
    /// Original default parent-user change callback.
    fn on_user_changed(&self, _user: i32, _context: &Context)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default callback for updates to the current profile list.
    fn on_user_profiles_changed(&self, _profiles: &Arc<Vec<UserProfile>>)
        -> Result<(), CallbackFailure> { Ok(()) }
}

/// Actual ShellController fields and same registered onInit callback object.
pub struct ShellController {
    context: InwardApplicationContext,
    // The actual WM graph owns these singleton objects. The inward references
    // are weak, while their stored method callbacks strongly retain this exact
    // Controller. That removes only the inverse registration cycles, not the
    // original accepted Runnable/dump callback object or its queued code root.
    shell_init: Weak<ShellInit>,
    command_handler: Weak<ShellCommandHandler>,
    main_executor: Arc<HandlerExecutor>,
    logging: Arc<ShellProtoLog>,
    external: Mutex<ExternalFields>,
    keyguard_listeners: Mutex<Arc<Vec<Arc<dyn KeyguardChangeListener>>>>,
    configuration_listeners: Mutex<Arc<Vec<Arc<dyn ConfigurationChangeListener>>>>,
    last_configuration: Mutex<Option<Configuration>>,
    user_listeners: Mutex<Arc<Vec<Arc<dyn UserChangeListener>>>>,
}
impl ShellController {
    /// Original constructor registration after assigning its same graph fields.
    pub fn new(context: InwardApplicationContext, shell_init: &Arc<ShellInit>,
        command_handler: &Arc<ShellCommandHandler>, main_executor: Arc<HandlerExecutor>,
        logging: Arc<ShellProtoLog>) -> Result<Arc<Self>, CallbackFailure> {
        let controller = Arc::new(Self { context, shell_init: Arc::downgrade(shell_init),
            command_handler: Arc::downgrade(command_handler), main_executor, logging,
            external: Mutex::new(ExternalFields { suppliers: Vec::new(), interfaces: Vec::new() }),
            keyguard_listeners: Mutex::new(Arc::new(Vec::new())),
            configuration_listeners: Mutex::new(Arc::new(Vec::new())),
            last_configuration: Mutex::new(None),
            user_listeners: Mutex::new(Arc::new(Vec::new())) });
        let same = controller.clone();
        // Field construction precedes addInitCallback, including its original
        // put-before-log partial failure. This is this::onInit, not a weak task.
        shell_init.add_init_callback(Runnable::new(move || same.on_init()), "ShellController")?;
        Ok(controller)
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let handler = self.command_handler.upgrade().ok_or_else(retired_graph)?;
        let same = self.clone();
        handler.add_dump_callback(Arc::new(move |writer, prefix| same.dump(writer, prefix)),
            "ShellController")
    }
    /// Original COW remove-first then append, with no initial visibility replay.
    pub fn add_keyguard_change_listener(&self, listener: Arc<dyn KeyguardChangeListener>) {
        // Java performs two CopyOnWriteArrayList operations, not one atomic replace.
        self.remove_keyguard_change_listener(&listener);
        let retired = {
            let mut current = lock(&self.keyguard_listeners);
            let mut next = (**current).clone(); next.push(listener);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
    }
    /// Original first identity match, retaining the old COW snapshot through any active dispatch.
    pub fn remove_keyguard_change_listener(&self, listener: &Arc<dyn KeyguardChangeListener>) {
        let retired = {
            let mut current = lock(&self.keyguard_listeners);
            let Some(index) = current.iter().position(|value| std::ptr::eq(
                Arc::as_ptr(value) as *const (), Arc::as_ptr(listener) as *const ())) else { return; };
            let mut next = (**current).clone(); next.remove(index);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
    }
    /// Original remove-first then append, as two separate COW list operations.
    /// The actual callback object is retained; there is no initial configuration replay.
    pub fn add_configuration_change_listener(&self, listener: Arc<dyn ConfigurationChangeListener>) {
        self.remove_configuration_change_listener(&listener);
        let retired = {
            let mut current = lock(&self.configuration_listeners);
            let mut next = (**current).clone(); next.push(listener);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
    }
    /// Original first identical listener removal, without invalidating active snapshots.
    pub fn remove_configuration_change_listener(&self, listener: &Arc<dyn ConfigurationChangeListener>) {
        let retired = {
            let mut current = lock(&self.configuration_listeners);
            let Some(index) = current.iter().position(|value| std::ptr::eq(
                Arc::as_ptr(value) as *const (), Arc::as_ptr(listener) as *const ())) else { return; };
            let mut next = (**current).clone(); next.remove(index);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
    }
    /// Original user listener remove/append. No user Context is fabricated or queried here.
    pub fn add_user_change_listener(&self, listener: Arc<dyn UserChangeListener>) {
        self.remove_user_change_listener(&listener);
        let retired = {
            let mut current = lock(&self.user_listeners);
            let mut next = (**current).clone(); next.push(listener);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
    }
    /// Same registered object removal; foreign releases happen after the field lock.
    pub fn remove_user_change_listener(&self, listener: &Arc<dyn UserChangeListener>) {
        let retired = {
            let mut current = lock(&self.user_listeners);
            let Some(index) = current.iter().position(|value| std::ptr::eq(
                Arc::as_ptr(value) as *const (), Arc::as_ptr(listener) as *const ())) else { return; };
            let mut next = (**current).clone(); next.remove(index);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired);
    }
    fn configuration_changed(&self, configuration: &Configuration) -> Result<(), CallbackFailure> {
        const CONFIG_LOCALE: u32 = 0x0004;
        const CONFIG_UI_MODE: u32 = 0x0200;
        const CONFIG_SMALLEST_SCREEN_SIZE: u32 = 0x0800;
        const CONFIG_DENSITY: u32 = 0x1000;
        const CONFIG_LAYOUT_DIRECTION: u32 = 0x2000;
        const CONFIG_FONT_SCALE: u32 = 0x4000_0000;
        const CONFIG_ASSETS_PATHS: u32 = 0x8000_0000;
        // ShellExecutor serializes delivery. Once initialized, the stored
        // Configuration object remains the same as callbacks come and go.
        let previous = lock(&self.last_configuration).clone();
        let Some(previous) = previous else {
            let initial = configuration.copy_of()?;
            *lock(&self.last_configuration) = Some(initial);
            return self.logging.initial_configuration(configuration);
        };
        let diff = configuration.diff(&previous)?;
        self.logging.configuration_changed(configuration, diff)?;
        let density_or_font_scale = diff & (CONFIG_DENSITY | CONFIG_FONT_SCALE) != 0;
        let smallest_screen_width = diff & CONFIG_SMALLEST_SCREEN_SIZE != 0;
        let theme = diff & (CONFIG_ASSETS_PATHS | CONFIG_UI_MODE) != 0;
        let locale_or_direction = diff & (CONFIG_LOCALE | CONFIG_LAYOUT_DIRECTION) != 0;
        previous.update_from(configuration)?;

        let listeners = lock(&self.configuration_listeners).clone();
        for listener in listeners.iter() {
            listener.on_configuration_changed(configuration)?;
            if density_or_font_scale { listener.on_density_or_font_scale_changed()?; }
            if smallest_screen_width { listener.on_smallest_screen_width_changed()?; }
            if theme { listener.on_theme_changed()?; }
            if locale_or_direction { listener.on_locale_or_layout_direction_changed()?; }
        }
        Ok(())
    }

    fn user_changed(&self, user: i32, context: &Context) -> Result<(), CallbackFailure> {
        self.logging.user_changed(user)?;
        let listeners = lock(&self.user_listeners).clone();
        for listener in listeners.iter() {
            listener.on_user_changed(user, context)?;
        }
        Ok(())
    }

    fn user_profiles_changed(&self, profiles: &Arc<Vec<UserProfile>>) -> Result<(), CallbackFailure> {
        self.logging.user_profiles_changed()?;
        let listeners = lock(&self.user_listeners).clone();
        for listener in listeners.iter() {
            listener.on_user_profiles_changed(profiles)?;
        }
        Ok(())
    }

    fn keyguard_visibility_changed(&self, visible: bool, occluded: bool, animating_dismiss: bool)
        -> Result<(), CallbackFailure> {
        self.logging.keyguard_visibility_changed(visible, occluded, animating_dismiss)?;
        let snapshot = lock(&self.keyguard_listeners).clone();
        for listener in snapshot.iter() {
            listener.on_keyguard_visibility_changed(visible, occluded, animating_dismiss)?;
        }
        Ok(())
    }
    fn keyguard_dismiss_animation_finished(&self) -> Result<(), CallbackFailure> {
        self.logging.keyguard_dismiss_animation_finished()?;
        let snapshot = lock(&self.keyguard_listeners).clone();
        for listener in snapshot.iter() { listener.on_keyguard_dismiss_animation_finished()?; }
        Ok(())
    }
    /// Original log-before-check-before-put. The supplier is not evaluated here,
    /// and a duplicate raises the original IllegalArgumentException without replacement.
    pub fn add_external_interface(&self, key: &str, supplier: Arc<ExternalSupplier>, name: &str)
        -> Result<(), CallbackFailure> {
        self.logging.adding_external_interface(name, key)?;
        let mut fields = lock(&self.external);
        if fields.suppliers.iter().any(|entry| entry.key == key) {
            drop(fields);
            let message = format!("Supplier with same key already exists: {key}").encode_utf16().collect::<Vec<_>>();
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let hash = key.encode_utf16().fold(0i32, |hash, unit|
            hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
        let index = fields.suppliers.partition_point(|entry| entry.hash <= hash);
        fields.suppliers.insert(index, ExternalEntry { hash, key: key.to_owned(), supplier });
        Ok(())
    }
    fn populate_external_interfaces(&self, bundle: &Bundle) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let old = lock(&self.external).interfaces.get(index).map(|entry| entry.2.clone());
            let Some(old) = old else { break; };
            old.invalidate()?; index += 1;
        }
        let retired = std::mem::take(&mut lock(&self.external).interfaces); drop(retired);
        let mut index = 0;
        loop {
            let entry = lock(&self.external).suppliers.get(index)
                .map(|entry| (entry.hash, entry.key.clone(), entry.supplier.clone()));
            let Some((hash, key, supplier)) = entry else { break; };
            let interface = supplier()?;
            let retired = {
                let mut fields = lock(&self.external);
                if let Some(position) = fields.interfaces.iter().position(|entry| entry.1 == key) {
                    Some(std::mem::replace(&mut fields.interfaces[position].2, interface.clone()))
                } else {
                    let position = fields.interfaces.partition_point(|entry| entry.0 <= hash);
                    fields.interfaces.insert(position, (hash, key.clone(), interface.clone())); None
                }
            };
            drop(retired);
            // Store-before-asBinder/putBinder partial effects match Java.
            bundle.put_binder(Some(&key), Some(&interface.as_binder()?))?;
            index += 1;
        }
        Ok(())
    }
    fn handle_init(&self) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        // Permission/process registry comes before ShellInit logging, debug
        // field assignment and its ordered live callbacks, as original Java.
        native_surface_control_sdk::create_process_instance(context.as_abi())?;
        self.shell_init.upgrade().ok_or_else(retired_graph)?.init()
    }
    /// Original ShellInterfaceImpl.onInit; executeBlocking's false timeout is
    /// ignored. The accepted Runnable owns this same Controller; its executor
    /// owns the admission lease through completion/cancellation/foreign release.
    pub fn initialize(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let same = self.clone();
        self.main_executor.execute_blocking(Runnable::new(move || same.handle_init()))
            .map_err(|failure| translated_interrupt(failure, "Failed to initialize the Shell in 2s"))
    }
    fn dump(&self, writer: &PrintWriter, prefix: &str) -> Result<(), CallbackFailure> {
        let result: Result<(), CallbackFailure> = {
            // Original controller's field dump is completed alongside its
            // reached listeners/external interfaces in the actual graph. It is
            // not replaced here with an empty successful dump.
            let _ = (writer, prefix);
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "NativeBoundary: ShellController field dump is not yet paired with its full graph")))
        };
        result
    }
}
impl ShellInterface for ShellController {
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.initialize()
    }
    fn on_configuration_changed(self: &Arc<Self>, config: Configuration) -> Result<(), CallbackFailure> {
        let same = self.clone();
        self.main_executor.execute(Runnable::new(move || same.configuration_changed(&config)))
    }
    fn on_keyguard_visibility_changed(self: &Arc<Self>, visible: bool, occluded: bool,
        animating_dismiss: bool) -> Result<(), CallbackFailure> {
        let same = self.clone();
        self.main_executor.execute(Runnable::new(move ||
            same.keyguard_visibility_changed(visible, occluded, animating_dismiss)))
    }
    fn on_keyguard_dismiss_animation_finished(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let same = self.clone();
        self.main_executor.execute(Runnable::new(move || same.keyguard_dismiss_animation_finished()))
    }
    fn on_user_changed(self: &Arc<Self>, user: i32, context: Context) -> Result<(), CallbackFailure> {
        let same = self.clone();
        self.main_executor.execute(Runnable::new(move || same.user_changed(user, &context)))
    }
    fn on_user_profiles_changed(self: &Arc<Self>, profiles: Arc<Vec<UserProfile>>)
        -> Result<(), CallbackFailure> {
        let same = self.clone();
        self.main_executor.execute(Runnable::new(move || same.user_profiles_changed(&profiles)))
    }
    fn create_external_interfaces(self: &Arc<Self>, bundle: &Bundle) -> Result<(), CallbackFailure> {
        let same = self.clone();
        let bundle = bundle.clone();
        self.main_executor.execute_blocking(Runnable::new(move ||
            same.populate_external_interfaces(&bundle)))
            .map_err(|failure| translated_interrupt(failure, "Failed to get Shell command in 2s"))
    }
}

// Only the checked latch interruption enters the original RuntimeException catch.
fn translated_interrupt(failure: BlockingFailure, message: &str) -> CallbackFailure {
    let original = match failure {
        BlockingFailure::Original(original) => return original,
        BlockingFailure::Interrupted(original) => original,
    };
    if let Some(cause) = native_throwable_sdk::retained_cause(&original) {
        if !cause.readout.context.is_null() {
            return native_throwable_sdk::runtime_exception_message_cause(
                Some(&message.encode_utf16().collect::<Vec<_>>()), cause);
        }
        if let Some(release) = cause.release {
            unsafe { release(cause.context); }
        }
    }
    original
}
fn retired_graph() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original WM component/Application graph was retired"))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
