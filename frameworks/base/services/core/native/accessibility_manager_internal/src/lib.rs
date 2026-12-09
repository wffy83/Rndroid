// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/AccessibilityManagerInternal.java
// Copyright (C) 2021 The Android Open Source Project

//! AccessibilityManagerInternal resolves the actual process-local receiver or the original NOP.
use crate::native_accessibility_service::manager_service::{AccessibilityManagerService, ImeCommand, LOCAL_SERVICE};
use binder::SpIBinder;
use native_framework::{native_editor_info::EditorInfo, native_handler_runtime::CallbackFailure};
use std::sync::Arc;

pub(crate) struct Reference(Option<Arc<AccessibilityManagerService>>);

pub(crate) fn get() -> Reference {
    Reference(native_framework::native_local_services::get_typed_service(LOCAL_SERVICE)
        .map(|owner| owner.downcast::<AccessibilityManagerService>()
            .expect("AccessibilityManagerInternal provider type")))
}

impl Reference {
    fn post(&self, command: ImeCommand) -> Result<(), CallbackFailure> {
        match &self.0 {
            Some(service) => service.schedule_ime(command),
            None => Ok(()),
        }
    }

    pub(crate) fn bind_input(&self) -> Result<(), CallbackFailure> { self.post(ImeCommand::Bind) }

    pub(crate) fn unbind_input(&self) -> Result<(), CallbackFailure> { self.post(ImeCommand::Unbind) }

    pub(crate) fn start_input(&self, connection: Option<&SpIBinder>, editor: Option<&Arc<EditorInfo>>,
        restarting: bool) -> Result<(), CallbackFailure> {
        self.post(ImeCommand::Start { connection: connection.cloned(), editor: editor.cloned(), restarting })
    }

    pub(crate) fn create_ime_session(&self, ignore_set: &[i32]) -> Result<(), CallbackFailure> {
        self.post(ImeCommand::CreateSessions(ignore_set.to_vec()))
    }

    pub(crate) fn set_ime_session_enabled(&self, sessions: &[(i32, Option<SpIBinder>)], enabled: bool)
        -> Result<(), CallbackFailure> {
        self.post(ImeCommand::SetSessionsEnabled { sessions: sessions.to_vec(), enabled })
    }
}
