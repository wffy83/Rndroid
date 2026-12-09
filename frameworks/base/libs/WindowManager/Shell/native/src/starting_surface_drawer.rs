// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/startingsurface/StartingSurfaceDrawer.java
// Copyright (C) 2020 The Android Open Source Project

//! Original StartingSurfaceDrawer and StartingWindowRecordManager.
//! The two record managers and all four creator objects are real same-owner fields.
use crate::{
    handler_executor::HandlerExecutor,
    splashscreen_content_drawer::SplashscreenContentDrawer,
    splashscreen_window_creator::{AbsSplashWindowCreator, SplashscreenWindowCreator, SysuiProxy},
    transaction_pool::TransactionPool,
};
use native_application_abi::SourceBinding;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, DisplayManager};
use native_handler_runtime::CallbackFailure;
use native_iconloader_base_sysui::IconProvider;
use native_task_organizer_sdk::{StartingWindowInfo, StartingWindowRemovalInfo as TaskRemovalInfo};
use native_window_manager_service_sdk::StartingWindowRemovalInfo;
use std::{
    any::Any,
    sync::{Arc, Mutex, PoisonError},
};

pub(crate) trait StartingWindowRecord: Send + Sync {
    fn bg_color(&self) -> i32;
    fn remove_if_possible(
        &self,
        info: &TaskRemovalInfo,
        immediately: bool,
    ) -> Result<bool, CallbackFailure>;
    fn as_any(&self) -> &dyn Any;
}

pub(crate) struct StartingWindowRecordManager {
    tmp_removal_info: StartingWindowRemovalInfo,
    records: Mutex<Vec<(i32, Arc<dyn StartingWindowRecord>)>>,
}

impl StartingWindowRecordManager {
    fn new() -> Arc<Self> {
        // Original Frame value constructor then empty SparseArray; the Frame
        // object is stored unchanged, not a Shell copy of its fields/authority.
        Arc::new(Self {
            tmp_removal_info: StartingWindowRemovalInfo::new(),
            records: Mutex::new(Vec::with_capacity(10)),
        })
    }

    pub(crate) fn clear_all_windows(&self) -> Result<(), CallbackFailure> {
        let task_ids: Vec<i32> = self
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(id, _)| *id)
            .collect();
        for task_id in task_ids {
            self.remove_window_by_id(task_id, true)?;
        }
        Ok(())
    }

    pub(crate) fn add_record(
        &self,
        task_id: i32,
        record: Arc<dyn StartingWindowRecord>,
    ) -> Result<(), CallbackFailure> {
        let existing = {
            let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
            records
                .iter()
                .position(|(id, _)| *id == task_id)
                .map(|idx| records.remove(idx).1)
        };
        if let Some(original) = existing {
            let tmp = unsafe {
                TaskRemovalInfo::from_borrowed_reference(self.tmp_removal_info.as_reference())
            };
            tmp.set_task_id(task_id)?;
            original.remove_if_possible(&tmp, true)?;
        }
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        records.push((task_id, record));
        records.sort_by_key(|(id, _)| *id);
        Ok(())
    }

    pub(crate) fn remove_window(
        &self,
        info: &TaskRemovalInfo,
        immediately: bool,
    ) -> Result<(), CallbackFailure> {
        let task_id = info.fields()?.task_id;
        let record = self.get_record(task_id);
        if let Some(record) = record {
            if record.remove_if_possible(info, immediately)? {
                let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
                records.retain(|(id, _)| *id != task_id);
            }
        }
        Ok(())
    }

    pub(crate) fn remove_window_by_id(
        &self,
        task_id: i32,
        immediately: bool,
    ) -> Result<(), CallbackFailure> {
        let tmp = unsafe {
            TaskRemovalInfo::from_borrowed_reference(self.tmp_removal_info.as_reference())
        };
        tmp.set_task_id(task_id)?;
        self.remove_window(&tmp, immediately)
    }

    pub(crate) fn get_record(&self, task_id: i32) -> Option<Arc<dyn StartingWindowRecord>> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(id, _)| *id == task_id)
            .map(|(_, record)| record.clone())
    }
}

struct SnapshotWindowCreator {
    _executor: Arc<HandlerExecutor>,
    _records: Arc<StartingWindowRecordManager>,
}
struct WindowlessSplashWindowCreator {
    base: AbsSplashWindowCreator,
    _pool: Arc<TransactionPool>,
}
struct WindowlessSnapshotWindowCreator {
    _records: Arc<StartingWindowRecordManager>,
    _context: InwardApplicationContext,
    _display_manager: DisplayManager,
    _content: Arc<SplashscreenContentDrawer>,
    _pool: Arc<TransactionPool>,
}

/// Same original drawer, its two record managers and same supplied executor.
/// Snapshot/windowless creators retain their original constructor inputs.
pub struct StartingSurfaceDrawer {
    window_records: Arc<StartingWindowRecordManager>,
    windowless_records: Arc<StartingWindowRecordManager>,
    _executor: Arc<HandlerExecutor>,
    _content: Arc<SplashscreenContentDrawer>,
    splash_creator: Arc<SplashscreenWindowCreator>,
    _snapshot_creator: SnapshotWindowCreator,
    windowless_splash_creator: WindowlessSplashWindowCreator,
    _windowless_snapshot_creator: WindowlessSnapshotWindowCreator,
}
impl StartingSurfaceDrawer {
    /// Original record initializers, cached DisplayManager, content ctor, actual
    /// getDisplay(0) even though its value is unused, then the four creator ctors.
    pub fn new(
        context: InwardApplicationContext,
        executor: Arc<HandlerExecutor>,
        icon_provider: Arc<IconProvider>,
        pool: Arc<TransactionPool>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let records = StartingWindowRecordManager::new();
        let windowless_records = StartingWindowRecordManager::new();
        let app = context.rooted()?;
        let display_manager = Context::from_borrowed(app.as_abi())
            .display_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let content = SplashscreenContentDrawer::new(
            context.clone(),
            icon_provider,
            pool.clone(),
            source.clone(),
        )?;
        // Original nullable lookup is dereferenced only AFTER content ctor.
        // A null service does not skip worker start/ColorCache registration.
        let display_manager =
            display_manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        drop(display_manager.get_display(0)?);
        let splash_creator = SplashscreenWindowCreator::new(
            content.clone(),
            context.clone(),
            executor.clone(),
            display_manager.clone(),
            records.clone(),
        )?;
        let snapshot_creator = SnapshotWindowCreator {
            _executor: executor.clone(),
            _records: records.clone(),
        };
        let windowless_splash_creator = WindowlessSplashWindowCreator {
            base: AbsSplashWindowCreator::new(
                content.clone(),
                context.clone(),
                executor.clone(),
                display_manager.clone(),
                windowless_records.clone(),
            ),
            _pool: pool.clone(),
        };
        let windowless_snapshot_creator = WindowlessSnapshotWindowCreator {
            _records: windowless_records.clone(),
            _context: context,
            _display_manager: display_manager,
            _content: content.clone(),
            _pool: pool,
        };
        Ok(Arc::new(Self {
            window_records: records,
            windowless_records,
            _executor: executor,
            _content: content,
            splash_creator,
            _snapshot_creator: snapshot_creator,
            windowless_splash_creator,
            _windowless_snapshot_creator: windowless_snapshot_creator,
        }))
    }

    /// Original StartingSurfaceDrawer.setSysuiProxy.
    pub fn set_sysui_proxy(&self, proxy: Option<SysuiProxy>) {
        self.splash_creator.set_sysui_proxy(proxy.clone());
        self.windowless_splash_creator.base.set_sysui_proxy(proxy);
    }

    /// Original StartingSurfaceDrawer.addSplashScreenStartingWindow.
    pub fn add_splash_screen_starting_window(
        &self,
        info: &StartingWindowInfo,
        suggest_type: i32,
    ) -> Result<(), CallbackFailure> {
        self.splash_creator
            .add_splash_screen_starting_window(info, suggest_type)
    }

    /// Original StartingSurfaceDrawer.getStartingWindowBackgroundColorForTask.
    pub fn starting_window_background_color_for_task(
        &self,
        task_id: i32,
    ) -> Result<i32, CallbackFailure> {
        Ok(self
            .window_records
            .get_record(task_id)
            .map_or(0, |record| record.bg_color()))
    }

    /// Original StartingSurfaceDrawer.removeStartingWindow.
    pub fn remove_starting_window(
        &self,
        info: &TaskRemovalInfo,
    ) -> Result<(), CallbackFailure> {
        let fields = info.fields()?;
        if fields.windowless_surface {
            self.windowless_records.remove_window(info, true)
        } else {
            self.window_records.remove_window(info, false)
        }
    }

    /// Original StartingSurfaceDrawer.clearAllWindows.
    pub fn clear_all_windows(&self) -> Result<(), CallbackFailure> {
        self.window_records.clear_all_windows()?;
        self.windowless_records.clear_all_windows()
    }
}
