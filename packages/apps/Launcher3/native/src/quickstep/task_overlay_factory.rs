// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original default TaskOverlayFactory selected by ResourceBasedOverride.
//! Its constructor and init/removeListeners bodies are genuinely empty. Task
//! overlays/menu execution are not constructed by this cold path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
#[derive(Clone, Copy)]
pub enum TaskShortcutFactory {
    AppInfo,
    SplitSelect,
    Pin,
    Install,
    FreeForm,
    Wellbeing,
    SaveAppPair,
    Screenshot,
    Modal,
}
pub struct TaskShortcutFactoryClassFields {
    values: once_cell::sync::OnceCell<[Arc<TaskShortcutFactory>; 9]>,
}
impl TaskShortcutFactoryClassFields {
    pub fn new() -> Self {
        Self {
            values: once_cell::sync::OnceCell::new(),
        }
    }
    fn values(&self) -> &[Arc<TaskShortcutFactory>; 9] {
        self.values.get_or_init(|| {
            [
                Arc::new(TaskShortcutFactory::AppInfo),
                Arc::new(TaskShortcutFactory::SplitSelect),
                Arc::new(TaskShortcutFactory::SaveAppPair),
                Arc::new(TaskShortcutFactory::FreeForm),
                Arc::new(TaskShortcutFactory::Pin),
                Arc::new(TaskShortcutFactory::Install),
                Arc::new(TaskShortcutFactory::Wellbeing),
                Arc::new(TaskShortcutFactory::Screenshot),
                Arc::new(TaskShortcutFactory::Modal),
            ]
        })
    }
}
pub struct TaskOverlayFactoryClassFields {
    menu_options: once_cell::sync::OnceCell<[Arc<TaskShortcutFactory>; 7]>,
}
impl TaskOverlayFactoryClassFields {
    pub fn new() -> Self {
        Self {
            menu_options: once_cell::sync::OnceCell::new(),
        }
    }
    fn initialize(&self) -> Result<(), CallbackFailure> {
        let fields = crate::image::class_fields()?;
        self.menu_options.get_or_init(|| {
            let values = fields.task_shortcut_factory_fields.values();
            [
                values[0].clone(),
                values[1].clone(),
                values[4].clone(),
                values[5].clone(),
                values[3].clone(),
                values[6].clone(),
                values[2].clone(),
            ]
        });
        Ok(())
    }
}
pub struct TaskOverlayFactory;
impl TaskOverlayFactory {
    pub fn from_resource(
        context: &native_context_sdk::Context,
    ) -> Result<Arc<Self>, CallbackFailure> {
        // Keep original class initialization at the class literal/new call.
        let resources = context
            .context_resources()
            .map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = resources
            .text(crate::r::STRING_TASK_OVERLAY_FACTORY_CLASS)
            .map_err(|error| error.into_callback_failure())?;
        if name.is_empty()
            || name
                == "com.android.quickstep.TaskOverlayFactory"
                    .to_utf16_vec()
        {
            crate::image::class_fields()?
                .task_overlay_factory_fields
                .initialize()?;
            return Ok(Arc::new(Self));
        }
        // This finite image does not invent ClassNotFoundException to force
        // Overrides' fallback for a nonempty unknown declared implementation.
        Err(crate::boundary(
            "TaskOverlayFactory selected override constructor is not paired",
        ))
    }
    pub fn init_listeners(&self) {}
    pub fn remove_listeners(&self) {}
}
