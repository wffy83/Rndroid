//! Original unfold-library ResourceUnfoldTransitionConfig. This class is
//! statically linked once into each original APK, not copied from the SystemUI
//! process owner or promoted to a new shared runtime product.
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell,sync::Arc};

/// The globally scoped ResourceUnfoldTransitionConfig's original lazy Boolean.
/// A failing lazy initializer does not commit a value and can be retried later.
pub struct ResourceUnfoldTransitionConfig {
    enabled: ReentrantMutex<RefCell<Option<bool>>>,
    hinge_enabled: ReentrantMutex<RefCell<Option<bool>>>,
}
impl ResourceUnfoldTransitionConfig {
    /// Construct the original config with two independent, still-uninitialized lazy fields.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { enabled: ReentrantMutex::new(RefCell::new(None)),
            hinge_enabled: ReentrantMutex::new(RefCell::new(None)) })
    }
    /// Resolve and cache the original system-resource flag only after a successful read.
    pub fn is_enabled(&self) -> Result<bool, CallbackFailure> {
        let monitor = self.enabled.lock();
        if let Some(value) = *monitor.borrow() { return Ok(value); }
        // Preserve the original two Resources.getSystem calls and symbolic
        // getIdentifier before getBoolean. A missing name is zero, not false.
        let id = native_context_sdk::Resources::system().named_identifier(
            "config_unfoldTransitionEnabled", "bool", "android")
            .map_err(|original| original.into_callback_failure())?;
        let value = native_context_sdk::Resources::system().boolean(id)
            .map_err(|original| original.into_callback_failure())?;
        *monitor.borrow_mut() = Some(value);
        Ok(value)
    }
    /// Independent original lazy isHingeAngleEnabled: this is not inferred
    /// from isEnabled, folded-state arrays or the current device's form factor.
    pub fn is_hinge_angle_enabled(&self) -> Result<bool, CallbackFailure> {
        let monitor = self.hinge_enabled.lock();
        if let Some(value) = *monitor.borrow() { return Ok(value); }
        let id = native_context_sdk::Resources::system().named_identifier(
            "config_unfoldTransitionHingeAngle", "bool", "android")
            .map_err(native_context_sdk::ResourceReadError::into_callback_failure)?;
        let value = native_context_sdk::Resources::system().boolean(id)
            .map_err(native_context_sdk::ResourceReadError::into_callback_failure)?;
        *monitor.borrow_mut() = Some(value);
        Ok(value)
    }
}


