// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS-owned WindowContextListenerController. Container projections keep the
//! original tree allocation; there is no second display/token registry.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_area::{DisplayAreaNode, DisplayAreaObject, TaskDisplayArea,
    WindowContainerRemovalListener};
use crate::window_manager::display_content::{DisplayContent, ImeContainer};
use crate::window_manager::root_window_container::ConfigurationContainerListener;
use crate::window_manager::window_token::WindowToken;
use crate::window_manager::wms_instance::WindowManagerService;
use binder::SpIBinder;
use native_framework::native_binder_death::BinderDeathRecipient;
use native_framework::native_bundle_object::BundleReference;
use native_framework::native_configuration::{Configuration, ConfigurationReference};
use native_framework::native_display_client::is_suspended_state;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

fn controller_failure(message: impl Into<String>) -> CallbackFailure {
    crate::window_manager::display_area::ordering_failure(message)
}

pub(in crate::window_manager) fn client_token_text(token: Option<&SpIBinder>) -> Result<Vec<u16>, CallbackFailure> {
    let Some(token) = token else { return Ok("null".to_utf16_vec()); };
    if let Some(text) = native_framework::native_binder_death::binder_proxy_object_to_string_utf16(token) {
        return Ok(text);
    }
    // The actual local producer is WindowTokenClient. An unrelated local Binder
    // subclass is not classified from a pointer or relabelled as a plain Binder.
    let _: binder::Strong<dyn native_framework::native_window_token_client::IWindowToken> =
        binder::FromIBinder::try_from(token.clone())
            .map_err(|error| controller_failure(format!("WindowTokenClient local diagnostic projection: {error}")))?;
    Ok(unsafe { native_framework::native_binder_death::local_binder_default_object_to_string_utf16(
        token, "android.window.WindowTokenClient") })
}

fn invalid_client_token(token: &SpIBinder) -> CallbackFailure {
    let text = match client_token_text(Some(token)) {
        Ok(text) => text,
        Err(error) => return error,
    };
    let mut message: Vec<u16> = "Invalid client token: ".to_utf16_vec();
    message.extend(text);
    native_framework::native_throwable_sdk::illegal_state_message(Some(&message))
}

/// Only actual WindowContainer subclasses reached by the present Home,
/// WindowProvider, System UI and wallpaper WindowContext callers. A scoped root is not a new owner.
#[derive(Clone)]
pub(in crate::window_manager) enum ListenerContainer {
    Display(Arc<DisplayContent>),
    Ime(Arc<ImeContainer>),
    Area(Arc<DisplayAreaNode>),
    TaskArea(Arc<TaskDisplayArea>),
    Token(Arc<WindowToken>),
}

#[derive(Clone)]
enum WeakListenerContainer {
    Display(Weak<DisplayContent>),
    Ime(Weak<ImeContainer>),
    Area(Weak<DisplayAreaNode>),
    TaskArea(Weak<TaskDisplayArea>),
    Token(Weak<WindowToken>),
}
impl WeakListenerContainer {
    fn upgrade(&self) -> Result<ListenerContainer, CallbackFailure> {
        let result = match self {
            Self::Display(value) => value.upgrade().map(ListenerContainer::Display),
            Self::Ime(value) => value.upgrade().map(ListenerContainer::Ime),
            Self::Area(value) => value.upgrade().map(ListenerContainer::Area),
            Self::TaskArea(value) => value.upgrade().map(ListenerContainer::TaskArea),
            Self::Token(value) => value.upgrade().map(ListenerContainer::Token),
        };
        result.ok_or_else(|| controller_failure("WindowContextListener live container root was lost"))
    }
}
impl ListenerContainer {
    fn downgrade(&self) -> WeakListenerContainer {
        match self {
            Self::Display(value) => WeakListenerContainer::Display(Arc::downgrade(value)),
            Self::Ime(value) => WeakListenerContainer::Ime(Arc::downgrade(value)),
            Self::Area(value) => WeakListenerContainer::Area(Arc::downgrade(value)),
            Self::TaskArea(value) => WeakListenerContainer::TaskArea(Arc::downgrade(value)),
            Self::Token(value) => WeakListenerContainer::Token(Arc::downgrade(value)),
        }
    }
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Display(first), Self::Display(second)) => Arc::ptr_eq(first, second),
            (Self::Ime(first), Self::Ime(second)) => Arc::ptr_eq(first, second),
            (Self::Area(first), Self::Area(second)) => Arc::ptr_eq(first, second),
            (Self::TaskArea(first), Self::TaskArea(second)) => Arc::ptr_eq(first, second),
            (Self::Token(first), Self::Token(second)) => Arc::ptr_eq(first, second),
            _ => false,
        }
    }
    fn display(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        match self {
            Self::Display(value) => Some(value.clone()),
            Self::Ime(value) => value.display_for_window_context()?,
            Self::Area(value) => value.display_for_window_context()?,
            Self::TaskArea(value) => value.display_for_window_context()?,
            Self::Token(value) => value.display()?,
        }.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn configuration(&self) -> Result<ConfigurationReference, CallbackFailure> {
        match self {
            Self::Display(value) => value.configuration_reference_for_window_context(),
            Self::Ime(value) => value.configuration_reference(),
            Self::Area(value) => value.configuration_reference_for_window_context(),
            Self::TaskArea(value) => value.configuration_reference_for_window_context(),
            Self::Token(value) => value.configuration_reference(),
        }
    }
    fn register(&self, listener: Arc<WindowContextListener>, dispatch: bool)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Display(value) => value.register_window_context_listener(listener, dispatch),
            Self::Ime(value) => value.register_window_context_listener(listener, dispatch),
            Self::Area(value) => value.register_window_context_listener(listener, dispatch),
            Self::TaskArea(value) => value.register_window_context_listener(listener, dispatch),
            Self::Token(value) => value.register_window_context_listener(listener, dispatch),
        }
    }
    fn unregister(&self, listener: &Arc<WindowContextListener>) -> Result<(), CallbackFailure> {
        match self {
            Self::Display(value) => value.unregister_window_context_listener(listener),
            Self::Ime(value) => value.unregister_window_context_listener(listener),
            Self::Area(value) => value.unregister_window_context_listener(listener),
            Self::TaskArea(value) => value.unregister_window_context_listener(listener),
            Self::Token(value) => value.unregister_window_context_listener(listener),
        }
    }
    fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        match self {
            Self::Display(value) => {
                let info = value.display_info_for_policy().map_err(controller_failure)?;
                let rotation = match info.rotation {
                    0 => "ROTATION_0".to_owned(), 1 => "ROTATION_90".to_owned(),
                    2 => "ROTATION_180".to_owned(), 3 => "ROTATION_270".to_owned(),
                    other => other.to_string(),
                };
                Ok(format!("Display{{#{} state={} size={}x{} {}}}", value.display_id_for_root(),
                    native_framework::native_display_client::state_to_string(info.state),
                    info.logical_width, info.logical_height, rotation).to_utf16_vec())
            },
            Self::Ime(value) => {
                let mut name = value.area_name();
                name.extend(format!("@{}", Arc::as_ptr(value) as usize as i32).encode_utf16());
                Ok(name)
            },
            Self::Token(value) => Ok(value.area_name()),
            Self::Area(value) => Ok(value.area_name()),
            Self::TaskArea(value) => WindowContainerIdentity::object_to_string_for_remote_token(value.as_ref()),
        }
    }
}

/// The map and the original container listener lists retain the same listener.
/// Its weak container backedge is backed by the live WMS tree and the removal
/// call's scoped strong container. Expiration before onRemoved is an invariant
/// failure, not the original nullable-container condition.
pub(in crate::window_manager) struct WindowContextListener {
    token: SpIBinder,
    token_hash: i32,
    container: Mutex<WeakListenerContainer>,
    controller: Weak<WindowContextListenerController>,
    death: Option<BinderDeathRecipient>,
    death_notified: Arc<AtomicBool>,
    owner_uid: i32,
    window_type: i32,
    options: Option<BundleReference>,
    last_reported_display: Mutex<i32>,
    last_reported_config: Mutex<Option<Configuration>>,
    has_pending_configuration: Mutex<bool>,
    death_unlinked: AtomicBool,
}
impl WindowContextListener {
    fn container(&self) -> Result<ListenerContainer, CallbackFailure> {
        self.container.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade()
    }
    pub(in crate::window_manager) fn on_requested_override_configuration_changed(&self, _config: &dyn native_framework::native_configuration::ConfigurationFieldAccess) {}
    pub(in crate::window_manager) fn on_merged_override_configuration_changed(&self, _config: &dyn native_framework::native_configuration::ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> { self.report_config_to_window_token_client() }
    pub(in crate::window_manager) fn on_display_changed(&self) -> Result<(), CallbackFailure> {
        self.report_config_to_window_token_client()
    }
    fn report_config_to_window_token_client(&self) -> Result<(), CallbackFailure> {
        if self.death.is_none() || self.death_notified.load(Ordering::Acquire) {
            return Err(invalid_client_token(&self.token));
        }
        let container = self.container()?;
        let display = container.display()?;
        if !display.is_ready_for_window_context().map_err(controller_failure)? { return Ok(()); }
        // Preserve Java's short-circuit: evaluate Bundle.getBoolean before querying
        // the live display state. WindowProviderService always receives updates.
        let provider = self.options.as_ref().map(|options|
            options.get_boolean("android.windowContext.isWindowProviderService", false)).transpose()?.unwrap_or(false);
        if !provider && is_suspended_state(display.display_info_for_policy().map_err(controller_failure)?.state) {
            *self.has_pending_configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            return Ok(());
        }
        let config = container.configuration()?;
        // mLastReportedConfig is the original separate setTo copy. The callback
        // below retains mContainer.mFullConfiguration itself, not this field read.
        let display_id = display.display_id_for_root();
        let unchanged = {
            let mut last = self.last_reported_config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            config.snapshot().equals_exact(last.get_or_insert_with(Configuration::default))
        };
        if unchanged && display_id == *self.last_reported_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            return Ok(());
        }
        *self.last_reported_config.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(config.snapshot());
        *self.last_reported_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = display_id;
        match native_framework::native_window_token_client::report_configuration(&self.token, &config, display_id) {
            Ok(()) => {},
            Err(native_framework::native_window_token_client::TokenDeliveryError::Remote(error))
                if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    native_framework::native_protolog_owner::warn_wm_error_strings(1948483534,
                        &"Could not report config changes to the window token client.".to_utf16_vec(), &[])?;
                }
            },
            Err(native_framework::native_window_token_client::TokenDeliveryError::Remote(error)) =>
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
            Err(native_framework::native_window_token_client::TokenDeliveryError::Local(error)) => return Err(error),
        }
        *self.has_pending_configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        Ok(())
    }
    fn unlink_death(&self) -> Result<(), CallbackFailure> {
        if self.death_notified.load(Ordering::Acquire) || self.death_unlinked.load(Ordering::Acquire) { return Ok(()); }
        if let Some(death) = &self.death {
            death.unlink(&self.token).map_err(|error|
                native_framework::native_binder_death::failure::status_to_callback_failure(error.unlink_exception_status()))?;
            self.death_unlinked.store(true, Ordering::Release);
        }
        Ok(())
    }
    fn update_container(self: &Arc<Self>, new: ListenerContainer) -> Result<(), CallbackFailure> {
        let previous = self.container()?;
        if previous.same(&new) { return Ok(()); }
        previous.unregister(self)?;
        *self.container.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = new.downgrade();
        *self.last_reported_config.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self.last_reported_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = -1;
        self.register(new, true)
    }
    fn register(self: &Arc<Self>, container: ListenerContainer, dispatch: bool) -> Result<(), CallbackFailure> {
        if self.death.is_none() || self.death_notified.load(Ordering::Acquire) {
            return Err(invalid_client_token(&self.token));
        }
        let owner = self.controller.upgrade().ok_or_else(|| controller_failure("WindowContextListener controller root lost"))?;
        {
            let mut listeners = owner.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !listeners.iter().any(|entry| entry.token == self.token) {
                // ArrayMap inserts at the end of the equal-hash chain. Neither
                // Binder pointer ordering nor registration order is its valueAt order.
                let index = listeners.partition_point(|entry| entry.token_hash <= self.token_hash);
                listeners.insert(index, self.clone());
            }
        }
        container.register(self.clone(), dispatch)
    }
    fn unregister(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.container()?.unregister(self)?;
        let owner = self.controller.upgrade().ok_or_else(|| controller_failure("WindowContextListener controller root lost"))?;
        let retired = {
            let mut listeners = owner.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| entry.token == self.token).map(|index| listeners.remove(index))
        };
        drop(retired);
        Ok(())
    }
}
impl ConfigurationContainerListener for WindowContextListener {
    fn on_merged_override_configuration_changed(&self, _config: &dyn native_framework::native_configuration::ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> { self.report_config_to_window_token_client() }
}
impl WindowContainerRemovalListener for WindowContextListener {
    fn on_display_changed(&self, _display: Option<&Arc<DisplayContent>>)
        -> Result<(), CallbackFailure> { self.report_config_to_window_token_client() }
    fn on_removed(&self) -> Result<(), CallbackFailure> {
        self.controller.upgrade().ok_or_else(|| controller_failure("WindowContextListener controller root lost"))?
            .on_container_removed(&self.token)
    }
}

/// The original WMS token map, not a recreated Context or Binder identity.
pub(in crate::window_manager) struct WindowContextListenerController {
    listeners: Mutex<Vec<Arc<WindowContextListener>>>,
    service: Weak<WindowManagerService>,
}
impl WindowContextListenerController {
    pub(in crate::window_manager) fn new(service: Weak<WindowManagerService>) -> Arc<Self> {
        Arc::new(Self { listeners: Mutex::new(Vec::new()), service })
    }
    fn listener(&self, token: Option<&SpIBinder>) -> Option<Arc<WindowContextListener>> {
        token.and_then(|token| self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|entry| &entry.token == token).cloned())
    }
    pub(in crate::window_manager) fn has_listener(&self, token: Option<&SpIBinder>) -> bool { self.listener(token).is_some() }
    pub(in crate::window_manager) fn window_type(&self, token: Option<&SpIBinder>) -> i32 {
        self.listener(token).map_or(-1, |listener| listener.window_type)
    }
    pub(in crate::window_manager) fn options(&self, token: Option<&SpIBinder>) -> Option<BundleReference> {
        self.listener(token).and_then(|listener| listener.options.clone())
    }
    pub(in crate::window_manager) fn container(&self, token: Option<&SpIBinder>) -> Result<Option<ListenerContainer>, CallbackFailure> {
        self.listener(token).map(|listener| listener.container()).transpose()
    }
    pub(in crate::window_manager) fn assert_caller_can_modify_listener(&self, token: Option<&SpIBinder>, can_manage: bool, uid: i32)
        -> Result<bool, CallbackFailure> {
        let Some(listener) = self.listener(token) else {
            if native_framework::native_protolog_owner::wm_debug_add_remove_enabled() {
                native_framework::native_protolog_owner::info_wm_debug_add_remove(-1136467585)?;
            }
            return Ok(false);
        };
        if can_manage { return Ok(true); }
        if uid != listener.owner_uid {
            return Err(native_framework::native_throwable_sdk::unsupported_operation_message(Some(
                &format!("Uid mismatch. Caller uid is {}, while the listener's owner is from {}",
                    uid, listener.owner_uid).to_utf16_vec())));
        }
        Ok(true)
    }
    pub(in crate::window_manager) fn dispatch_pending_configuration_if_needed(&self, display_id: i32) -> Result<(), CallbackFailure> {
        let count = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(|| native_framework::native_throwable_sdk::array_index_out_of_bounds_message(
                    Some(&format!("Array index out of range: {}", index).to_utf16_vec())))?;
            if listener.container()?.display()?.display_id_for_root() == display_id
                && *listener.has_pending_configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
                listener.report_config_to_window_token_client()?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn register_system_ui_context(self: &Arc<Self>, token: SpIBinder, container: &Arc<DisplayContent>)
        -> Result<(), CallbackFailure> {
        self.register_window_container_listener(token, ListenerContainer::Display(container.clone()), 1000, -1, None, true)
    }
    #[allow(clippy::too_many_arguments)] // Original registerWindowContainerListener contract.
    pub(in crate::window_manager) fn register_window_container_listener(self: &Arc<Self>, token: SpIBinder, container: ListenerContainer,
        owner_uid: i32, window_type: i32, options: Option<&BundleReference>, dispatch: bool)
        -> Result<(), CallbackFailure> {
        if let Some(existing) = self.listener(Some(&token)) { return existing.update_container(container); }
        let weak = Arc::downgrade(self);
        let service = self.service.clone();
        let identity = token.clone();
        let death_notified = Arc::new(AtomicBool::new(false));
        let callback_notified = death_notified.clone();
        let death = BinderDeathRecipient::new_fallible(move |_| {
            let owner = weak.upgrade().ok_or_else(|| controller_failure("WindowContextListener death controller root lost"))?;
            let service = service.upgrade().ok_or_else(|| controller_failure("WindowContextListener death WMS root lost"))?;
            service.global_lock_for_animator()?.with_lock(|| {
                callback_notified.store(true, Ordering::Release);
                if let Some(listener) = owner.listener(Some(&identity)) { listener.unregister()?; }
                Ok(())
            })
        });
        if let Err(error) = death.link(&token) {
            if error.is_remote_failure() {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    let token_text = client_token_text(Some(&token))?;
                    let container_text = container.description()?;
                    native_framework::native_protolog_owner::error_wm_error_strings(-2014162875,
                        &"Could not register window container listener token=%s, container=%s".to_utf16_vec(),
                        &[Some(&token_text), Some(&container_text)])?;
                }
                return Err(invalid_client_token(&token));
            }
            return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error.original_link_exception_status()));
        }
        let listener = Arc::new(WindowContextListener {
            token_hash: native_framework::native_binder_death::object_identity_hash_code(&token),
            token, container: Mutex::new(container.downgrade()), controller: Arc::downgrade(self),
            death: Some(death), death_notified, owner_uid, window_type, options: options.cloned(),
            last_reported_display: Mutex::new(-1), last_reported_config: Mutex::new(None),
            has_pending_configuration: Mutex::new(false), death_unlinked: AtomicBool::new(false),
        });
        listener.register(container, dispatch)
    }
    pub(in crate::window_manager) fn unregister_window_container_listener(&self, token: &SpIBinder) -> Result<(), CallbackFailure> {
        let Some(listener) = self.listener(Some(token)) else { return Ok(()); };
        listener.unregister()?;
        listener.unlink_death()
    }
    pub(in crate::window_manager) fn on_container_removed(&self, token: &SpIBinder) -> Result<(), CallbackFailure> {
        let Some(listener) = self.listener(Some(token)) else { return Ok(()); };
        if listener.death.is_none() || listener.death_notified.load(Ordering::Acquire) { return Err(invalid_client_token(token)); }
        if let ListenerContainer::Token(window_token) = listener.container()? {
            if window_token.is_from_client()? {
                let service = self.service.upgrade().ok_or_else(|| controller_failure("WindowContextListener WMS root lost"))?;
                let display_id = *listener.last_reported_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(display) = service.root_for_animator().map_err(controller_failure)?.launch_display_content(display_id)? {
                    let area = display.window_context_area_for_type(window_token.window_type()?, window_token.options()?.as_ref(), true)?;
                    return listener.update_container(area);
                }
            }
        }
        listener.unlink_death()?;
        match native_framework::native_window_token_client::report_removed(token) {
            Ok(()) => {},
            Err(native_framework::native_window_token_client::TokenDeliveryError::Remote(error))
                if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                if native_framework::native_protolog_owner::wm_error_enabled() {
                    native_framework::native_protolog_owner::warn_wm_error_strings(90764070,
                        &"Could not report token removal to the window token client.".to_utf16_vec(), &[])?;
                }
            },
            Err(native_framework::native_window_token_client::TokenDeliveryError::Remote(error)) =>
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
            Err(native_framework::native_window_token_client::TokenDeliveryError::Local(error)) => return Err(error),
        }
        listener.unregister()
    }
}
