// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Display.java
// Copyright (C) 2006 The Android Open Source Project

//! Display's resource-adjusted constructor, not a logical-display authority or metrics fallback.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_default_compatibility_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_display_adjustments;
#[cfg(not(native_framework_libcore))]
extern crate native_display_info;
#[cfg(not(native_framework_libcore))]
extern crate native_display_manager_client;

#[cfg(native_framework_libcore)]
use crate::native_system_resources::DisplayResources as Resources;
#[cfg(not(native_framework_libcore))]
use native_display_client::Resources;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use crate::native_display_adjustments::{DisplayAdjustments, resources_adjustments, resources_configuration};
use crate::native_display_info::{Cutout, DisplayInfo};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};
use native_handler_runtime::CallbackFailure;

/// The retained original DisplayManagerGlobal's getDisplayInfo call. This
/// internal typed receiver never creates a Global, cache or another Display.
pub trait GlobalQuery: Send + Sync + 'static {
    /// Original query, including rethrowFromSystemServer at its actual owner.
    fn display_info(&self, id: i32) -> Result<Option<DisplayInfo>, CallbackFailure>;

    /// The original SDK lease issued by this Display's allocating Global.
    fn display_reference(display: Arc<Display<Self>>) -> native_display_client::Display
    where Self: Sized;
}

struct HdrListenerRecord {
    listener: Option<Arc<dyn native_display_client::HdrSdrRatioListener>>,
    wrapper: Arc<dyn crate::native_display_manager_client::DisplayListener>,
}
struct HdrSdrRatioListenerWrapper<G> {
    // This member is the inner-class edge, not the external registration root.
    // The Global delegate and each queued Runnable retain the actual Display.
    display: Weak<Display<G>>,
    listener: Option<Arc<dyn native_display_client::HdrSdrRatioListener>>,
}
impl<G: GlobalQuery> crate::native_display_manager_client::DisplayListener for HdrSdrRatioListenerWrapper<G> {
    fn on_display_added(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let display = self.display.upgrade().expect("Global/Runnable retains registered Display");
        if id == display.id {
            let ratio = display.hdr_sdr_ratio()?;
            // API-34 mLastReportedRatio starts at 1f and is never assigned here.
            if ratio != 1.0 {
                let listener = self.listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let reference = G::display_reference(display);
                unsafe { listener.on_hdr_sdr_ratio_changed(&reference)?; }
            }
        }
        Ok(())
    }
}

struct DisplayState {
    info: DisplayInfo,
    valid: bool,
    adjustments: Arc<DisplayAdjustments>,
}

/// getMetrics retains query and Resources failures without substituting default adjustment
/// state for an unimplemented compatibility source.
#[derive(Debug)]
pub enum MetricsError<E> {
    /// The retained Global's DisplayInfo query failed.
    Query(E),
    /// The retained Resources owner failed while reading current adjustments.
    Resources(String),
    /// This original adjustment source has not yet been translated.
    UnsupportedAdjustments(&'static str),
}

#[cfg(native_framework_libcore)]
impl<E: std::fmt::Display> std::fmt::Display for MetricsError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Query(cause) => std::fmt::Display::fmt(cause, f),
            Self::Resources(message) => f.write_str(message),
            Self::UnsupportedAdjustments(message) => f.write_str(message),
        }
    }
}

#[cfg(native_framework_libcore)]
impl<E: std::error::Error> std::error::Error for MetricsError<E> {}

/// Display owns its actual Global and Resources references. The implementation is linked into
/// the Global image; clients exchange only opaque C references, never this Rust layout.
#[allow(dead_code)] // Retain constructor state before admitting later Display consumers.
pub struct Display<G> {
    global: G,
    id: i32,
    lock: Monitor,
    state: Mutex<DisplayState>,
    resources: Option<Resources>,
    hdr_sdr_ratio_listeners: Mutex<Vec<HdrListenerRecord>>,
    // DisplayAdjustments(Resources.getConfiguration()) starts with DEFAULT_COMPATIBILITY_INFO.
    // It copies the configuration, not the ResourcesImpl or its compatibility override.
    flags: i32,
    kind: i32,
    owner_uid: i32,
    owner_package: Option<String>,
}
impl<G> Display<G> {
    /// Original getRoundedCorner followed immediately by getRadius on its returned copy.
    /// The whole operation retains mLock across Global refresh/local-rotation and the
    /// geometry getter. Four constructor calls remain four independent refreshes.
    pub fn rounded_corner_radius(&self, query: impl FnOnce(&G, i32)
        -> Result<Option<DisplayInfo>, CallbackFailure>, position: i32)
        -> Result<Option<i32>, CallbackFailure> {
        let _lock = self.lock.enter();
        self.refresh(query)?;
        let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
        let corners = info.rounded_corners.as_ref();
        let rotation = if let Some(resources) = &self.resources {
            let value = resources_configuration(resources).map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?.window.display_rotation;
            if value != -1 { value } else { info.rotation }
        } else { info.rotation };
        if let Some(corners) = corners {
            if rotation != info.rotation {
                // Original Display invokes rotate and discards its returned value.
                // Do not silently substitute the newly rotated corner for the local variable.
                drop(corners.rotate_corners(rotation, info.logical_width, info.logical_height));
            }
            corners.rounded_corner_radius(position)
        } else { Ok(None) }
    }
    /// Original Resources constructor: the caller has already queried a non-null DisplayInfo.
    pub fn new(global: G, id: i32, info: DisplayInfo, resources: Option<Resources>) -> Result<Self, String> {
        // A null Resources is valid: the original constructor creates empty DisplayAdjustments.
        let configuration = resources.as_ref().map(resources_configuration).transpose()?;
        let adjustments = Arc::new(DisplayAdjustments::new(configuration.as_ref()));
        Ok(Self { global, id, flags: info.flags, kind: info.kind, owner_uid: info.owner_uid,
            owner_package: info.owner_package.clone(), lock: Monitor::new(),
            state: Mutex::new(DisplayState { info, valid: true, adjustments }), resources,
            hdr_sdr_ratio_listeners: Mutex::new(Vec::new()) })
    }
    /// Immutable logical id; this does not query DisplayManagerGlobal.
    pub fn id(&self) -> i32 { self.id }

    /// Original getType reads mType captured by the constructor, without refreshing Global.
    pub fn kind(&self) -> i32 { self.kind }

    /// Original getFlags reads constructor-captured mFlags; a later DisplayInfo refresh
    /// must not change Display.isTrusted or should-show-decorations classification.
    pub fn flags(&self) -> i32 { self.flags }

    /// Original Display.hasAccess uses the constructor-captured mFlags/mOwnerUid.
    /// A refreshed DisplayInfo does not replace those immutable fields.
    pub fn has_access(&self, uid: i32) -> Result<bool, native_display_client::AccessError> {
        native_display_client::has_access(uid, self.flags, self.owner_uid, self.id)
    }
    /// Original getUniqueId reads retained DisplayInfo without a new Global query.
    pub fn unique_id(&self) -> Option<String> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.unique_id.clone()
    }

    /// The original getDisplayAdjustments().getCompatibilityInfo path. It does
    /// not refresh DMS; only the same retained Resources can update adjustments.
    pub fn compatibility_info(&self) -> Result<crate::native_default_compatibility_info_client::CompatibilityInfo, String> {
        Ok(self.display_adjustments().compatibility_info())
    }

    /// Original same-object DisplayAdjustments, also used by createDisplayContext.
    /// It refreshes only this field from its Resources, not DisplayManager state.
    pub fn display_adjustments(&self) -> Arc<DisplayAdjustments> {
        if let Some(resources) = &self.resources {
            let current = resources_adjustments(resources);
            let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .adjustments.clone();
            if !previous.equals(&current) {
                let copy = Arc::new(DisplayAdjustments::copy_of(&current));
                let old = {
                    let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    std::mem::replace(&mut state.adjustments, copy)
                };
                drop(old);
            }
        }
        let adjustments = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .adjustments.clone();
        adjustments
    }

    /// Original getDisplayInfo refreshes under mLock, then copies even when now invalid.
    pub fn info<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>)
        -> Result<(bool, DisplayInfo), E> {
        let _lock = self.lock.enter();
        let (valid, _) = self.refresh(query)?;
        let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
        Ok((valid, info))
    }

    /// Original getDisplayInfo mLock covers query, retained-info copyFrom and
    /// its validity return. Only the short state borrow ends before the copy.
    pub fn info_with<E, T>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>,
        copy: impl FnOnce(bool, &DisplayInfo) -> Result<T, E>) -> Result<T, E> {
        let _lock = self.lock.enter();
        let (valid, _) = self.refresh(query)?;
        let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
        copy(valid, &info)
    }

    /// Original getSupportedWideColorGamut, including its nested refreshes under mLock.
    /// Named ColorSpace lookup runs before releasing that same monitor.
    pub fn supported_wide_color_gamut<E, T>(
        &self,
        mut query: impl FnMut(&G, i32) -> Result<Option<DisplayInfo>, E>,
        mut named: impl FnMut(i32) -> Result<T, E>,
    ) -> Result<Vec<T>, E> {
        let _lock = self.lock.enter();
        self.refresh(&mut query)?;
        // isWideColorGamut performs its own updateDisplayInfoLocked.
        self.refresh(&mut query)?;
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .info.is_wide_color_gamut() {
            return Ok(Vec::new());
        }
        // getSupportedColorModes refreshes once more and returns an array copy.
        self.refresh(&mut query)?;
        let modes = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .info.supported_color_modes.clone();
        let mut spaces = Vec::new();
        for mode in modes {
            match mode {
                6 => spaces.push(named(6)?), // COLOR_MODE_DCI_P3 -> Named.DCI_P3
                9 => spaces.push(named(7)?), // COLOR_MODE_DISPLAY_P3 -> Named.DISPLAY_P3
                _ => {}
            }
        }
        Ok(spaces)
    }

    /// Original getMetrics: Global refresh precedes getDisplayAdjustments, then
    /// DisplayInfo reads compatibility before that adjustment's configuration.
    pub fn metrics<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>)
        -> Result<native_display_metrics_value::DisplayMetrics, MetricsError<E>> {
        let _lock = self.lock.enter();
        self.refresh(query).map_err(MetricsError::Query)?;
        let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
        let adjustments = self.display_adjustments();
        let compatibility = adjustments.compatibility_override();
        let configuration = adjustments.configuration();
        Ok(info.app_metrics_with_compatibility(Some(&configuration), compatibility.as_ref()))
    }

    /// Original getRealSize on this same Display monitor. Refresh precedes the
    /// max-bounds guard; x/y are assigned before the later rotation read can fail.
    /// Resources are reread at each original getter, not frozen once on entry.
    pub fn real_size<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>,
        output: &mut (i32, i32)) -> Result<(), MetricsError<E>> {
        let _lock = self.lock.enter();
        self.refresh(query).map_err(MetricsError::Query)?;
        let report_max = match self.resources.as_ref() {
            None => false,
            Some(resources) => !resources_configuration(resources).map_err(MetricsError::Resources)?
                .window.max_bounds.is_empty(),
        };
        if report_max {
            let configuration = resources_configuration(self.resources.as_ref()
                .expect("original max-bounds guard checked Resources")).map_err(MetricsError::Resources)?;
            output.0 = configuration.window.max_bounds.width();
            output.1 = configuration.window.max_bounds.height();
            return Ok(());
        }
        {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            output.0 = state.info.logical_width;
            output.1 = state.info.logical_height;
        }
        let rotation = match self.resources.as_ref() {
            None => self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation,
            Some(resources) => {
                let rotation = resources_configuration(resources).map_err(MetricsError::Resources)?.window.display_rotation;
                if rotation != -1 { rotation }
                else { self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation }
            }
        };
        let real_rotation = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation;
        if rotation != real_rotation && real_rotation.wrapping_sub(rotation).wrapping_add(4) % 2 != 0 {
            std::mem::swap(&mut output.0, &mut output.1);
        }
        Ok(())
    }

    /// Original getRealMetrics. Resource configurations are reread at each
    /// original getter; local-rotation failure occurs after logical metrics
    /// have already been written into the caller's same output object.
    pub fn real_metrics<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>,
        output: &mut native_display_metrics_value::DisplayMetrics) -> Result<(), MetricsError<E>> {
        let _lock = self.lock.enter();
        self.refresh(query).map_err(MetricsError::Query)?;
        let report_max = match self.resources.as_ref() {
            None => false,
            Some(resources) => !resources_configuration(resources).map_err(MetricsError::Resources)?
                .window.max_bounds.is_empty(),
        };
        if report_max {
            let configuration = resources_configuration(self.resources.as_ref()
                .expect("original max-bounds guard checked Resources")).map_err(MetricsError::Resources)?;
            let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
            let mut metrics = info.max_bounds_metrics_with_default_compatibility(&configuration);
            // DisplayInfo.getMetricsWithSize does not write this field of outMetrics.
            metrics.font_scale_converter = output.font_scale_converter.take();
            *output = metrics;
            return Ok(());
        }
        let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
        let mut metrics = info.logical_metrics_with_default_compatibility();
        metrics.font_scale_converter = output.font_scale_converter.take();
        *output = metrics;
        let rotation = match self.resources.as_ref() {
            None => self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation,
            Some(resources) => {
                let rotation = resources_configuration(resources).map_err(MetricsError::Resources)?.window.display_rotation;
                if rotation != -1 { rotation }
                else { self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation }
            }
        };
        let real_rotation = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation;
        if rotation != real_rotation && real_rotation.wrapping_sub(rotation).wrapping_add(4) % 2 != 0 {
            std::mem::swap(&mut output.width_pixels, &mut output.height_pixels);
            std::mem::swap(&mut output.noncompat.0, &mut output.noncompat.1);
        }
        Ok(())
    }

    /// Display.getState/updateDisplayInfoLocked. The retained Global performs its original
    /// query on every call (including invalid displays); no private info cache or fallback.
    /// The query borrows the same Global already held by this Display, not a new singleton.
    pub fn state<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>) -> Result<i32, E> {
        self.refresh(query).map(|(valid, state)| if valid { state } else { 0 })
    }

    /// Original getCommittedState keeps mLock across refresh and reads the
    /// committed field only while valid. It is not the pending Display.state.
    pub fn committed_state<E>(&self,
        query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>) -> Result<i32, E> {
        let _lock = self.lock.enter();
        self.refresh(query)?;
        let fields = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(if fields.valid { fields.info.committed_state } else { 0 })
    }

    /// Display.isValid refreshes through the same Global, even after an earlier removal.
    pub fn is_valid<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>) -> Result<bool, E> {
        self.refresh(query).map(|(valid, _)| valid)
    }

    /// Original Display getter: update under mLock, then read that same
    /// mDisplayInfo/Global before leaving the monitor. A removed display keeps
    /// its last info, just as updateDisplayInfoLocked does. No field borrow
    /// crosses a query or another owner's callback.
    pub fn with_current_info<E, R>(&self,
        query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>,
        read: impl FnOnce(&G, &DisplayInfo) -> Result<R, E>) -> Result<R, E> {
        let _lock = self.lock.enter();
        self.refresh(query)?;
        let info = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.clone();
        read(&self.global, &info)
    }

    fn refresh<E>(&self, query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>) -> Result<(bool, i32), E> {
        let _lock = self.lock.enter();
        // Original Display.mLock spans the Global call, but no non-reentrant storage borrow
        // crosses Binder. Failure leaves both the last info and validity unchanged.
        let current = query(&self.global, self.id)?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match current {
            Some(info) => { state.info = info; state.valid = true; }
            None => { state.valid = false; } // Preserve mDisplayInfo after removal.
        }
        Ok((state.valid, state.info.state))
    }

    /// Original getInstallOrientation: refresh and read under this same mLock.
    pub fn install_orientation<E>(&self,
        query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>) -> Result<i32, E> {
        let _lock = self.lock.enter();
        self.refresh(query)?;
        Ok(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .info.install_orientation)
    }

    /// Original getRotation/getLocalRotation. The retained Resources getter
    /// follows the Global refresh; a removed display retains its last info.
    pub fn rotation<E>(&self,
        query: impl FnOnce(&G, i32) -> Result<Option<DisplayInfo>, E>)
        -> Result<i32, MetricsError<E>> {
        let _lock = self.lock.enter();
        self.refresh(query).map_err(MetricsError::Query)?;
        let rotation = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info.rotation;
        self.local_rotation(rotation).map_err(MetricsError::Resources)
    }

    fn local_rotation(&self, rotation: i32) -> Result<i32, String> {
        if let Some(resources) = &self.resources {
            let local = resources_configuration(resources)?.window.display_rotation;
            if local != -1 { return Ok(local); }
        }
        Ok(rotation)
    }
}

impl<G: GlobalQuery> Display<G> {
    /// Original getCutout refreshes and applies the retained Resources rotation under mLock.
    pub fn cutout(&self) -> Result<Option<Cutout>, CallbackFailure> {
        self.with_current_info(|global, id| global.display_info(id), |_, info| {
            let Some(cutout) = &info.cutout else { return Ok(None); };
            let rotation = self.local_rotation(info.rotation).map_err(|message|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message)))?;
            Ok(Some(Cutout(cutout.0.rotated(
                info.logical_width, info.logical_height, info.rotation, rotation)?)))
        })
    }

    /// Original isHdrSdrRatioAvailable refreshes the same info under mLock.
    pub fn is_hdr_sdr_ratio_available(&self) -> Result<bool, CallbackFailure> {
        self.with_current_info(|global, id| global.display_info(id),
            |_, info| Ok(!info.hdr_sdr_ratio.is_nan()))
    }
    /// Original getHdrSdrRatio uses 1f only for the actual NaN unavailable field.
    pub fn hdr_sdr_ratio(&self) -> Result<f32, CallbackFailure> {
        self.with_current_info(|global, id| global.display_info(id),
            |_, info| Ok(if info.hdr_sdr_ratio.is_nan() { 1.0 } else { info.hdr_sdr_ratio }))
    }
    /// Original local-list insertion, before Global registration and outside
    /// that later call's lock. Duplicate consumer identity leaves its executor.
    pub fn add_hdr_sdr_ratio_listener(self: &Arc<Self>,
        listener: Option<Arc<dyn native_display_client::HdrSdrRatioListener>>)
        -> Option<Arc<dyn crate::native_display_manager_client::DisplayListener>> {
        let _lock = self.lock.enter();
        let mut entries = self.hdr_sdr_ratio_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.iter().any(|entry| same_hdr_listener(entry.listener.as_ref(), listener.as_ref())) {
            return None;
        }
        let wrapper: Arc<dyn crate::native_display_manager_client::DisplayListener> = Arc::new(
            HdrSdrRatioListenerWrapper { display: Arc::downgrade(self), listener: listener.clone() });
        entries.push(HdrListenerRecord { listener, wrapper: wrapper.clone() });
        Some(wrapper)
    }
    /// Original local-list removal occurs before Global unregister. No Root,
    /// listener or display-manager virtual release happens under its storage lock.
    pub fn remove_hdr_sdr_ratio_listener(&self,
        listener: Option<&Arc<dyn native_display_client::HdrSdrRatioListener>>)
        -> Option<Arc<dyn crate::native_display_manager_client::DisplayListener>> {
        let removed = {
            let _lock = self.lock.enter();
            let mut entries = self.hdr_sdr_ratio_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|entry| same_hdr_listener(entry.listener.as_ref(), listener))
                .map(|index| entries.remove(index))
        };
        removed.map(|entry| entry.wrapper)
    }
    /// Same retained Global; no getInstance or second authority is selected.
    pub fn retained_global(&self) -> &G { &self.global }
}

fn same_hdr_listener(left: Option<&Arc<dyn native_display_client::HdrSdrRatioListener>>,
    right: Option<&Arc<dyn native_display_client::HdrSdrRatioListener>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => std::ptr::eq(
            Arc::as_ptr(left).cast::<()>(), Arc::as_ptr(right).cast::<()>()),
        _ => false,
    }
}
