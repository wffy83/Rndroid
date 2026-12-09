// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Root-owned HighContrastTextManager construction and callback.
//! Resident reverse edges are inward; every registered/queued listener escapes
//! with the same complete concrete Root and its component/image lifetime.
use native_accessibility_manager_client::AccessibilityManager;
use crate::native_accessibility_manager::HighTextContrastChangeListener;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

/// Required operations of this listener's actual enclosing ViewRoot allocation.
/// The facet has neither Renderer state nor a default alternate Root operation.
pub(in crate::native_view_root_impl_instance) trait HighContrastRoot: Send + Sync {
    /// Original destroyHardwareResources, on this same Root's actual main owner.
    /// # Safety
    /// Caller roots the whole Root and APP image on its original queue.
    unsafe fn destroy_hardware_resources(&self) -> Result<(), CallbackFailure>;
    /// Original invalidate executes after destruction, not in a finally block.
    /// # Safety
    /// Same rooted actual main owner and live component as destruction.
    unsafe fn invalidate(&self) -> Result<(), CallbackFailure>;
}

pub(in crate::native_view_root_impl_instance) struct HighContrastTextManager { root: Weak<dyn HighContrastRoot> }
impl HighContrastTextManager {
    pub(in crate::native_view_root_impl_instance) fn new(root: Weak<dyn HighContrastRoot>, accessibility: &AccessibilityManager)
        -> Result<Arc<Self>, CallbackFailure> {
        // The original constructor reads live Accessibility state then sets the
        // actual shared HWUI property, even when the value is false.
        let enabled = unsafe { crate::native_accessibility_manager::high_text_contrast_enabled(
            accessibility.borrowed_instance_handle()) }
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        crate::native_hardware_renderer::set_high_contrast_text(enabled);
        Ok(Arc::new(Self { root }))
    }

    /// A callback registered with the original AccessibilityManager roots the
    /// complete same allocation independently of this member's weak back-edge.
    /// # Safety
    /// Called on the actual Root's published queue with an original enclosing
    /// Root lease. That Root supports final release on the Runtime's permitted
    /// retirement path and keeps all component code live through callback Drop.
    pub(in crate::native_view_root_impl_instance) unsafe fn rooted_listener(self: &Arc<Self>)
        -> Arc<dyn HighTextContrastChangeListener> {
        Arc::new(RootedListener { manager: self.clone(),
            root: self.root.upgrade().expect("active original HighContrastTextManager Root") })
    }
}
struct RootedListener { manager: Arc<HighContrastTextManager>, root: Arc<dyn HighContrastRoot> }
impl HighTextContrastChangeListener for RootedListener {
    fn identity(&self) -> usize { Arc::as_ptr(&self.manager) as usize }
    fn identity_hash(&self) -> i32 { ((self.identity() >> 3) & 0x7fff_ffff) as i32 }
    fn on_high_text_contrast_state_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        crate::native_hardware_renderer::set_high_contrast_text(enabled);
        // Only the caller's original Root Handler may invoke this outward
        // listener. No field guard crosses either virtual method or final drop.
        unsafe { self.root.destroy_hardware_resources()?; self.root.invalidate() }
    }
}
