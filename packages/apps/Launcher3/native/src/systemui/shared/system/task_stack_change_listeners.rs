// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Only this APP's original class-static binding to the shared library owner.
//! The Impl/list algorithms and Framework Stub are never copied into APP code.
pub use native_systemui_shared::task_stack_change_listeners::{TaskStackChangeListeners,TaskStackChangeListener,Listener,ClassStatics,MainDispatch};
pub fn get_instance()->Result<std::sync::Arc<TaskStackChangeListeners>,native_handler_runtime::CallbackFailure>{
    let fields=crate::image::class_fields()?;
    fields.task_stack_change_listeners_fields.get(&fields.application_source_binding()?)
}
