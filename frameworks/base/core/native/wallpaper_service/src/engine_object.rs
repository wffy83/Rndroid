// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/wallpaper/WallpaperService.java
// Copyright (C) 2009 The Android Open Source Project

//! The allocating WallpaperService.Engine field owner. Native field borrows
//! are short and end before original Binder/virtual calls. They are not a new
//! Android monitor; only offset/command state uses the original Engine.mLock.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_wallpaper_service::wrappers::{EngineWrapper, WallpaperService};
use native_application_abi::Reference;
use crate::native_base_surface_holder::{BaseSurfaceHolder, Hooks};
use crate::native_configuration::MergedConfiguration;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_rect::Rect;
use crate::native_surface_control_client::SurfaceControl;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};

const WANTS_OFFSET_NOTIFICATIONS: i32 = 1 << 2;
const SHOW_FOR_ALL_USERS: i32 = 1 << 4;
const USE_BLAST: i32 = 1 << 25;
static ENABLE_WALLPAPER_DIMMING: once_cell::sync::OnceCell<bool> = once_cell::sync::OnceCell::new();
pub(crate) mod r { include!(concat!(env!("OUT_DIR"), "/wallpaper_engine_resource_ids.rs")); }

// WallpaperService's original static initializer precedes its instance fields.
pub(crate) fn initialize_class() -> Result<(), CallbackFailure> {
    ENABLE_WALLPAPER_DIMMING.get_or_try_init(|| native_system_properties::get_boolean(
        "persist.debug.enable_wallpaper_dimming", true).map_err(CallbackFailure::new))?;
    Ok(())
}

// The original unguarded Engine fields. Rust's short data borrow is not held
// over another owner, a queued operation, a virtual call or a last release.
pub(crate) struct Fields {
    pub(crate) wrapper: Option<Weak<EngineWrapper>>,
    pub(crate) connection: Option<binder::Strong<dyn crate::native_wallpaper_service::connection::IWallpaperConnection>>,
    pub(crate) window_token: Option<binder::SpIBinder>,
    pub(crate) initializing: bool,
    pub(crate) visible: bool,
    pub(crate) screen_turning_on: bool,
    pub(crate) reported_visible: bool,
    pub(crate) destroyed: bool,
    pub(crate) frozen_requested: bool,
    pub(crate) created: bool,
    pub(crate) surface_created: bool,
    pub(crate) is_creating: bool,
    pub(crate) drawing_allowed: bool,
    pub(crate) offsets_changed: bool,
    pub(crate) fixed_size_allowed: bool,
    pub(crate) should_dim: bool,
    pub(crate) should_dim_by_default: bool,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) format: i32,
    pub(crate) kind: i32,
    pub(crate) current_width: i32,
    pub(crate) current_height: i32,
    pub(crate) window_flags: i32,
    pub(crate) window_private_flags: i32,
    pub(crate) current_window_flags: i32,
    pub(crate) current_window_private_flags: i32,
    pub(crate) display: Option<native_display_client::Display>,
    pub(crate) display_context: Option<crate::native_window_context::WindowContext>,
    pub(crate) display_state: i32,
    pub(crate) wallpaper_dim_amount: f32,
    pub(crate) previous_wallpaper_dim_amount: f32,
    pub(crate) default_dim_amount: f32,
    pub(crate) last_process_local_colors_timestamp: i64,
    pub(crate) screenshot_surface_control: Option<Arc<SurfaceControl>>,
    pub(crate) surface_control: Option<Arc<SurfaceControl>>,
    pub(crate) bbq_surface_control: Option<Arc<SurfaceControl>>,
    pub(crate) blast_buffer_queue: Option<Arc<crate::native_blast_buffer_queue::BLASTBufferQueue>>,
    pub(crate) session: Option<crate::native_window_session_client::WindowSession>,
}

// Engine.mLock state, separate from the field-borrow lock above.
pub(crate) struct OffsetFields {
    pub(crate) enqueued: bool,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) x_step: f32,
    pub(crate) y_step: f32,
    pub(crate) pending_sync: bool,
    pub(crate) zoom: f32,
    pub(crate) ambient: bool,
    pub(crate) pending_move: Option<Arc<crate::native_motion_event::MotionEvent>>,
}

/// Original Engine superclass allocation. Its resident subclass binding is
/// weak; the wrapper's class object, accepted work and external native peers
/// own their actual enclosing source separately, rather than a self-pinning
/// Engine -> subclass -> Engine cycle.
pub struct Engine {
    pub(crate) same: Weak<Self>,
    pub(crate) service: Weak<WallpaperService>,
    pub(crate) fields: Mutex<Fields>,
    pub(crate) win_frames: Arc<Mutex<crate::native_client_window_frames::ClientWindowFrames>>,
    pub(crate) dispatched_content_insets: Arc<Mutex<Rect>>,
    pub(crate) dispatched_stable_insets: Arc<Mutex<Rect>>,
    pub(crate) dispatched_display_cutout: Mutex<Option<crate::native_display_geometry_value_client::DefaultCutout>>,
    pub(crate) insets_state: Arc<Mutex<crate::native_insets_state::InsetsState>>,
    pub(crate) temp_controls: crate::native_insets_source_control::Array,
    pub(crate) merged_configuration: Arc<MergedConfiguration>,
    pub(crate) sync_seq_id_bundle: crate::native_bundle_object::BundleReference,
    pub(crate) surface_size: Mutex<(i32, i32)>,
    pub(crate) last_surface_size: Mutex<(i32, i32)>,
    // Original preview reposition fields (WallpaperService.java1474–1482).
    // Their construction/retirement remains here; non-preview Image does not
    // call that still-unpaired operation. No fake read enables preview.
    #[allow(dead_code)]
    pub(crate) temporary_matrix: Mutex<crate::native_graphics_matrix_client::Matrix>,
    #[allow(dead_code)]
    pub(crate) temporary_matrix_values: Mutex<[f32; 9]>,
    pub(crate) layout: Arc<crate::native_window_manager_layout_params::WindowAttributes>,
    pub(crate) offsets: parking_lot::ReentrantMutex<std::cell::RefCell<OffsetFields>>,
    pub(crate) process_local_colors_pending: AtomicBool,
    pub(crate) main_handler: Handler,
    pub(crate) clock: fn() -> u64,
    pub(crate) holder: Arc<BaseSurfaceHolder>,
    pub(crate) window: Arc<crate::native_wallpaper_service::engine_window::WallpaperWindow>,
    pub(crate) display_listener: Arc<EngineDisplayListener>,
    pub(crate) input_receiver: Mutex<Option<Arc<crate::native_input_event_receiver::InputEventReceiver>>>,
    pub(crate) input_callbacks: Arc<crate::native_wallpaper_service::engine_input::WallpaperInputCallbacks>,
    subclass: Mutex<Option<Weak<dyn crate::native_wallpaper_service::engine_subclass::EngineCallbacks>>>,
}

impl Engine {
    /// Original no-arg Engine constructor: Handler.getMain is evaluated as the
    /// delegated constructor argument BEFORE Engine's field initializers. It
    /// is the existing class cache, not a new Handler on this engine worker.
    pub fn construct(service: &Arc<WallpaperService>) -> Result<Arc<Self>, CallbackFailure> {
        let main_handler = crate::native_handler_runtime_owner::main_handler_class_reference()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
                &"looper must not be null".to_utf16_vec())))?;
        let main_handler = unsafe { Handler::from_owned_native_handle(main_handler) };
        // Preserve allocating-owner initializer order. All references below
        // are the original final field objects, not getter snapshots.
        let win_frames = Arc::new(Mutex::new(Default::default()));
        let dispatched_content_insets = Arc::new(Mutex::new(Rect::default()));
        let dispatched_stable_insets = Arc::new(Mutex::new(Rect::default()));
        let dispatched_display_cutout = Mutex::new(Some(crate::native_display_geometry_value_client::DefaultCutout::new()));
        let insets_state = Arc::new(Mutex::new(crate::native_insets_state::InsetsState::new()));
        let temp_controls = Default::default();
        let merged_configuration = Arc::new(MergedConfiguration::empty());
        let sync_seq_id_bundle = crate::native_bundle_object::BundleReference::new();
        let surface_size = Mutex::new((0, 0));
        let last_surface_size = Mutex::new((0, 0));
        let temporary_matrix = Mutex::new(crate::native_graphics_matrix_client::Matrix::new());
        let temporary_matrix_values = Mutex::new([0.0; 9]);
        let layout = Arc::new(crate::native_window_manager_layout_params::WindowAttributes::default());
        let surface_control = SurfaceControl::new_uninitialized();
        let holder = BaseSurfaceHolder::new();
        holder.initialize_requested_format(2); // original anonymous RGBX_8888 initializer
        let engine = Arc::new_cyclic(|same| Self {
            same: same.clone(), service: Arc::downgrade(service),
            fields: Mutex::new(Fields {
                wrapper: None, connection: None, window_token: None,
                initializing: true, visible: false, screen_turning_on: false,
                reported_visible: false, destroyed: false, frozen_requested: false,
                created: false, surface_created: false, is_creating: false,
                drawing_allowed: false, offsets_changed: false, fixed_size_allowed: false,
                should_dim: false, should_dim_by_default: false,
                width: 0, height: 0, format: 0, kind: 0, current_width: 0, current_height: 0,
                window_flags: 0x10, window_private_flags: WANTS_OFFSET_NOTIFICATIONS | USE_BLAST,
                current_window_flags: 0x10,
                current_window_private_flags: WANTS_OFFSET_NOTIFICATIONS | USE_BLAST,
                display: None, display_context: None, display_state: 0,
                wallpaper_dim_amount: 0.05, previous_wallpaper_dim_amount: 0.05,
                default_dim_amount: 0.05, surface_control: Some(surface_control),
                bbq_surface_control: None, blast_buffer_queue: None, session: None,
                last_process_local_colors_timestamp: 0, screenshot_surface_control: None,
            }),
            win_frames, dispatched_content_insets, dispatched_stable_insets, dispatched_display_cutout,
            insets_state, temp_controls, merged_configuration, sync_seq_id_bundle,
            surface_size, last_surface_size, temporary_matrix, temporary_matrix_values, layout,
            offsets: parking_lot::ReentrantMutex::new(std::cell::RefCell::new(OffsetFields {
                enqueued: false, x: 0.0, y: 0.0, x_step: 0.0, y_step: 0.0,
                pending_sync: false, zoom: 0.0, ambient: false, pending_move: None,
            })),
            process_local_colors_pending: AtomicBool::new(false),
            main_handler, clock: native_handler_runtime::elapsed_realtime_millis, holder,
            subclass: Mutex::new(None),
            window: crate::native_wallpaper_service::engine_window::WallpaperWindow::new(same.clone()),
            display_listener: Arc::new(EngineDisplayListener { engine: same.clone() }),
            input_receiver: Mutex::new(None),
            input_callbacks: Arc::new(crate::native_wallpaper_service::engine_input::WallpaperInputCallbacks::new(same.clone())),
        });
        let hooks: Arc<dyn Hooks> = engine.clone();
        engine.holder.bind_hooks(&hooks);
        Ok(engine)
    }
    pub(crate) fn bind_subclass(&self, subclass: &Arc<dyn crate::native_wallpaper_service::engine_subclass::EngineCallbacks>) {
        let retired = self.subclass.lock().unwrap().replace(Arc::downgrade(subclass));
        drop(retired);
    }
    pub(crate) fn subclass(&self) -> Result<Arc<dyn crate::native_wallpaper_service::engine_subclass::EngineCallbacks>, CallbackFailure> {
        self.subclass.lock().unwrap().as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| boundary("Engine lost its actual constructor-issued subclass"))
    }
    pub(crate) fn destroyed(&self) -> bool { self.fields.lock().unwrap().destroyed }
    pub(crate) fn visible(&self) -> bool { self.fields.lock().unwrap().visible }
    pub(crate) fn original_wrapper(&self) -> Result<Arc<EngineWrapper>, CallbackFailure> {
        self.fields.lock().unwrap().wrapper.as_ref().and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn enclosing_service(&self) -> Result<Arc<WallpaperService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(|| boundary("actual enclosing WallpaperService was released"))
    }
    fn same_engine(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.same.upgrade().ok_or_else(|| boundary("active Engine lost its constructor allocation"))
    }
    pub(crate) fn attach(&self, wrapper: &Arc<EngineWrapper>) -> Result<(), CallbackFailure> {
        if self.destroyed() { return Ok(()); }
        {
            let mut fields = self.fields.lock().unwrap();
            fields.wrapper = Some(Arc::downgrade(wrapper));
            fields.connection = wrapper.connection();
            fields.window_token = wrapper.token.clone();
        }
        self.holder.set_size_from_layout()?;
        self.fields.lock().unwrap().initializing = true;
        let session = crate::native_window_manager_global_session::get_window_session()?;
        let retired = std::mem::replace(&mut self.fields.lock().unwrap().session, session.clone());
        drop(retired);
        self.window.set_session(session);
        let context = self.enclosing_service()?.context()?;
        *self.layout.package_name.lock().unwrap() = Some(
            context.package_name().to_utf16_vec().into());
        let listener: Arc<dyn crate::native_display_manager_client::DisplayListener> =
            Arc::new(RegisteredDisplayListener {
                listener: self.display_listener.clone(), _source: self.retained_service_shared()?,
            });
        wrapper.display_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_display_listener(listener, &wrapper.display_listener_handler()?)
            .map_err(display_failure)?;
        let display = wrapper.display();
        self.fields.lock().unwrap().display = display.clone();
        let display_context = context.create_display_context(display.clone())?;
        let window_context = crate::native_window_context::WindowContext::create(&display_context, 2013, None)?;
        self.fields.lock().unwrap().display_context = Some(window_context.clone());
        let resources = window_context.base().context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dim = resources.float(r::CONFIG_WALLPAPERDIMAMOUNT)
            .map_err(|error| error.into_callback_failure())?;
        {
            let mut fields = self.fields.lock().unwrap();
            fields.default_dim_amount = dim;
            fields.wallpaper_dim_amount = dim;
            fields.previous_wallpaper_dim_amount = dim;
        }
        let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = crate::native_display_manager_global::display_committed_state(&display)?;
        self.fields.lock().unwrap().display_state = state;
        // The second original getResources/getConfiguration is not folded into
        // the previous float read. Resources.setImpl may change its result.
        let resources = window_context.base().context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = unsafe { crate::native_system_resources::reference_configuration(
            resources.borrowed_handle()) }.map_err(|error| error.into_callback_failure())?;
        self.merged_configuration.set_override_configuration_owned(&configuration, false)?;
        native_trace_client::trace_begin(1 << 12, Some("WPMS.Engine.onCreate"));
        self.subclass()?.on_create()?;
        native_trace_client::trace_end(1 << 12);
        self.fields.lock().unwrap().initializing = false;
        self.fields.lock().unwrap().reported_visible = false;
        native_trace_client::trace_begin(1 << 12, Some("WPMS.Engine.updateSurface"));
        self.update_surface(false, false, false)?;
        native_trace_client::trace_end(1 << 12);
        Ok(())
    }
    pub(crate) fn report_surface_destroyed(&self) -> Result<(), CallbackFailure> {
        let created = {
            let mut fields = self.fields.lock().unwrap();
            let created = fields.surface_created;
            if created { fields.surface_created = false; }
            created
        };
        if !created { return Ok(()); }
        self.holder.unget_callbacks();
        if let Some(callbacks) = self.holder.get_callbacks() {
            for callback in callbacks { callback.surface_destroyed(&self.holder)?; }
        }
        self.subclass()?.on_surface_destroyed()
    }
    pub(crate) fn update_dimming(&self, amount: f32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap();
            if amount == fields.wallpaper_dim_amount { return Ok(()); }
            fields.wallpaper_dim_amount = java_max_float(fields.default_dim_amount, amount);
            fields.should_dim = amount != 0.0 || fields.should_dim_by_default;
        }
        self.update_surface_dimming()
    }
    fn update_surface_dimming(&self) -> Result<(), CallbackFailure> {
        if !*ENABLE_WALLPAPER_DIMMING.get().expect("WallpaperService class initialized") {
            return Ok(());
        }
        let (surface, previous, dim, should_dim) = {
            let fields = self.fields.lock().unwrap();
            (fields.bbq_surface_control.clone(), fields.previous_wallpaper_dim_amount,
                fields.wallpaper_dim_amount, fields.should_dim)
        };
        let Some(surface) = surface else { return Ok(()); };
        let transaction = Arc::new(Mutex::new(crate::native_surface_control_client::Transaction::new()));
        if (!self.original_wrapper()?.preview && should_dim) || previous != dim {
            verbose(&format!("Setting wallpaper dimming: {}", native_float_sdk::to_string(dim)))?;
            let animator = crate::native_value_animator::ValueAnimator::of_float_pair(previous, dim);
            animator.set_duration(300)?;
            animator.add_update_listener(Arc::new(DimUpdate { engine: self.same.clone(), transaction }));
            animator.add_listener(Arc::new(DimEnd { engine: self.same.clone() }));
            animator.start(&self.retained_service_source()?)?;
        } else {
            verbose("Setting wallpaper dimming: 0")?;
            transaction.lock().unwrap().set_alpha(&surface, 1.0)?.apply();
            self.update_surface(false, false, true)?;
        }
        // Animator.start may synchronously call listeners. Read the live field
        // again at the original tail rather than storing an earlier snapshot.
        let mut fields = self.fields.lock().unwrap();
        fields.previous_wallpaper_dim_amount = fields.wallpaper_dim_amount;
        Ok(())
    }
    pub(crate) fn process_local_colors(&self) -> Result<(), CallbackFailure> {
        if self.process_local_colors_pending.compare_exchange(false, true,
            Ordering::SeqCst, Ordering::SeqCst).is_err() { return Ok(()); }
        let now = (self.clock)() as i64;
        let elapsed = now.wrapping_sub(self.fields.lock().unwrap().last_process_local_colors_timestamp);
        let wait = 0_i64.max(2_000_i64.wrapping_sub(elapsed));
        let task = LocalColorsTask { engine: self.same_engine()?, timestamp: now.wrapping_add(wait),
            _source: self.retained_service_shared()? };
        match self.main_handler.typed(Arc::new(LocalColorsDispatch)).send_delayed(
            task, wait as u64, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original post's false is ignored
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn process_local_colors_internal(&self) -> Result<(), CallbackFailure> {
        if self.subclass()?.supports_local_color_extraction() { return Ok(()); }
        Err(boundary("unselected Engine default local-color screenshot path is not paired"))
    }
    pub(crate) fn session(&self) -> Result<crate::native_window_session_client::WindowSession, CallbackFailure> {
        self.fields.lock().unwrap().session.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn request_animators(&self, visible: bool) -> Result<(), CallbackFailure> {
        let requestor: Arc<dyn std::any::Any + Send + Sync> = self.same_engine()?;
        crate::native_animation_handler::AnimationHandler::request_animators_enabled(visible, Some(&requestor))
    }
    pub(crate) fn detach(&self) -> Result<(), CallbackFailure> {
        if self.destroyed() { return Ok(()); }
        let requestor: Arc<dyn std::any::Any + Send + Sync> = self.same_engine()?;
        crate::native_animation_handler::AnimationHandler::remove_requestor(Some(&requestor))?;
        self.fields.lock().unwrap().destroyed = true;
        let wrapper = self.fields.lock().unwrap().wrapper.as_ref().and_then(Weak::upgrade);
        if let Some(manager) = wrapper.and_then(|wrapper| wrapper.display_manager()) {
            let listener: Arc<dyn crate::native_display_manager_client::DisplayListener> = self.display_listener.clone();
            manager.unregister_display_listener(&listener).map_err(display_failure)?;
        }
        if self.visible() {
            self.fields.lock().unwrap().visible = false;
            // Selected CanvasEngine does not override Engine.onVisibilityChanged,
            // whose actual superclass body is empty.
        }
        self.report_surface_destroyed()?;
        self.subclass()?.on_destroy()?;
        if self.fields.lock().unwrap().created {
            let receiver = self.input_receiver.lock().unwrap().clone();
            if let Some(receiver) = receiver {
                receiver.dispose();
                let retired = self.input_receiver.lock().unwrap().take();
                drop(retired);
            }
            let result = self.session()?.remove_status(Some(&self.window.binder()?.as_binder()));
            catch_remote(result)?;
            self.holder.surface().release()?;
            let queue = self.fields.lock().unwrap().blast_buffer_queue.clone();
            if let Some(queue) = queue {
                queue.destroy()?;
                let retired = self.fields.lock().unwrap().blast_buffer_queue.take();
                drop(retired);
            }
            let surface = self.fields.lock().unwrap().bbq_surface_control.clone();
            if let Some(surface) = surface {
                crate::native_surface_control_client::Transaction::new().remove(&surface)?.apply();
                let retired = self.fields.lock().unwrap().bbq_surface_control.take();
                drop(retired);
            }
            self.fields.lock().unwrap().created = false;
        }
        let surface = self.fields.lock().unwrap().surface_control.clone();
        if let Some(surface) = surface {
            surface.release()?;
            let retired = self.fields.lock().unwrap().surface_control.take();
            drop(retired);
        }
        Ok(())
    }
    pub(crate) fn desired_size_changed(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        if !self.destroyed() {
            *self.original_wrapper()?.requested_size.lock().unwrap() = (width, height);
            // CanvasEngine does not override the empty onDesiredSizeChanged.
            self.do_offsets_changed(true)?;
        }
        Ok(())
    }
    pub(crate) fn display_padding_changed(&self, padding: Option<crate::native_wallpaper_service::Rectangle>)
        -> Result<(), CallbackFailure> {
        if self.destroyed() { return Ok(()); }
        let target = self.original_wrapper()?.display_padding.clone();
        // Rect.equals(null) is false; the following set(null), not equals,
        // throws at the original location while leaving its fields untouched.
        let incoming = padding.as_ref().map(|value| *value.lock().unwrap());
        if incoming.as_ref() != Some(&*target.lock().unwrap()) {
            *target.lock().unwrap() = incoming.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.update_surface(true, false, false)?;
        }
        Ok(())
    }
    pub(crate) fn screen_turning_on_changed(&self, turning_on: bool) -> Result<(), CallbackFailure> {
        if !self.destroyed() {
            self.fields.lock().unwrap().screen_turning_on = turning_on;
            self.report_visibility(false)?;
        }
        Ok(())
    }
    pub(crate) fn visibility_changed(&self, visible: bool) -> Result<(), CallbackFailure> {
        if self.destroyed() { return self.request_animators(visible); }
        self.fields.lock().unwrap().visible = visible;
        self.report_visibility(false)?;
        if self.fields.lock().unwrap().reported_visible { self.process_local_colors()?; }
        Ok(())
    }
    fn report_visibility(&self, force: bool) -> Result<(), CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap();
            if fields.screenshot_surface_control.is_some() && fields.visible { return Ok(()); }
        }
        if self.destroyed() { return Ok(()); }
        let display = self.fields.lock().unwrap().display.clone();
        let state = display.map_or(Ok(0), |display|
            crate::native_display_manager_global::display_committed_state(&display))?;
        let visible = {
            let mut fields = self.fields.lock().unwrap();
            fields.display_state = state;
            let visible = fields.visible && matches!(state, 2 | 5 | 6) && !fields.screen_turning_on;
            if fields.reported_visible == visible && !force { return Ok(()); }
            fields.reported_visible = visible;
            visible
        };
        if visible {
            self.do_offsets_changed(false)?;
            self.update_surface(false, false, false)?;
        }
        // CanvasEngine inherits the original empty onVisibilityChanged body.
        {
            let fields = self.fields.lock().unwrap();
            if fields.reported_visible && fields.frozen_requested {
                return Err(boundary("unselected Wallpaper Engine freeze is not paired"));
            }
        }
        self.request_animators(visible)
    }
    pub(crate) fn ambient_mode_changed(&self, ambient: bool, _duration: i64) -> Result<(), CallbackFailure> {
        if !self.destroyed() {
            self.offsets.lock().borrow_mut().ambient = ambient;
            // CanvasEngine inherits Engine.onAmbientModeChanged's empty body.
        }
        Ok(())
    }
    pub(crate) fn set_zoom(&self, value: f32) -> Result<(), CallbackFailure> {
        let updated = {
            let monitor = self.offsets.lock();
            let mut fields = monitor.borrow_mut();
            if fields.ambient { fields.zoom = 0.0; }
            if java_float_equal(value, fields.zoom) { false }
            else { fields.zoom = value; true }
        };
        if updated && !self.destroyed() {
            // Selected CanvasEngine inherits the empty onZoomChanged body.
        }
        Ok(())
    }
    pub(crate) fn wallpaper_flags_changed(&self, which: i32) -> Result<(), CallbackFailure> {
        self.original_wrapper()?.which.store(which, Ordering::Relaxed);
        // CanvasEngine inherits the original empty onWallpaperFlagsChanged.
        Ok(())
    }
    pub(crate) fn do_offsets_changed(&self, always: bool) -> Result<(), CallbackFailure> {
        if self.destroyed() || (!always && !self.fields.lock().unwrap().offsets_changed) { return Ok(()); }
        let (x, y, x_step, y_step, sync) = {
            let monitor = self.offsets.lock();
            let mut fields = monitor.borrow_mut();
            let values = (fields.x, fields.y, fields.x_step, fields.y_step, fields.pending_sync);
            fields.pending_sync = false;
            fields.enqueued = false;
            values
        };
        if self.fields.lock().unwrap().surface_created {
            if self.fields.lock().unwrap().reported_visible {
                let requested = *self.original_wrapper()?.requested_size.lock().unwrap();
                let available_width = requested.0.wrapping_sub(self.fields.lock().unwrap().current_width);
                let x_pixels = if available_width > 0 {
                    ((available_width as f32 * x + 0.5) as i32).wrapping_neg()
                } else { 0 };
                let available_height = requested.1.wrapping_sub(self.fields.lock().unwrap().current_height);
                let y_pixels = if available_height > 0 {
                    ((available_height as f32 * y + 0.5) as i32).wrapping_neg()
                } else { 0 };
                self.subclass()?.on_offsets_changed(x, y, x_step, y_step, x_pixels, y_pixels)?;
            } else { self.fields.lock().unwrap().offsets_changed = true; }
        }
        if sync {
            catch_remote(self.session()?.wallpaper_offsets_complete_status(Some(&self.window.binder()?.as_binder())))?;
        }
        self.process_local_colors()
    }
    pub(crate) fn scale_and_crop_screenshot(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap().screenshot_surface_control.is_none() { return Ok(()); }
        Err(boundary("unselected frozen Wallpaper screenshot resize is not paired"))
    }
    /// Original API directly changes only mFixedSizeAllowed.
    pub fn set_fixed_size_allowed(&self, allowed: bool) {
        self.fields.lock().unwrap().fixed_size_allowed = allowed;
    }
    /// Original private-flags write precedes the created-only relayout call.
    pub fn set_show_for_all_users(&self, show: bool) -> Result<(), CallbackFailure> {
        let created = {
            let mut fields = self.fields.lock().unwrap();
            fields.window_private_flags = if show { fields.window_private_flags | SHOW_FOR_ALL_USERS }
                else { fields.window_private_flags & !SHOW_FOR_ALL_USERS };
            fields.created
        };
        if created { self.update_surface(false, false, false)?; }
        Ok(())
    }
    /// Original private-flags write occurs even when the value is unchanged;
    /// a created engine calls updateSurface in that case too.
    pub fn set_offset_notifications_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let created = {
            let mut fields = self.fields.lock().unwrap();
            fields.window_private_flags = if enabled { fields.window_private_flags | WANTS_OFFSET_NOTIFICATIONS }
                else { fields.window_private_flags & !WANTS_OFFSET_NOTIFICATIONS };
            fields.created
        };
        if created { self.update_surface(false, false, false)?; }
        Ok(())
    }
    /// Original getWallpaperFlags dereferences mIWallpaperEngine here.
    pub fn wallpaper_flags(&self) -> Result<i32, CallbackFailure> {
        Ok(self.original_wrapper()?.which.load(Ordering::Relaxed))
    }
    /// Original reportEngineShown: shown check first, then trace/log/message
    /// creation, remove/same-queue send or the existing five-second timeout.
    pub fn report_engine_shown(&self, wait: bool) -> Result<(), CallbackFailure> {
        let wrapper = self.original_wrapper()?;
        if wrapper.shown_reported() { return Ok(()); }
        let trace_name = if wait { "WPMS.reportEngineShown-true" } else { "WPMS.reportEngineShown-false" };
        native_trace_client::trace_begin(1 << 12, Some(trace_name));
        let suffix = if wait { "true" } else { "false" };
        crate::native_log_output::debug_nullable(crate::native_log_output::MAIN,
            Some(&"WallpaperService".to_utf16_vec()),
            Some(&format!("reportEngineShown: shouldWait={suffix}").to_utf16_vec()))?;
        wrapper.request_report_shown(wait)?;
        native_trace_client::trace_end(1 << 12);
        Ok(())
    }
    /// Source lease for this SAME Engine/wrapper and enclosing Service is
    /// acquired before the APP accepts asynchronous work, never at dequeue.
    /// It is not a Service constructor capability or a resident inward edge.
    pub(super) fn retained_service_shared(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        self.retain_operation().map(|root| unsafe {
            native_application_abi::SharedReference::from_owned(operation_reference(root))
        })
    }

    pub(super) fn retained_service_source(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        Ok(native_application_abi::SourceLease::Rust(self.retain_operation()?))
    }

    fn retain_operation(&self) -> Result<Arc<OperationRoot>, CallbackFailure> {
        let source = self.enclosing_service()?.active_reference()?;
        let wrapper = self.fields.lock().unwrap().wrapper.as_ref().and_then(Weak::upgrade);
        let engine = self.same.upgrade().ok_or_else(|| boundary("active Engine has no constructor allocation"))?;
        // This source-only metadata is acquired before acceptance. It does
        // not represent another Service object and is never an inward class
        // field: mActiveEngines removal cannot retire the same wrapper while
        // an already accepted Canvas task is still using it.
        Ok(Arc::new(OperationRoot { _engine: engine, _wrapper: wrapper, _source: source }))
    }
    /// Current Image extractor callback has empty regions/colors but the
    /// original loop's tail still ALWAYS queries the cached WallpaperManager.
    /// The hints are read from that actual returned Parcelable by its existing
    /// owner; no synthetic WallpaperColors is constructed from the projection.
    pub(crate) fn notify_local_colors_changed(&self, regions: usize, colors: usize)
        -> Result<(), CallbackFailure> {
        if regions.min(colors) != 0 {
            // No actual local-area registration has reached this component
            // yet. Do not silently drop its original tx5/Parcelable loop.
            return Err(boundary("Wallpaper Engine nonempty local-color notification transaction is not paired"));
        }
        let manager = self.original_wrapper()?.wallpaper_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let hints = manager.color_hints(1)?;
        self.set_primary_color_hints(hints)
    }
    pub(crate) fn set_primary_color_hints(&self, hints: Option<i32>) -> Result<(), CallbackFailure> {
        let Some(hints) = hints else { return Ok(()); };
        let update = {
            let mut fields = self.fields.lock().unwrap();
            fields.should_dim_by_default = hints & crate::native_wallpaper_colors::HINT_SUPPORTS_DARK_TEXT == 0
                && hints & crate::native_wallpaper_colors::HINT_SUPPORTS_DARK_THEME == 0;
            if fields.should_dim_by_default != fields.should_dim && fields.wallpaper_dim_amount == 0.0 {
                fields.should_dim = fields.should_dim_by_default;
                true
            } else { false }
        };
        if update { self.update_surface_dimming()?; }
        Ok(())
    }
}

struct OperationRoot {
    _engine: Arc<Engine>,
    _wrapper: Option<Arc<EngineWrapper>>,
    // LAST: actual component/image survives every preceding foreign release.
    _source: native_application_abi::SharedReference,
}

pub(crate) struct EngineDisplayListener { engine: Weak<Engine> }
impl crate::native_display_manager_client::DisplayListener for EngineDisplayListener {
    fn on_display_added(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let engine = self.engine.upgrade().ok_or_else(|| boundary("registered Engine listener lost its enclosing object"))?;
        let display = engine.fields.lock().unwrap().display.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.id() == id {
            let force = engine.enclosing_service()?.wear_os()
                && crate::native_display_manager_global::display_state(&display)? != 4;
            engine.report_visibility(force)?;
        }
        Ok(())
    }
}
// Original Global retains the anonymous listener's enclosing Engine. Its
// resident binding remains weak; this real registration is the outward edge.
// Global retirement releases the listener first, then the actual Service/code.
struct RegisteredDisplayListener {
    listener: Arc<EngineDisplayListener>,
    _source: native_application_abi::SharedReference,
}
impl crate::native_display_manager_client::DisplayListener for RegisteredDisplayListener {
    fn identity(&self) -> usize { Arc::as_ptr(&self.listener) as usize }
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.listener.on_display_added(id)
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.listener.on_display_removed(id)
    }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.listener.on_display_changed(id)
    }
}
struct LocalColorsTask {
    engine: Arc<Engine>,
    timestamp: i64,
    _source: native_application_abi::SharedReference,
}
struct LocalColorsDispatch;
impl TypedEventDispatcher<LocalColorsTask> for LocalColorsDispatch {
    fn dispatch(&self, _: LocalColorsTask) { unreachable!("typed queue uses the original fallible dispatch") }
    fn try_dispatch(&self, task: LocalColorsTask) -> Result<(), CallbackFailure> {
        task.engine.fields.lock().unwrap().last_process_local_colors_timestamp = task.timestamp;
        task.engine.process_local_colors_pending.store(false, Ordering::SeqCst);
        task.engine.process_local_colors_internal()
    }
}
struct DimUpdate {
    engine: Weak<Engine>,
    transaction: Arc<Mutex<crate::native_surface_control_client::Transaction>>,
}
impl crate::native_value_animator::AnimatorUpdateListener for DimUpdate {
    fn on_update(&self, animator: &Arc<crate::native_value_animator::ValueAnimator>)
        -> Result<(), CallbackFailure> {
        let value = animator.animated_value();
        let engine = self.engine.upgrade().ok_or_else(|| boundary("active dim animation lost its Engine"))?;
        let surface = engine.fields.lock().unwrap().bbq_surface_control.clone();
        if let Some(surface) = surface {
            self.transaction.lock().unwrap().set_alpha(&surface, 1.0 - value)?.apply();
        }
        Ok(())
    }
}
struct DimEnd { engine: Weak<Engine> }
impl crate::native_value_animator::AnimatorListener for DimEnd {
    // AnimatorListenerAdapter's two unoverridden original callbacks are empty.
    fn on_start(&self, _: &Arc<crate::native_value_animator::ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_cancel(&self, _: &Arc<crate::native_value_animator::ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_end(&self, _: &Arc<crate::native_value_animator::ValueAnimator>) -> Result<(), CallbackFailure> {
        self.engine.upgrade().ok_or_else(|| boundary("active dim end lost its Engine"))?
            .update_surface(false, false, true)
    }
}
fn display_failure(error: native_display_client::QueryError) -> CallbackFailure {
    let status = match error {
        native_display_client::QueryError::Framework(status)
        | native_display_client::QueryError::DeadSystem(status)
        | native_display_client::QueryError::RemoteFromSystemServer(status) => status,
    };
    native_binder_failure_sdk::status_to_callback_failure(status)
}
fn verbose(message: &str) -> Result<(), CallbackFailure> {
    crate::native_log_output::verbose_nullable(crate::native_log_output::MAIN,
        Some(&"WallpaperService".to_utf16_vec()),
        Some(&message.to_utf16_vec()))?;
    Ok(())
}
pub(crate) fn java_max_float(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if a == 0.0 && b == 0.0 && a.is_sign_negative() { return b; }
    if a >= b { a } else { b }
}
fn java_float_equal(a: f32, b: f32) -> bool {
    (a == b && (a != 0.0 || a.to_bits() == b.to_bits())) || (a.is_nan() && b.is_nan())
}
fn catch_remote(result: binder::Result<()>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(status) => {
            let original = native_binder_failure_sdk::status_to_callback_failure(status);
            if native_binder_death::is_remote_callback_failure(&original) { Ok(()) }
            else { Err(original) }
        }
    }
}
fn operation_reference(root: Arc<OperationRoot>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_operation, release_operation) }
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn retain_operation(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<OperationRoot>());
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn release_operation(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<OperationRoot>()));
}
impl Hooks for Engine {
    fn check_fixed_size(&self) -> Result<(), CallbackFailure> {
        // Short circuit is observable: mIWallpaperEngine is dereferenced ONLY
        // while fixed sizing is not explicitly allowed by this actual engine.
        if !self.fields.lock().unwrap().fixed_size_allowed && !self.original_wrapper()?.preview {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                &"Wallpapers currently only support sizing from layout".to_utf16_vec())));
        }
        Ok(())
    }
    fn on_relayout_container(&self) -> Result<(), CallbackFailure> {
        self.original_wrapper()?.send_update_surface()
    }
    fn on_update_surface(&self) -> Result<(), CallbackFailure> {
        self.original_wrapper()?.send_update_surface()
    }
}

pub(crate) fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
