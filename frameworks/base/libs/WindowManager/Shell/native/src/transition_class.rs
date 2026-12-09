// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Transitions class fields, shared by the actual loaded WM class cohort.
//! Reading a class flag does not construct/evaluate the Transitions instance graph.
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::Arc;
struct Flags { enabled: bool, rotation: bool }
/// Same Transitions declaring class, supplied to its real consumers by WMComponent.
pub struct ClassFields { flags: OnceCell<Flags> }
impl ClassFields {
    /// Allocates that cohort's unevaluated original declaring-class fields.
    pub fn new() -> Arc<Self> { Arc::new(Self { flags: OnceCell::new() }) }
    fn initialized(&self) -> Result<&Flags, CallbackFailure> {
        self.flags.get_or_try_init(|| {
            let enabled = native_system_properties_read_sdk::get_boolean("persist.wm.debug.shell_transit", true)?;
            let rotation = enabled && native_system_properties_read_sdk::get_boolean("persist.wm.debug.shell_transit_rotate", false)?;
            Ok(Flags { enabled, rotation })
        })
    }
    /// Original ENABLE_SHELL_TRANSITIONS read, after both field initializers.
    pub fn enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.initialized()?.enabled) }
    /// Original SHELL_TRANSITIONS_ROTATION field from the same initializer run.
    pub fn rotation(&self) -> Result<bool, CallbackFailure> { Ok(self.initialized()?.rotation) }
}
