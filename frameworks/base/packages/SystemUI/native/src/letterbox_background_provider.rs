// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original background fetch after wallpaper color changes.

use crate::{
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    core_startable::{CoreStartable, StartableClass},
    dump_manager::Dumpable,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_wallpaper_manager_client::ColorListener;
use native_window_manager_service_sdk::WindowManagerService;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, AtomicI32, Ordering::Relaxed},
};

const NAME: &str = "com.android.systemui.statusbar.phone.LetterboxBackgroundProvider";

pub(crate) struct LetterboxBackgroundProvider {
    context: InwardApplicationContext,
    window_manager: WindowManagerService,
    background: Arc<ExecutorImpl>,
    main_handler: Handler,
    color: AtomicI32,
    multi_colored: AtomicBool,
    listener: ColorListener,
    this: Weak<Self>,
}

impl LetterboxBackgroundProvider {
    pub(crate) fn new(
        context: InwardApplicationContext, window_manager: WindowManagerService,
        background: Arc<ExecutorImpl>, main_handler: Handler,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this: &Weak<Self>| {
            let owner = this.clone();
            let listener = ColorListener::new(move |_colors, _which, _user| {
                if let Some(owner) = owner.upgrade() {
                    owner.fetch()?;
                }
                Ok(())
            });
            Self {
                context,
                window_manager,
                background,
                main_handler,
                color: AtomicI32::new(0xff00_0000_u32 as i32),
                multi_colored: AtomicBool::new(false),
                listener,
                this: this.clone(),
            }
        })
    }

    fn fetch(&self) -> Result<(), CallbackFailure> {
        let owner = self.this.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.background.post_callback(Runnable::new(move || {
            let multi_colored = owner.window_manager.letterbox_background_is_multi_colored()?;
            owner.multi_colored.store(multi_colored, Relaxed);
            let color = owner.window_manager.letterbox_background_color()?;
            owner.color.store(color, Relaxed);
            Ok(())
        }), false)
    }

    pub(crate) fn is_multi_colored(&self) -> bool {
        self.multi_colored.load(Relaxed)
    }

    pub(crate) fn color(&self) -> i32 {
        self.color.load(Relaxed)
    }
}

impl Dumpable for LetterboxBackgroundProvider {}

impl CoreStartable for LetterboxBackgroundProvider {
    fn class_identity(&self) -> StartableClass {
        StartableClass { name: NAME, simple_name: "LetterboxBackgroundProvider" }
    }

    fn start(&self) -> Result<(), CallbackFailure> {
        self.fetch()?;
        let application = self.context.rooted()?;
        let context = Context::from(&application);
        let wallpapers = context.wallpaper_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        wallpapers.add_application_color_listener(&self.listener, &application.application_reference(),
            &self.main_handler)
    }
}

pub(crate) const STARTABLE_CLASS_NAME: &str = NAME;
