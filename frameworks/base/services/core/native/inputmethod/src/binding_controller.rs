// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputMethodBindingController's same-instance constructor and startup binding state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::{MethodMap, service::InputMethodManagerService, settings::InputMethodSettings};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_intent, native_package_manager_internal_client};
use native_context_impl::NativeApplicationContext;
use std::sync::{Arc, Mutex, Weak};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_context_impl::{NativeServiceConnection, NativeServiceConnectionCallbacks};
use native_framework::native_input_bind_result::InputBindResult;
use native_framework::native_activity_thread_runtime::BindServiceRequest;
use native_intent::ComponentName;
use crate::input_method::method_invoker::InputMethodInvoker;

const TAG: &str = "InputMethodBindingController";

fn lock<T>(fields: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(|error| error.into_inner())
}

struct Connection { service: Weak<InputMethodManagerService>, visible: bool }
impl Connection {
    fn service(&self) -> Result<Arc<InputMethodManagerService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(|| crate::input_method::boundary(
            "original registered IMMS ServiceConnection owner has been released"))
    }
    fn connected(&self, name: &ComponentName, endpoint: &binder::SpIBinder)
        -> Result<(), CallbackFailure> {
        // The original visible onServiceConnected body is empty.
        if self.visible { return Ok(()); }
        let service = self.service()?;
        native_framework::native_trace_client::trace_begin(32, Some("IMMS.onServiceConnected"));
        {
            let _monitor = crate::input_method::service::IMF_LOCK.lock();
            let binding = service.binding()?;
            let current = lock(&binding.fields).current_intent.clone();
            if current.as_ref().and_then(|intent| intent.component.as_ref()) == Some(name) {
                let target = native_framework::native_input_method_interface::from_binder(endpoint.clone())
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                let method = InputMethodInvoker::create(Some(target))?;
                let retired = std::mem::replace(&mut lock(&binding.fields).current_method, method);
                drop(retired);
                binding.update_current_method_uid()?;
                let token = binding.current_token();
                let Some(token) = token else {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, TAG,
                        "Service connected without a token!");
                    binding.unbind_current_method()?;
                    native_framework::native_trace_client::trace_end(32);
                    return Ok(());
                };
                let selected = binding.selected_id();
                let info = selected.as_deref().and_then(|id| lock(&binding.method_map).get(id).cloned())
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                lock(&binding.fields).supports_stylus_handwriting = info.values().supports_stylus_handwriting;
                service.initialize_ime_locked(binding.current_method().as_ref(), &token)?;
                let uid = lock(&binding.fields).current_method_uid;
                service.schedule_notify_ime_uid_to_audio_service(uid)?;
                service.re_request_current_client_session_locked()?;
                service.perform_on_create_inline_suggestions_request_locked()?;
            }
            service.schedule_reset_stylus_handwriting()?;
        }
        native_framework::native_trace_client::trace_end(32);
        Ok(())
    }
    fn disconnected(&self, name: &ComponentName) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let _monitor = crate::input_method::service::IMF_LOCK.lock();
        if self.visible { return service.invalidate_autofill_session_locked(); }
        let binding = service.binding()?;
        let has_method = lock(&binding.fields).current_method.is_some();
        let matches = has_method && {
            let fields = lock(&binding.fields);
            fields.current_intent.as_ref().and_then(|intent| intent.component.as_ref()) == Some(name)
        };
        if matches {
            lock(&binding.fields).last_bind_time = native_framework::native_handler_runtime::uptime_millis() as i64;
            binding.clear_current_method_and_sessions()?;
            service.clear_input_shown_locked()?;
            service.unbind_current_client_locked(3)?;
        }
        Ok(())
    }
    fn binding_died(&self) -> Result<(), CallbackFailure> {
        // MainConnection inherits ServiceConnection's genuine empty default.
        if !self.visible { return Ok(()); }
        let service = self.service()?;
        let _monitor = crate::input_method::service::IMF_LOCK.lock();
        service.invalidate_autofill_session_locked()?;
        let visible_bound = lock(&service.binding()?.fields).visible_bound;
        if visible_bound {
            service.binding()?.unbind_visible_connection()?;
        }
        Ok(())
    }
}
impl NativeServiceConnectionCallbacks for Connection {
    fn retain_owner_for_dispatch(&self)
        -> Result<Option<Arc<dyn std::any::Any + Send + Sync>>, CallbackFailure> {
        self.service().map(|service| Some(service as Arc<dyn std::any::Any + Send + Sync>))
    }
    fn on_service_connected(&self, name: &ComponentName, endpoint: &binder::SpIBinder) -> Result<(), String> {
        self.connected(name, endpoint).map_err(|error| error.to_string())
    }
    fn on_service_connected_typed(&self, name: &ComponentName, endpoint: &binder::SpIBinder)
        -> Result<(), CallbackFailure> { self.connected(name, endpoint) }
    fn on_service_disconnected(&self, name: &ComponentName) -> Result<(), String> {
        self.disconnected(name).map_err(|error| error.to_string())
    }
    fn on_service_disconnected_typed(&self, name: &ComponentName)
        -> Result<(), CallbackFailure> { self.disconnected(name) }
    fn on_binding_died(&self, _: &ComponentName) -> Result<(), String> {
        self.binding_died().map_err(|error| error.to_string())
    }
    fn on_binding_died_typed(&self, _: &ComponentName)
        -> Result<(), CallbackFailure> { self.binding_died() }
    fn on_null_binding(&self, _: &ComponentName) -> Result<(), String> { Ok(()) }
    fn on_null_binding_typed(&self, _: &ComponentName) -> Result<(), CallbackFailure> { Ok(()) }
}

// Context's original flags, not the flags of the later visible binding.
const IME_CONNECTION_BIND_FLAGS: i32 = 0x0000_0001 | 0x4000_0000 | 0x0000_0004
    | 0x0080_0000 | 0x0008_0000;

pub(super) struct BindingFields {
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) last_bind_time: i64,
    pub(super) has_connection: bool,
    pub(super) current_id: Option<String>,
    pub(super) selected_id: Option<String>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) current_intent: Option<native_intent::Intent>,
    pub(super) current_method: Option<Arc<InputMethodInvoker>>,
    pub(super) current_method_uid: i32,
    pub(super) current_token: Option<binder::SpIBinder>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) sequence: i32,
    pub(super) visible_bound: bool,
    pub(super) supports_stylus_handwriting: bool,
}

pub(super) struct InputMethodBindingController {
    // Inward member binding only. A real ServiceConnection/queued call must retain the
    // original service separately; it may not borrow this Weak as its escaping root.
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) service: Weak<InputMethodManagerService>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) context: NativeApplicationContext,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) method_map: Arc<Mutex<MethodMap>>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) settings: Arc<InputMethodSettings>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) package_manager: Option<Arc<native_package_manager_internal_client::PackageManagerInternal>>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) window_manager: Option<crate::window_manager::window_manager_local_service::WindowManagerInternalBinding>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    pub(super) connection_bind_flags: i32,
    main_connection: NativeServiceConnection,
    visible_connection: NativeServiceConnection,
    pub(super) fields: Mutex<BindingFields>,
}

impl InputMethodBindingController {
    pub(super) fn sequence(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).sequence
    }
    pub(super) fn advance_sequence(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.sequence = fields.sequence.wrapping_add(1);
        if fields.sequence <= 0 { fields.sequence = 1; }
    }
    pub(super) fn set_current_method_not_visible(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let visible_bound = lock(&self.fields).visible_bound;
        if visible_bound {
            self.unbind_visible_connection()?;
        }
        Ok(())
    }

    pub(super) fn set_current_method_visible(&self) -> Result<(), CallbackFailure> {
        let (connected, has_method, visible_bound, last_bind_time, intent) = {
            let fields = lock(&self.fields);
            (fields.has_connection, fields.current_method.is_some(), fields.visible_bound,
                fields.last_bind_time, fields.current_intent.clone())
        };
        if has_method {
            if connected && !visible_bound {
                let intent = intent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let service = self.service.upgrade().expect("caller roots the actual IMMS");
                let bound = service.activity_thread.bind_service_from_context(&self.context,
                    &self.visible_connection, BindServiceRequest { intent,
                        user_id: self.settings.current_user_id(),
                        flags: 0x2c00_1001, instance_name: None })
                    .map_err(|error| error.into_callback_failure())?;
                lock(&self.fields).visible_bound = bound;
            }
        } else if !connected {
            self.bind_current_method()?;
        } else {
            let duration = native_framework::native_handler_runtime::uptime_millis() as i64 - last_bind_time;
            if duration >= 3000 {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    TAG, "Force disconnect/connect to the IME in setCurrentMethodVisible()");
                self.unbind_main_connection()?;
                self.bind_main_connection()?;
            }
        }
        Ok(())
    }
    pub(super) fn unbind_current_method(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let visible_bound = lock(&self.fields).visible_bound;
        if visible_bound {
            self.unbind_visible_connection()?;
        }
        let has_connection = lock(&self.fields).has_connection;
        if has_connection {
            self.unbind_main_connection()?;
        }
        if let Some(token) = self.current_token() {
            let service = self.service.upgrade().expect("caller roots the actual IMMS");
            let display = lock(&service.fields).current_token_display;
            self.window_manager.as_ref().and_then(|binding| binding.upgrade())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_window_token(&token, false, false, display)?;
            let retired = lock(&self.fields).current_token.take();
            drop(retired);
            service.reset_system_ui_locked()?;
        }
        let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_id.take(); drop(retired);
        self.clear_current_method_and_sessions()
    }
    fn clear_current_method_and_sessions(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().expect("caller roots the actual IMMS");
        service.clear_client_sessions_locked()?;
        let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_method.take(); drop(retired);
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_method_uid = -1;
        Ok(())
    }
    pub(super) fn new(service: &Arc<InputMethodManagerService>) -> Self {
        Self { service: Arc::downgrade(service), context: service.context.clone(),
            method_map: service.method_map.clone(), settings: service.settings.clone(),
            package_manager: service.package_manager.clone(),
            window_manager: service.window_manager.clone(),
            connection_bind_flags: IME_CONNECTION_BIND_FLAGS,
            // Original field initialization allocates each anonymous connection
            // once. Every bind/unbind keeps these callback object identities.
            visible_connection: NativeServiceConnection::new(Arc::new(Connection {
                service: Arc::downgrade(service), visible: true })),
            main_connection: NativeServiceConnection::new(Arc::new(Connection {
                service: Arc::downgrade(service), visible: false })),
            fields: Mutex::new(BindingFields { last_bind_time: 0, has_connection: false,
                current_id: None, selected_id: None, current_intent: None,
                current_method: None, current_method_uid: -1, current_token: None,
                sequence: 0, visible_bound: false, supports_stylus_handwriting: false }) }
    }
    pub(super) fn selected_id(&self) -> Option<String> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).selected_id.clone()
    }
    pub(super) fn set_selected_id(&self, value: Option<String>) {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(|error| error.into_inner()).selected_id, value);
        drop(old);
    }
    pub(super) fn current_token(&self) -> Option<binder::SpIBinder> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).current_token.clone()
    }
    pub(super) fn current_method(&self) -> Option<Arc<InputMethodInvoker>> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).current_method.clone()
    }
    fn update_current_method_uid(&self) -> Result<(), CallbackFailure> {
        // Read mCurIntent again at its original call point, after mCurMethod was
        // committed. No storage guard crosses the original package-owner query.
        let package = lock(&self.fields).current_intent.as_ref()
            .and_then(|intent| intent.component.as_ref())
            .map(|component| component.package_name().to_owned())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let uid = self.package_manager.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .package_uid(&package.to_utf16_vec(), 0,
                self.settings.current_user_id())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if uid < 0 {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                TAG, &format!("Failed to get UID for package={package}"));
            lock(&self.fields).current_method_uid = -1;
        } else {
            lock(&self.fields).current_method_uid = uid;
        }
        Ok(())
    }
    pub(super) fn supports_stylus_handwriting(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).supports_stylus_handwriting
    }

    fn unbind_main_connection(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().expect("caller roots the actual IMMS");
        service.activity_thread.unbind_service_from_context(&self.context, &self.main_connection)
            .map_err(|error| error.into_callback_failure())?;
        lock(&self.fields).has_connection = false;
        Ok(())
    }
    fn unbind_visible_connection(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().expect("caller roots the actual IMMS");
        service.activity_thread.unbind_service_from_context(&self.context, &self.visible_connection)
            .map_err(|error| error.into_callback_failure())?;
        lock(&self.fields).visible_bound = false;
        Ok(())
    }
    fn create_ime_binding_intent(&self, component: ComponentName)
        -> Result<native_intent::Intent, CallbackFailure> {
        let mut intent = native_intent::Intent {
            action: Some("android.view.InputMethod".to_owned()), component: Some(component),
            client_label: Some(crate::input_method::service::r::INPUT_METHOD_BINDING_LABEL as i32), ..Default::default()
        };
        // Context.object is already the original RAII Reference; dropping the
        // temporary Context releases that one view, not the binding/Context.
        let context = self.context.for_application_attach();
        let pending = native_framework::native_pending_intent_client::get_activity_immutable_action(
            &context, 0, Some("android.settings.INPUT_METHOD_SETTINGS"))?;
        intent.client_intent = pending.as_ref().map(|pending| pending.as_binder());
        Ok(intent)
    }
    fn bind_main_connection(&self) -> Result<bool, CallbackFailure> {
        let intent = lock(&self.fields).current_intent.clone();
        let Some(intent) = intent else {
            // mMainConnection cannot be null after its original field initializer.
            return Err(crate::input_method::boundary("BindingController null Intent diagnostic needs original ServiceConnection toString"));
        };
        let service = self.service.upgrade().expect("caller roots the actual IMMS");
        let bound = service.activity_thread.bind_service_from_context(&self.context,
            &self.main_connection, BindServiceRequest { intent,
                user_id: self.settings.current_user_id(),
                flags: self.connection_bind_flags as u32 as u64, instance_name: None })
            .map_err(|error| error.into_callback_failure())?;
        lock(&self.fields).has_connection = bound;
        Ok(bound)
    }
    pub(super) fn bind_current_method(&self) -> Result<Arc<InputBindResult>, CallbackFailure> {
        let Some(selected) = self.selected_id() else {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                TAG, "mSelectedMethodId is null!");
            return Ok(native_framework::native_input_bind_result::error_result(6));
        };
        let info = lock(&self.method_map).get(&selected).cloned()
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                &format!("Unknown id: {selected}").to_utf16_vec())))?;
        let component = ComponentName::new(&info.service().service.packageName,
            &info.service().service.className);
        let intent = self.create_ime_binding_intent(component)?;
        let retired = lock(&self.fields).current_intent.replace(intent); drop(retired);
        if self.bind_main_connection()? {
            let retired = lock(&self.fields).current_id.replace(info.id().to_owned()); drop(retired);
            lock(&self.fields).last_bind_time = native_framework::native_handler_runtime::uptime_millis() as i64;
            let service = self.service.upgrade().expect("caller roots the actual IMMS");
            let display = lock(&service.fields).display_to_show_ime;
            let token = native_framework::native_framework_binder_client::new_binder_token()
                .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
            let retired = lock(&self.fields).current_token.replace(token); drop(retired);
            lock(&service.fields).current_token_display = display;
            let token = self.current_token().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.window_manager.as_ref().and_then(|binding| binding.upgrade())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add_window_token(&token, 2011, display, None)?;
            let id = lock(&self.fields).current_id.as_ref().map(|id| id.to_utf16_vec());
            return Ok(InputBindResult::new_unbound(2, id, self.sequence()));
        }
        // This private mCurIntent is only made by createImeBindingIntent. Its
        // two extras always allocate the original Bundle, even for a null PI.
        let intent = lock(&self.fields).current_intent.clone();
        let diagnostic = intent.as_ref().map_or_else(|| "null".to_owned(), |intent|
            format!("Intent {{ {} (has extras) }}", intent.to_short_string()));
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
            "InputMethodManagerService", &format!("Failure connecting to input method service: {diagnostic}"));
        let retired = lock(&self.fields).current_intent.take(); drop(retired);
        Ok(native_framework::native_input_bind_result::error_result(9))
    }
}
