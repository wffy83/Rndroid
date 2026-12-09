// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DropTargetHandler's cold constructor. Each Launcher getter makes
//! a distinct original handler; no drag action or replacement controller lives here.
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use std::rc::{Rc, Weak};

pub struct DropTargetHandler {
    launcher: Weak<Launcher>,
}
impl DropTargetHandler {
    /// ButtonDropTarget owns this handler and already declares the SAME
    /// Activity. The handler's backedge must not publish that graph again or
    /// strongly close Launcher -> button -> handler -> Launcher.
    pub fn new(launcher: &Rc<Launcher>) -> Rc<Self> {
        Rc::new(Self { launcher: Rc::downgrade(launcher) })
    }
    pub fn launcher(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.launcher
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
