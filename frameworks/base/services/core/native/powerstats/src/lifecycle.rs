// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerStatsService's original SystemService entrypoints and plain Binder publication.
//!
//! This module deliberately owns no substitute LocalServices registry, Context, battery producer,
//! or SystemServer ordering. Those are supplied by their original owners at composition time.

use crate::power_stats_service::PowerStatsService;
use binder::binder_impl::{
    Binder as RawBinder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
};
use binder::{Interface, StatusCode};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use crate::native_system_service::{
    SystemService, PHASE_BOOT_COMPLETED, PHASE_SYSTEM_SERVICES_READY,
};
use std::{
    ffi::CStr,
    fs::File,
    io::Write,
    path::PathBuf,
    sync::{Arc, Once},
};

/// `Context.POWER_STATS_SERVICE`.
pub const POWER_STATS_SERVICE: &str = "powerstats";
const DUMP_PERMISSION: &str = "android.permission.DUMP";

/// Live dependencies of the original PowerStats SystemService, all owned outside this module.
pub struct PowerStatsLifecycleDependencies {
    /// The system Context used by phase-500 StatsManager and Binder dump permission checks.
    pub context: NativeApplicationContext,
    /// The system framework ActivityThread used by the real BatteryTrigger registration.
    pub activity_thread: Arc<NativeSystemActivityThread>,
    /// Context.getMainThreadHandler(), retained by the SystemServer owner rather than recreated.
    pub main_handler: Handler,
    /// Environment.getDataSystemDeDirectory(UserHandle.USER_SYSTEM), not an owner-local path.
    pub system_de_directory: PathBuf,
}

/// Lifecycle wrapper for the same `PowerStatsService` authority used by its Local and Binder
/// endpoints. Constructing it has no HAL, I/O, thread, Binder, StatsD, or broadcast side effect.
pub struct PowerStatsServiceLifecycle {
    owner: Arc<PowerStatsService>,
    dependencies: PowerStatsLifecycleDependencies,
}

impl PowerStatsServiceLifecycle {
    pub fn new(dependencies: PowerStatsLifecycleDependencies) -> Self {
        Self {
            owner: Arc::new(PowerStatsService::new()),
            dependencies,
        }
    }

    /// Lets the final composition retain/query the precise original owner without a second
    /// PowerStatsService instance.
    pub fn owner(&self) -> Arc<PowerStatsService> {
        Arc::clone(&self.owner)
    }

    /// System-server teardown/replacement must call this before releasing the lifecycle owner so
    /// the real registered receiver is removed from AMS and ActivityThread. Normal process death
    /// remains the original terminal lifetime and needs no synthetic stop phase.
    pub fn release(&self) -> Result<(), String> {
        self.owner
            .release()
            .map_err(|error| format!("PowerStatsService release failed: {error}"))
    }
}

impl SystemService for PowerStatsServiceLifecycle {
    fn name(&self) -> &'static str {
        "com.android.server.powerstats.PowerStatsService"
    }

    fn on_start(&self) -> Result<(), String> {
        // Match Java onStart exactly: LocalService exists/publishes only for an initialized HAL,
        // but the plain `powerstats` Binder is always published after that conditional.
        if let Some(local) = self
            .owner
            .prepare_local_service()
            .map_err(|error| format!("PowerStatsService LocalService construction failed: {error}"))?
        {
            local.publish()
                .map_err(|error| format!("PowerStatsService LocalService publication failed: {error}"))?;
        }

        let binder = RawBinder::new(PowerStatsBinderService {
            context: self.dependencies.context.clone(),
            owner: Arc::clone(&self.owner),
        });
        binder::add_service(POWER_STATS_SERVICE, binder.as_binder())
            .map_err(|error| format!("PowerStatsService Binder publication failed: {error}"))
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_SYSTEM_SERVICES_READY => self
                .owner
                .prepare_stats_puller(self.dependencies.context.clone())
                .map_err(|error| format!("PowerStatsService phase 500 failed: {error}")),
            PHASE_BOOT_COMPLETED => self
                .owner
                .prepare_boot_completed(
                    &self.dependencies.system_de_directory,
                    &self.dependencies.activity_thread,
                    &self.dependencies.main_handler,
                )
                .map_err(|error| format!("PowerStatsService phase 1000 failed: {error}")),
            _ => Ok(()),
        }
    }
}

/// Java's inner `BinderService extends Binder`: it has no application transaction protocol, but
/// it does implement the permission-gated dump endpoint.
struct PowerStatsBinderService {
    context: NativeApplicationContext,
    owner: Arc<PowerStatsService>,
}

impl Remotable for PowerStatsBinderService {
    fn get_descriptor() -> &'static str {
        // A plain Java Binder has no AIDL descriptor.
        ""
    }

    fn on_transact(
        &self,
        _code: TransactionCode,
        _data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_dump(&self, file: &File, args: &[&CStr]) -> Result<(), StatusCode> {
        let pid = binder::ThreadState::get_calling_pid();
        let uid = binder::ThreadState::get_calling_uid();
        let permitted = self
            .context
            .check_calling_or_self_permission(DUMP_PERMISSION)
            .map_err(|_| StatusCode::FAILED_TRANSACTION)?
            == 0;
        if !permitted {
            let mut output = file;
            // This spelling, including the historical repeated "from", comes from
            // DumpUtils.checkDumpPermission.
            writeln!(
                output,
                "Permission Denial: can't dump PowerStatsService from from pid={pid}, uid={uid} due to missing android.permission.DUMP permission"
            )
            .map_err(|_| StatusCode::FAILED_TRANSACTION)?;
            return Ok(());
        }
        self.owner
            .dump(file, args)
            .map_err(|_| StatusCode::FAILED_TRANSACTION)
    }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            // The NDK class is process-global and must be created once for this exact Binder type.
            CLASS = Some(InterfaceClass::new::<RawBinder<Self>>());
        });
        // SAFETY: `INIT` synchronizes the one assignment and CLASS is never replaced.
        unsafe { CLASS.expect("PowerStats Binder class initialized") }
    }
}
