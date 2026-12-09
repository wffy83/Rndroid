// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original visible-process identity map and its CpuTimeRecords on the one BackgroundThread.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskWindowProcessController};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use native_framework::native_array_map::{ArrayMap,KeyHash};
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicI64, Ordering}};

#[derive(Clone)]
struct ProcessKey(Arc<ActivityTaskWindowProcessController>);
impl PartialEq for ProcessKey {fn eq(&self,other:&Self)->bool{Arc::ptr_eq(&self.0,&other.0)}}
impl Eq for ProcessKey {}
impl KeyHash for ProcessKey {fn original_hash(&self)->i32{self.0.object_identity_hash_code()}}
impl std::borrow::Borrow<ActivityTaskWindowProcessController> for ProcessKey {
    fn borrow(&self)->&ActivityTaskWindowProcessController{&self.0}
}
impl KeyHash for ActivityTaskWindowProcessController {
    fn original_hash(&self)->i32{self.object_identity_hash_code()}
}

pub(in crate::native_activity_task_manager) struct VisibleActivityProcessTracker {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    background_executor: HandlerExecutor,
    // Original mProcMap monitor. The Mutex only protects short Rust storage accesses;
    // neither an external getter nor final old-record release runs under that borrow.
    monitor: Monitor,
    visible_processes: Mutex<ArrayMap<ProcessKey,Arc<CpuTimeRecord>>>,
}

impl VisibleActivityProcessTracker {
    pub(in crate::native_activity_task_manager) fn on_any_activity_visible(&self,
        process: Arc<ActivityTaskWindowProcessController>) -> Result<(), CallbackFailure> {
        let record = Arc::new(CpuTimeRecord {
            process,
            service: self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            cpu_time: AtomicI64::new(0),
            has_start_cpu_time: AtomicBool::new(false),
            should_get_cpu_time: AtomicBool::new(false),
        });
        let inserted = {
            let _monitor = self.monitor.enter();
            let result=self.visible_processes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .try_insert(ProcessKey(record.process.clone()),record.clone());
            // End the private storage borrow before constructing a failure.
            result.map_err(|_|native_framework::native_throwable_sdk::out_of_memory_failure())
        };
        let previous=inserted?;
        drop(previous);
        if record.process.has_resumed_activity() {
            record.should_get_cpu_time.store(true, Ordering::Relaxed);
            self.execute(record)?;
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn on_all_activities_invisible(&self,
        process: &ActivityTaskWindowProcessController) -> Result<(), CallbackFailure> {
        if let Some(record) = self.remove_process(process) {
            if record.should_get_cpu_time.load(Ordering::Relaxed) {
                self.execute(record)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn on_activity_resumed_while_visible(&self,
        process: &ActivityTaskWindowProcessController) -> Result<(), CallbackFailure> {
        let record = {
            let _monitor = self.monitor.enter();
            self.visible_processes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(process).cloned()
        };
        if let Some(record) = record {
            if !record.should_get_cpu_time.load(Ordering::Relaxed) {
                record.should_get_cpu_time.store(true, Ordering::Relaxed);
                self.execute(record)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn remove_process(&self, process: &ActivityTaskWindowProcessController)
        -> Option<Arc<CpuTimeRecord>> {
        let _monitor = self.monitor.enter();
        let mut entries = self.visible_processes.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.remove(process)
    }

    // Original UID queries are not selected by this finish consumer. Keep their same-map
    // bodies without manufacturing a new caller merely to pass dead-code lint.
    #[allow(dead_code)]
    pub(in crate::native_activity_task_manager) fn has_resumed_activity(&self, uid: i32) -> bool { self.matches(uid, true) }
    #[allow(dead_code)]
    pub(in crate::native_activity_task_manager) fn has_visible_activity(&self, uid: i32) -> bool { self.matches(uid, false) }

    fn matches(&self, uid: i32, require_resumed: bool) -> bool {
        let _monitor = self.monitor.enter();
        let count=self.visible_processes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev(){
            let record=self.visible_processes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .values().nth(index).expect("same synchronized proc map index").clone();
            if record.process.info().uid==uid && (!require_resumed||record.process.has_resumed_activity()) {return true;}
        }
        false
    }

    fn execute(&self, record: Arc<CpuTimeRecord>) -> Result<(), CallbackFailure> {
        // Rejected Executor admission throws; successful work executes on the existing
        // android.bg Looper, whose ordinary fallible dispatch preserves the same CF.
        let listener = record.process.retained_listener()?;
        let service = record.service.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "VisibleActivityProcessTracker lost its original ATMS root before enqueue")))?;
        self.background_executor.execute_fallible_original(move ||
            record.run(&service, listener.as_ref()))
    }

    pub(in crate::native_activity_task_manager) fn construct() -> Result<Self, String> {
        let background_executor = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| error.to_string())?
            .executor();
        Ok(Self {
            service: Mutex::new(Weak::new()),
            background_executor,
            monitor: Monitor::new(),
            visible_processes: Mutex::new(ArrayMap::new()),
        })
    }

    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service;
    }
}

pub(in crate::native_activity_task_manager) struct CpuTimeRecord {
    process: Arc<ActivityTaskWindowProcessController>,
    // Inward reference to this tracker's same ATMS, not a new statistics authority. The
    // actual Runnable captures that same service strongly before Executor admission.
    service: Weak<ActivityTaskManagerAuthority>,
    cpu_time: AtomicI64,
    has_start_cpu_time: AtomicBool,
    should_get_cpu_time: AtomicBool,
}

impl CpuTimeRecord {
    fn run(&self, service: &ActivityTaskManagerAuthority,
        listener: &dyn super::window_process_controller::ActivityTaskWindowProcessOwner)
        -> Result<(), CallbackFailure> {
        if self.process.pid() == 0 { return Ok(()); }
        if !self.has_start_cpu_time.load(Ordering::Relaxed) {
            // Original commits the start flag before the getter, and the CPU time only
            // after it succeeds. No field storage guard crosses that original call.
            self.has_start_cpu_time.store(true, Ordering::Relaxed);
            self.cpu_time.store(listener.get_cpu_time()?, Ordering::Relaxed);
        } else {
            let diff = listener.get_cpu_time()?
                .wrapping_sub(self.cpu_time.load(Ordering::Relaxed));
            if diff > 0 {
                let info = self.process.info();
                service.update_foreground_time_if_on_battery(
                    &info.package_name, info.application_uid, diff)?;
            }
        }
        Ok(())
    }
}

impl VisibleActivityProcessTracker {
    pub(in crate::native_activity_task_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        use super::anr_diagnostics::{print,line};
        print(writer,prefix)?;print(writer,&"VisibleActivityProcess:[".to_utf16_vec())?;
        let _monitor=self.monitor.enter();
        let count=self.visible_processes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev(){
            let process=self.visible_processes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .keys().nth(index).expect("same synchronized proc map index").0.clone();
            print(writer,&[32])?;print(writer,&process.object_to_string_for_anr())?;
        }
        drop(_monitor);
        line(writer,&[93])
    }
}
