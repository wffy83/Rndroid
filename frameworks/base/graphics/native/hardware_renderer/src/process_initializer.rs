// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/HardwareRenderer.java
// Copyright (C) 2018 The Android Open Source Project

//! HardwareRenderer.ProcessInitializer, on its one original process instance.
//! Uses the original context, DisplayManager and Display owners directly.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_graphics_stats_callback::GraphicsStatsCallback;
use binder::Interface;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use once_cell::sync::{Lazy, OnceCell};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

#[cfg(all(native_framework_libcore, target_os = "android"))]
use crate::native_context_impl::{NativeApplicationContext, display_access_failure};
#[cfg(all(native_framework_libcore, target_os = "android"))]
use crate::native_display_manager_global::{self as display_owner, display_query_failure};
#[cfg(all(native_framework_libcore, target_os = "android"))]
use native_display_client::Display;

struct Fields {
    initialized: bool,
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    display_initialized: bool,
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    isolated: bool,
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    context: Option<NativeApplicationContext>,
    package_name: Option<Vec<u16>>,
    graphics_stats_service: Option<crate::native_graphics_stats::GraphicsStats>,
}
pub(in crate::native_hardware_renderer) struct ProcessInitializer {
    monitor: Monitor,
    fields: Mutex<Fields>,
    graphics_stats_callback: OnceCell<GraphicsStatsCallback>,
}
static INSTANCE: Lazy<Arc<ProcessInitializer>> = Lazy::new(|| {
    let instance = Arc::new(ProcessInitializer {
        monitor: Monitor::new(),
        fields: Mutex::new(Fields {
            initialized: false,
            #[cfg(all(native_framework_libcore, target_os = "android"))]
            display_initialized: false,
            #[cfg(all(native_framework_libcore, target_os = "android"))]
            isolated: false,
            #[cfg(all(native_framework_libcore, target_os = "android"))]
            context: None,
            package_name: None,
            graphics_stats_service: None,
        }),
        graphics_stats_callback: OnceCell::new(),
    });
    let callback = GraphicsStatsCallback::new_binder(StatsCallback(Arc::downgrade(&instance)));
    assert!(instance.graphics_stats_callback.set(callback).is_ok(), "original final stats callback");
    instance
});

struct StatsCallback(Weak<ProcessInitializer>);
impl Interface for StatsCallback {}
impl crate::native_graphics_stats_callback::IGraphicsStatsCallback for StatsCallback {
    fn on_rotate_graphics_stats_buffer(&self) -> binder::Result<()> {
        // Original callback invokes rotateBuffer directly on the Binder caller,
        // not through UI H. The class singleton roots this same initializer.
        self.0.upgrade().expect("original permanent ProcessInitializer")
            .rotate_buffer().map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}

impl ProcessInitializer {
    pub(in crate::native_hardware_renderer) fn instance() -> &'static Arc<Self> { &INSTANCE }
    pub(in crate::native_hardware_renderer) fn set_package_name(&self, name: Option<Vec<u16>>) {
        let _monitor = self.monitor.enter();
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.initialized { return; }
            std::mem::replace(&mut fields.package_name, name)
        };
        drop(previous);
    }
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    pub(in crate::native_hardware_renderer) fn set_isolated(&self, isolated: bool) {
        let _monitor = self.monitor.enter();
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.initialized { return; }
        fields.isolated = isolated;
    }
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    pub(super) fn set_context(&self, context: Option<NativeApplicationContext>) {
        let _monitor = self.monitor.enter();
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.initialized { return; }
            std::mem::replace(&mut fields.context, context)
        };
        // No field guard spans release/APP code. The original object monitor is
        // reentrant and remains held as in the synchronized setter.
        drop(previous);
    }

    /// # Safety
    /// The original constructor caller roots mContext on its actual owner.
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    pub(super) unsafe fn init_using_context(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.clone();
        let Some(context) = context else { return Ok(()); };
        self.init_display_info(&context)?;
        // Do not fold these two ActivityManager calls: high-end performs its
        // own low-RAM/property/SystemResources short circuit before the second
        // independent isLowRamDeviceStatic call.
        let high_end = crate::native_activity_manager_framework::is_high_end_gfx()?;
        native_hwui_hardware_renderer_set_is_high_end_gfx(high_end);
        let low_ram = crate::native_activity_manager_framework::is_low_ram_device_static()?;
        native_hwui_hardware_renderer_set_is_low_ram(low_ram);
        // Original clear is not a finally. A failing display/AM getter leaves
        // the same mContext installed for the next actual constructor.
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.take();
        drop(previous);
        Ok(())
    }

    #[cfg(all(native_framework_libcore, target_os = "android"))]
    unsafe fn init_display_info(&self, context: &NativeApplicationContext)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.display_initialized { return Ok(()); }
            if fields.isolated { fields.display_initialized = true; return Ok(()); }
        }
        let manager = context.display_manager_original()?;
        let display = manager.get_display(0).map_err(display_access_failure)?;
        let Some(display) = display else {
            debug("Failed to find default display for display-based configuration");
            return Ok(());
        };
        let all_displays = manager.get_displays().map_err(|error| match error {
            crate::native_display_manager_client::GetDisplaysError::Query(error) =>
                display_query_failure(error),
            crate::native_display_manager_client::GetDisplaysError::Display(error) =>
                display_access_failure(error),
        })?;
        if all_displays.is_empty() { debug("Failed to query displays"); return Ok(()); }
        let active_mode = display_owner::display_mode(&display).map_err(display_query_failure)?;
        let mut wide_color_data_space = preferred_wide_color_data_space(&display)?.unwrap_or(0);
        let mut largest_width = active_mode.width();
        let mut largest_height = active_mode.height();
        let overlay = display_owner::display_overlay_support(&display).map_err(display_query_failure)?;
        let (fp16, mixed) = overlay.map_or((false, false), |overlay|
            (overlay.support_fp16_for_hdr(), overlay.support_mixed_color_spaces()));
        for display in all_displays {
            if wide_color_data_space == 0 {
                if let Some(data_space) = preferred_wide_color_data_space(&display)? {
                    wide_color_data_space = data_space;
                }
            }
            let modes = display_owner::display_supported_modes(&display).map_err(display_query_failure)?;
            for mode in modes {
                // Preserve Java int multiplication, including overflow.
                if mode.width().wrapping_mul(mode.height()) > largest_width.wrapping_mul(largest_height) {
                    largest_width = mode.width();
                    largest_height = mode.height();
                }
            }
        }
        let refresh = display_owner::display_refresh_rate(&display).map_err(display_query_failure)?;
        let vsync_offset = display_owner::display_app_vsync_offset_nanos(&display).map_err(display_query_failure)?;
        let presentation_deadline = display_owner::display_presentation_deadline_nanos(&display)
            .map_err(display_query_failure)?;
        native_hwui_hardware_renderer_init_display_info(largest_width, largest_height,
            refresh, wide_color_data_space, vsync_offset, presentation_deadline, fp16, mixed);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_initialized = true;
        Ok(())
    }

    /// # Safety
    /// render_proxy is the real completed RenderProxy, owned by this constructor
    /// through scheduler setup and all local/remote callbacks.
    pub(in crate::native_hardware_renderer) unsafe fn init(&self, render_proxy: *mut c_void) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.initialized { return Ok(()); }
            // The original commit precedes scheduler/service calls, including
            // their errors. There is no retry-ready rollback or duplicate init.
            fields.initialized = true;
        }
        if let Err(failure) = {
            let tid = native_hwui_hardware_renderer_get_render_thread_tid(render_proxy);
            crate::native_activity_manager_platform_client::set_render_thread(tid)
        } {
            if native_throwable_sdk::borrowed_readout(&failure).is_none() { return Err(failure); }
            warn("Failed to set scheduler for RenderThread", &failure)?;
        }
        self.init_graphics_stats()
    }
    fn init_graphics_stats(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .package_name.is_none() { return Ok(()); }
        let result=(||{
            let binder=native_framework_service_manager::get_service("graphicsstats")
                .map_err(CallbackFailure::new)?;
            let Some(binder)=binder else{return Ok(());};
            // Original asInterface finishes before mGraphicsStatsService is
            // assigned. No field-storage guard spans Binder or retirement.
            let service=crate::native_graphics_stats::GraphicsStats::from_binder(binder)?;
            let previous=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .graphics_stats_service.replace(service);
            drop(previous);
            self.request_buffer()
        })();
        graphics_stats_completion(result)
    }
    fn rotate_buffer(&self) -> Result<(), CallbackFailure> {
        // Original rotateBuffer is not synchronized. Its actual callback may
        // race the setter; each getter reads the same class fields at its point.
        unsafe { native_hwui_hardware_renderer_rotate_process_stats_buffer(); }
        self.request_buffer()
    }
    fn request_buffer(&self) -> Result<(), CallbackFailure> {
        let result=(||{
            // These original field evaluations are independent and this
            // method is deliberately not synchronized with rotateBuffer.
            let service=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .graphics_stats_service.clone();
            let package=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .package_name.clone();
            let callback=self.graphics_stats_callback.get().expect("original final stats callback");
            let descriptor=service.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .request_buffer_for_process(package.as_deref(),Some(callback))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let fd=descriptor.fd()?;
            // Same original fd, synchronously borrowed by mature RenderProxy.
            unsafe{native_hwui_hardware_renderer_set_process_stats_buffer(fd);}
            // Original normal-only close, not a synthesized finally. A close
            // Throwable is handled below after the actual owner changed state.
            descriptor.close()
        })();
        graphics_stats_completion(result)
    }
}
fn graphics_stats_completion(result:Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    match result{
        Ok(())=>Ok(()),
        Err(failure)=>{
            // An unknown Native implementation failure is not a Java Throwable
            // to swallow. Positive producer readout enters original catch.
            if native_throwable_sdk::borrowed_readout(&failure).is_none(){return Err(failure);}
            warn("Could not acquire gfx stats buffer",&failure)
        },
    }
}
#[cfg(all(native_framework_libcore, target_os = "android"))]
fn preferred_wide_color_data_space(display: &Display) -> Result<Option<i32>, CallbackFailure> {
    let color = display_owner::display_preferred_wide_color_space(display).map_err(display_query_failure)?;
    Ok(color.map(|color| unsafe { crate::native_color_space::named_data_space(color.as_raw()) }))
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
fn debug(message: &str) {
    let _ = crate::native_log_output::debug_record(crate::native_log_output::MAIN, "HardwareRenderer", message);
}
fn warn(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(failure)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
        &"HardwareRenderer".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
extern "C" {
    fn native_hwui_hardware_renderer_get_render_thread_tid(proxy: *mut c_void) -> i32;
    fn native_hwui_hardware_renderer_rotate_process_stats_buffer();
    fn native_hwui_hardware_renderer_set_process_stats_buffer(fd:i32);
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    fn native_hwui_hardware_renderer_set_is_high_end_gfx(high_end: bool);
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    fn native_hwui_hardware_renderer_set_is_low_ram(low_ram: bool);
    #[cfg(all(native_framework_libcore, target_os = "android"))]
    fn native_hwui_hardware_renderer_init_display_info(width: i32, height: i32, refresh: f32,
        data_space: i32, vsync_offset: i64, presentation_deadline: i64, fp16: bool, mixed: bool);
}

