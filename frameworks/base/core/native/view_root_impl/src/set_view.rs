// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original setView entry. The enclosing Root monitor spans this original
//! operation, while short field guards never span a View/Context callback.
//! Session outs are its actual caller objects, including local partial writes.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{input, input_stage, ViewRootImpl};
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ViewParent, ViewReference};
use crate::native_window_manager_layout_params::WindowAttributes;
use crate::native_window_session_client::{AddWindowOutputs, AddWindowRequest};
use std::sync::{Arc, atomic::Ordering::Relaxed};

impl ViewRootImpl {
    /// Original setView(View, LayoutParams, panelParentView, userId).
    /// # Safety
    /// Invoke on this Root's creating Looper with the complete original View,
    /// Context/component and APP image retained through callbacks and cleanup.
    pub unsafe fn set_view(self: &Arc<Self>, view: &ViewReference,
        incoming: &WindowAttributes, panel_parent: Option<&ViewReference>, user_id: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view.is_some() { return Ok(()); }
        self.set_primary_view(Some(view.inward_binding()));
        let current = self.live_view()?;
        let direction = current.view().raw_layout_direction();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view_layout_direction_initial = direction;
        self.fallback_event_handler.get().expect("original fallback handler assigned")
            .set_view(Some(view.inward_binding()));
        let attrs = self.window_attributes.attributes();
        attrs.copy_from(incoming)?;
        {
            let mut package = attrs.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if package.is_none() {
                *package = self.base_package_name.get().expect("original base package assigned")
                    .clone().map(Arc::from);
            }
        }
        attrs.private_flags.fetch_or(1 << 25, Relaxed); // PRIVATE_FLAG_USE_BLAST
        self.set_tag_from_attributes();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .client_window_layout_flags = attrs.flags.load(Relaxed);
        self.set_accessibility_focus(None, None)?;

        let allocation = view.allocation()?;
        if let Some(taker) = allocation.root_surface_taker() {
            let callback = taker.will_take_surface();
            let previous = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).surface_holder_callback,
                callback);
            drop(previous);
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .surface_holder_callback.is_some() {
                // Positive Window.takeSurface requires the actual TakenSurfaceHolder,
                // never a bool standing in for a constructed holder/callback list.
                self.create_taken_surface_holder()?;
            }
        }
        if !attrs.has_manual_surface_insets.load(Relaxed) {
            attrs.set_surface_insets(view.view().z()?, false, true);
        }
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let compatibility = crate::native_display_manager_global::display_compatibility_info(&display)?;
        let translator = crate::native_compatibility_info_translator::Translator::for_info(&compatibility);
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).translator, translator);
        drop(previous);
        if !self.has_taken_surface_holder() {
            self.enable_hardware_acceleration(attrs)?;
            let use_renderer = self.current_renderer().is_some();
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .use_mt_renderer != use_renderer {
                self.end_drag_resizing()?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .use_mt_renderer = use_renderer;
            }
        }
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        let restore = translator.is_some();
        if let Some(translator) = translator {
            self.surface.set_compatibility_translator(Some(translator.as_ref()));
            attrs.backup();
            translator.translate_window_layout(attrs);
        }
        if !compatibility.supports_screen() {
            attrs.private_flags.fetch_or(1 << 7, Relaxed); // PRIVATE_FLAG_COMPATIBLE_WINDOW
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_in_compat_mode = true;
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .soft_input_mode = attrs.soft_input_mode.load(Relaxed);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_attributes_changed = true;
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        self.set_attach_root_view(Some(view.inward_binding()));
        let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .translator.clone();
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .scaling_required = translator.is_some();
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .application_scale = translator.as_ref().map_or(1.0, |value| value.application_scale());
        if let Some(parent) = panel_parent {
            let token = parent.view().application_window_token();
            let previous = std::mem::replace(&mut attach.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).panel_parent_window_token, token);
            drop(previous);
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added = true;
        // Original layout request is OUTSIDE the add try/finally and precedes
        // any server callbacks. A failing request is not caught as an add error.
        self.request_layout()?;
        let channel = if attrs.input_features.load(Relaxed) & 1 == 0 {
            Some(Arc::new(crate::native_framework_input_channel::InputChannel::new_uninitialized()))
        } else { None };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .force_decor_view_visibility = attrs.private_flags.load(Relaxed) & (1 << 13) != 0;
        let current = self.live_view()?;
        let current_allocation = current.allocation()?;
        if let Some(taker) = current_allocation.root_surface_taker() {
            if let Some(pending) = taker.pending_insets_controller() {
                crate::native_pending_insets_controller::PendingInsetsController::from_reference(&pending)
                    .replay_and_attach(self.insets_controller.get().expect("original controller assigned"))?;
            }
        }

        let mut add_stage = "collectViewAttributes";
        let mut binder_failure = None;
        let mut wms_result = None;
        let result = (|| {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .original_window_type = attrs.window_type.load(Relaxed);
            attach.recompute_global_attributes.store(true, Relaxed);
            self.collect_view_attributes()?;
            Self::adjust_layout_params_for_compatibility(attrs);
            add_stage = "controlInsetsForCompatibility";
            self.control_insets_for_compatibility(attrs)?;
            let mut attached = crate::native_rect::Rect::default();
            let mut scale = [1.0];
            let session = self.window_session.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = self.window.get().expect("original W assigned").as_binder();
            let visibility = self.host_visibility();
            let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let types = self.insets_controller.get().expect("original controller assigned")
                .requested_visible_types();
            let mut state = self.temp_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let request = AddWindowRequest { window: Some(window),
                attributes: Some(self.window_attributes.clone()), view_visibility: visibility,
                display_id: display.id(), requested_visible_types: types };
            let mut outs = AddWindowOutputs { input_channel: channel.as_deref(),
                insets_state: &mut state, active_controls: &self.temp_controls,
                attached_frame: &mut attached, size_compat_scale: Some(&mut scale) };
            add_stage = "IWindowSession.addToDisplayAsUser";
            let result = session.add_to_display_as_user_status(&request, user_id, &mut outs)
                .map_err(|status| {
                    // Diagnose this actual call, before its original Status is consumed.
                    // Do not print token/title/package/Parcelable or exception payloads.
                    binder_failure = Some((status.exception_code(), status.service_specific_error(),
                        status.raw_transaction_error()));
                    crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeWindowDiag",
                        &format!("DIAG add caller=ViewRootImpl root={:p} user={user_id} type={} display={} exception={:?} service={} transport={:?} local_lease={} payload=REDACTED",
                            self, attrs.window_type.load(Relaxed), display.id(), status.exception_code(),
                            status.service_specific_error(), status.transaction_error(),
                            status.local_exception().is_some()));
                    native_binder_failure_sdk::status_to_callback_failure(status)
                })?;
            wms_result = Some(result);
            if result < 0 || crate::native_log_output::is_debug_loggable(c"NativeWindowDiag") {
                crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeWindowDiag",
                    &format!("DIAG add return caller=ViewRootImpl root={:p} user={user_id} type={} display={} result={result}",
                        self, attrs.window_type.load(Relaxed), display.id()));
            }
            add_stage = "translateAddOutputs";
            let mut attached = (attached.left <= attached.right && attached.top <= attached.bottom)
                .then_some(attached);
            let translator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .translator.clone();
            if let Some(translator) = translator {
                translator.translate_insets_state_in_screen_to_app_window(Some(&mut state))?;
                translator.translate_source_controls_in_screen_to_app_window(self.temp_controls.get().as_deref())?;
                translator.translate_rect_in_screen_to_app_window(attached.as_mut());
            }
            self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .attached_frame = attached;
            self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .compat_scale = scale[0];
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .inv_compat_scale = 1.0 / scale[0];
            Ok::<_, CallbackFailure>(result)
        })();
        if let Err(failure) = &result {
            // Borrow only declaration metadata supplied by this SAME retained failure.
            // Missing metadata stays UNKNOWN, not a guessed class from Status/text.
            let root = native_throwable_sdk::borrowed_readout(failure)
                .and_then(|readout| readout.root());
            let class = root.as_ref().and_then(|root| root.description.as_ref())
                .and_then(|description| description.resolved_class_name()).unwrap_or("UNKNOWN");
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeWindowDiag",
                &format!("DIAG add failure caller=ViewRootImpl stage={add_stage} user={user_id} type={} throwable={class} membership={:?} original_failure_preserved=true payload=REDACTED",
                    attrs.window_type.load(Relaxed), native_throwable_sdk::catch_membership(failure)));
        }
        // The catch's own failures still reach the original restore finally.
        let handled = (|| match result {
            Ok(result) => Ok(result),
            Err(failure) if native_binder_death::is_remote_callback_failure(&failure)
                || native_throwable_sdk::borrowed_readout(&failure)
                    .map_or(false, |readout| readout.operations.runtime_exception) => {
                self.clear_failed_add(true)?;
                let cause = native_throwable_sdk::retained_cause(&failure)
                    .ok_or_else(|| failure.clone())?;
                let window_type = attrs.window_type.load(Relaxed);
                let diagnostics = match binder_failure {
                    Some((exception, service, transport)) =>
                        format!("binder_exception={exception:?}, binder_status={transport}, service={service}"),
                    None => format!("wms_result={wms_result:?}"),
                };
                let message = format!("Adding window failed ({add_stage}, user={user_id}, type={window_type}, {diagnostics})");
                Err(native_throwable_sdk::runtime_exception_message_cause(Some(
                    &message.to_utf16_vec()), cause))
            }
            Err(failure) => Err(failure),
        })();
        if restore { attrs.restore(); }
        let result = handled?;

        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .always_consume_system_bars = result & 4 != 0;
        let always = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .always_consume_system_bars;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_always_consume_system_bars = always;
        let controller = self.insets_controller.get().expect("original controller assigned");
        controller.on_state_changed_reference(Some(&self.temp_insets))?;
        controller.on_controls_changed(self.temp_controls.get().as_deref())?;
        let mut safe = crate::native_rect::Rect::default();
        controller.state().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_default_display_cutout_safe(&mut safe)?;
        let configuration = self.compat_window_configuration()?;
        let types = controller.requested_visible_types();
        self.window_layout.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .compute_frames(attrs, &controller.state().lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), safe, configuration.bounds,
                configuration.windowing_mode, -1, -1, types, 1.0,
                &mut self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
        self.set_frame(|| self.tmp_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame, true)?;
        self.on_back_invoked_dispatcher.get().expect("original back dispatcher assigned")
            .attach_to_window(self.window_session.clone(), Some(
                self.window.get().expect("original W assigned").client().clone()))?;
        if result < 0 {
            // Unlike the exception catch, the negative-result branch retains mView.
            self.clear_failed_add(false)?;
            if result == -6 { return Ok(()); }
            return Err(self.add_window_failure(result, attrs)?);
        }
        self.register_listeners()?;
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = crate::native_display_manager_global::display_state(&display)?;
        attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display_state = state;
        if result & 8 != 0 {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).use_blast_adapter = true;
        }
        if let Some(taker) = allocation.root_surface_taker() {
            let previous = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).input_queue_callback,
                taker.will_take_input_queue());
            drop(previous);
        }
        if let Some(channel) = channel {
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .input_queue_callback.is_some() { self.create_input_queue()?; }
            let receiver = input::WindowInputEventReceiver::new(self, channel)?;
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .input_receiver.replace(receiver);
            drop(previous);
            self.install_input_metrics_observer()?;
            let source = self.live_view()?.view().unbuffered_input_source();
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .unbuffered_input_source = source;
        }
        let parent: Arc<dyn ViewParent> = self.clone();
        // The sole WMG caller published this same Root in its original mRoots
        // before setView. Record that actual parent role at the original
        // assignParent point; independent Root captures keep their own sources.
        view.view().assign_window_root_parent(&parent, &self.reference())?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .added_touch_mode = result & 1 != 0;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .app_visible = result & 2 != 0;
        if self.accessibility.get().expect("original AccessibilityManager assigned").is_enabled()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
        {
            self.ensure_accessibility_connection()?;
            self.set_accessibility_window_attributes_if_needed()?;
        }
        if view.view().important_for_accessibility() == 0 {
            view.view().set_important_for_accessibility(1)?;
        }
        self.create_input_pipeline(attrs)?;
        let (removed, visible) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.removed, fields.app_visible)
        };
        if !removed || !visible { self.request_animators_enabled(visible)?; }
        Ok(())
    }

    pub(super) fn live_view(&self) -> Result<ViewReference, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()
    }

    fn set_tag_from_attributes(&self) {
        let title = self.window_attributes.attributes().get_title();
        // Java split("\\.") removes trailing empty strings, but preserves the
        // empty-input single element. A title containing only dots leaves mTag unchanged.
        let pieces: Vec<&[u16]> = if title.is_empty() { vec![&[]] } else {
            let end = title.iter().rposition(|unit| *unit != b'.' as u16).map_or(0, |index| index + 1);
            if end == 0 { Vec::new() } else { title[..end].split(|unit| *unit == b'.' as u16).collect() }
        };
        if let Some(last) = pieces.last() {
            let mut tag: Vec<u16> = "VRI[".to_utf16_vec();
            tag.extend_from_slice(last);
            tag.push(b']' as u16);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag = tag;
        }
    }

    unsafe fn clear_failed_add(&self, clear_view: bool) -> Result<(), CallbackFailure> {
        if clear_view {
            // Original exception catch clears mAdded, then mView, before AttachInfo.
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added = false;
            self.set_primary_view(None);
        }
        self.set_attach_root_view(None);
        if !clear_view {
            // The negative-result branch clears AttachInfo first and retains mView.
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added = false;
        }
        self.fallback_event_handler.get().expect("original fallback handler assigned").set_view(None);
        self.unschedule_traversals()?;
        self.set_accessibility_focus(None, None)
    }

    unsafe fn create_input_pipeline(self: &Arc<Self>, attrs: &WindowAttributes) -> Result<(), CallbackFailure> {
        use input_stage::Kind;
        let title = attrs.get_title();
        let synthetic = input_stage::InputStage::new(self, Kind::Synthetic, None, None)?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .synthetic_input_stage.replace(synthetic.clone());
        drop(previous);
        let view_post = input_stage::InputStage::new(self, Kind::ViewPostIme, Some(synthetic), None)?;
        let counter = |prefix: &str| {
            let mut result: Vec<u16> = prefix.to_utf16_vec();
            result.extend_from_slice(&title); result
        };
        let native_post = input_stage::InputStage::new(self, Kind::NativePostIme, Some(view_post),
            Some(counter("aq:native-post-ime:")))?;
        let early = input_stage::InputStage::new(self, Kind::EarlyPostIme, Some(native_post), None)?;
        let ime = input_stage::InputStage::new(self, Kind::Ime, Some(early.clone()), Some(counter("aq:ime:")))?;
        let view_pre = input_stage::InputStage::new(self, Kind::ViewPreIme, Some(ime), None)?;
        let native_pre = input_stage::InputStage::new(self, Kind::NativePreIme, Some(view_pre),
            Some(counter("aq:native-pre-ime:")))?;
        let (old_first, old_post) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let first = fields.first_input_stage.replace(native_pre);
            let post = fields.first_post_ime_input_stage.replace(early);
            fields.pending_input_event_counter_name = counter("aq:pending:");
            (first, post)
        };
        drop((old_first, old_post));
        Ok(())
    }

    unsafe fn add_window_failure(&self, result: i32, attrs: &WindowAttributes)
        -> Result<CallbackFailure, CallbackFailure> {
        let (class, mut message) = match result {
            -1 | -2 | -3 | -4 => {
                let token = attrs.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let mut message = if result == -4 { "Unable to add window -- app for token " }
                    else { "Unable to add window -- token " }.to_utf16_vec();
                message.extend(self.window_token_text(token.as_ref())?);
                message.extend(match result {
                    -1 | -2 => " is not valid; is your activity running?",
                    -3 => " is not for an application",
                    -4 => " is exiting",
                    _ => unreachable!(),
                }.encode_utf16());
                ("android.view.WindowManager$BadTokenException", message)
            },
            -5 => {
                let mut message = "Unable to add window -- window ".to_utf16_vec();
                message.extend(self.window.get().expect("original W assigned").to_string_utf16()?);
                message.extend(" has already been added".encode_utf16());
                ("android.view.WindowManager$BadTokenException", message)
            },
            -7 | -8 | -9 | -10 | -11 => {
                let mut message = if result == -11 { "Unable to add Window " }
                    else { "Unable to add window " }.to_utf16_vec();
                message.extend(self.window.get().expect("original W assigned").to_string_utf16()?);
                match result {
                    -7 => {
                        message.extend(" -- another window of type ".encode_utf16());
                        message.extend(self.window_attributes.attributes().window_type.load(Relaxed).to_string().encode_utf16());
                        message.extend(" already exists".encode_utf16());
                    },
                    -8 => {
                        message.extend(" -- permission denied for window type ".encode_utf16());
                        message.extend(self.window_attributes.attributes().window_type.load(Relaxed).to_string().encode_utf16());
                    },
                    -9 => message.extend(" -- the specified display can not be found".encode_utf16()),
                    -10 => {
                        message.extend(" -- the specified window type ".encode_utf16());
                        message.extend(self.window_attributes.attributes().window_type.load(Relaxed).to_string().encode_utf16());
                        message.extend(" is not valid".encode_utf16());
                    },
                    -11 => message.extend(" -- requested userId is not valid".encode_utf16()),
                    _ => unreachable!(),
                }
                (if matches!(result, -9 | -10) { "android.view.WindowManager$InvalidDisplayException" }
                    else { "android.view.WindowManager$BadTokenException" }, message)
            },
            _ => return Ok(native_throwable_sdk::runtime_exception_message(Some(
                &format!("Unable to add window -- unknown error code {result}").to_utf16_vec()))),
        };
        // These concrete ADD_* throw branches instantiate the original BadTokenException.
        // InvalidDisplay (-9/-10) and unknown Native failures acquire no such fact.
        let membership = if matches!(result, -1 | -2 | -3 | -4 | -5 | -7 | -8 | -11) {
            Some(native_throwable_text_abi::CatchMembership::WindowManagerBadToken)
        } else { None };
        message.extend(format!(" (WMS result {result})").encode_utf16());
        Ok(super::framework_exception(class, Some(&message), membership))
    }

    unsafe fn window_token_text(&self, token: Option<&binder::SpIBinder>)
        -> Result<Vec<u16>, CallbackFailure> {
        let Some(token) = token else { return Ok("null".to_utf16_vec()); };
        if token.is_remote() {
            let identity = native_binder_death::object_identity_hash_code(token) as u32;
            return Ok(format!("android.os.BinderProxy@{identity:x}").to_utf16_vec());
        }
        if *token == self.window.get().expect("original W assigned").as_binder() {
            return self.window.get().expect("original W assigned").to_string_utf16();
        }
        if token == self.leash_token.get().expect("original leash assigned") {
            let identity = native_binder_death::object_identity_hash_code(token) as u32;
            return Ok(format!("android.os.Binder@{identity:x}").to_utf16_vec());
        }
        // A local user/owner Binder may have a real subclass/toString override.
        // It must come from that actual producer, not a guessed base class.
        self.local_window_token_text(token)
    }
}

impl ViewRootImpl {
    pub(super) fn set_primary_view(&self, value: Option<crate::native_view::ViewBinding>) {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).view, value);
        drop(old);
    }
    pub(super) fn set_attach_root_view(&self, value: Option<crate::native_view::ViewBinding>) {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let old = {
            // Publish the original weak alias and its same-allocation owner in
            // one storage read interval. No callback or final release runs here.
            let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut owner = self.attached_root_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.root_view = value.as_ref().map(crate::native_view::ViewBinding::weak_binding);
            std::mem::replace(&mut *owner, value)
        };
        drop(old);
    }
}
