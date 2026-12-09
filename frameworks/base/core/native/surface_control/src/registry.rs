// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SurfaceControlRegistry process instance and weak wrapper tracking.
//! Creation registers no observer/thread and does not construct a PrintWriter.
//! Only a real add reaching 1024 entries evaluates the original default reporter.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_surface_control_client::SurfaceControl;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_core_oj::native_print_writer::output_owner::{BorrowedWriter, OutputPrintWriter};
use once_cell::sync::Lazy;
use native_core_oj::native_weak_identity_hash_map::IdentityMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak, atomic::{AtomicI64, Ordering}};

struct Entry { surface: Weak<SurfaceControl>, registered: AtomicI64 }
struct Fields { entries: IdentityMap<Arc<Entry>>, reported: bool }
struct Registry { fields: Mutex<Fields> }
struct Process { monitor: Monitor, registry: Mutex<Option<Arc<Registry>>> }
static PROCESS: Lazy<Process> = Lazy::new(|| Process {
    monitor: Monitor::new(), registry: Mutex::new(None),
});

/// Original permission check precedes sLock and even an existing-instance hit.
/// The callback uses the caller's same issued Context and Binder identity.
pub fn create_process_instance(check_self_permission: impl FnOnce() -> Result<i32, CallbackFailure>)
    -> Result<(), CallbackFailure> {
    if check_self_permission()? != 0 {
        return Err(native_throwable_sdk::security_message(Some(
            &"Expected caller to hold READ_FRAME_BUFFER".to_utf16_vec())));
    }
    let _monitor = PROCESS.monitor.enter();
    let mut process = lock(&PROCESS.registry);
    if process.is_none() {
        *process = Some(Arc::new(Registry { fields: Mutex::new(Fields {
            entries: IdentityMap::with_capacity(256), reported: false }) }));
    }
    Ok(())
}

/// Same static process field is cleared, not every live SurfaceControl.
pub fn destroy_process_instance() {
    let _monitor = PROCESS.monitor.enter();
    let retired = lock(&PROCESS.registry).take();
    drop(retired);
}

pub(in crate::native_surface_control_client) fn add(surface: &SurfaceControl) -> Result<(), CallbackFailure> {
    // Original getProcessInstance and add are distinct synchronized operations:
    // a concurrent destroy does not invalidate the already returned instance.
    let registry = instance();
    let Some(registry) = registry else { return Ok(()); };
    let _monitor = PROCESS.monitor.enter();
    let registered = native_system_clock_client::elapsed_realtime();
    let report = {
        let mut fields = lock(&registry.fields);
        fields.entries.expunge(live);
        let identity = surface.same_object.as_ptr() as usize;
        if let Some(entry) = fields.entries.get(identity) {
            entry.registered.store(registered, Ordering::Relaxed);
        } else {
            fields.entries.put(identity, Arc::new(Entry { surface: surface.same_object.clone(),
                registered: AtomicI64::new(registered) }), live);
        }
        !fields.reported && fields.entries.len() >= 1024
    };
    if report {
        // Construct only at the original threshold, with the actual nullable
        // System.out and subclass byte/flush dispatch. Reference Drop NEVER
        // closes System.out. A writer/reporter failure leaves reported=false.
        let writer = OutputPrintWriter::system_out(true)?;
        default_report(&registry, 256, &writer.borrowed())?;
        lock(&registry.fields).reported = true;
    }
    Ok(())
}

pub(in crate::native_surface_control_client) fn remove(surface: &SurfaceControl) {
    let registry = instance();
    let Some(registry) = registry else { return; };
    let _monitor = PROCESS.monitor.enter();
    let mut fields = lock(&registry.fields);
    fields.entries.remove(surface.same_object.as_ptr() as usize, live);
    if fields.reported && fields.entries.len() <= 256 { fields.reported = false; }
}

/// Original ShellCommandHandler's selected dump(limit,false,pw) path. No GC or
/// new output stream is requested by this caller; its original writer is used.
pub fn dump_without_gc(limit: i32, writer: &BorrowedWriter<'_>) -> Result<(), CallbackFailure> {
    let _monitor = PROCESS.monitor.enter();
    let registry = lock(&PROCESS.registry).clone();
    match registry { Some(registry) => default_report(&registry, limit, writer), None => Ok(()) }
}

fn default_report(registry: &Registry, limit: i32, writer: &BorrowedWriter<'_>)
    -> Result<(), CallbackFailure> {
    let now = native_system_clock_client::elapsed_realtime();
    let candidates: Vec<Arc<Entry>> = {
        let mut fields = lock(&registry.fields);
        fields.entries.expunge(live);
        // WeakHashMap.Entry stays weak even when the reporter retains its Entry
        // in ArrayList. Only iteration's current key is briefly kept live; do
        // not pin all SurfaceControl keys for the entire sort/output operation.
        fields.entries.values_in_entry_order().cloned().collect()
    };
    // Current iterator keys are released outside the private field borrow:
    // a final SurfaceControl drop can reenter this same original sLock/remove.
    let mut entries: Vec<Arc<Entry>> = candidates.into_iter().filter(|entry|
        entry.surface.upgrade().is_some()).collect();
    // Original comparator casts the long subtraction to int. Stable array sort
    // replaces only the Java collection implementation, not that comparison.
    entries.sort_by(|first, second| (first.registered.load(Ordering::Relaxed)
        .wrapping_sub(second.registered.load(Ordering::Relaxed)) as i32).cmp(&0));
    let count = (entries.len() as i32).min(limit);
    line(writer, "SurfaceControlRegistry")?;
    line(writer, "----------------------")?;
    let size = { let mut fields = lock(&registry.fields);
        fields.entries.expunge(live); fields.entries.len() };
    line(writer, &format!("Listing oldest {count} of {size}"))?;
    for entry in entries.iter().take(count.max(0) as usize) {
        // Original entry.getKey() can now be null; it does not throw until the
        // later sc.getName(), AFTER the original leading-space print.
        let surface = entry.surface.upgrade();
        let registered = entry.registered.load(Ordering::Relaxed);
        text(writer, "  ")?;
        let surface = surface.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = lock(&surface.name).clone();
        writer.print(name.as_deref())?;
        let callsite = lock(&surface._callsite).clone();
        text(writer, &format!(" ({callsite})"))?;
        line(writer, &format!(" [{}s ago]", now.wrapping_sub(registered) / 1000))?;
    }
    // Each selected current key is released after its row/error. Entry snapshots
    // never become strong surface roots; persistent keys also remain weak.
    Ok(())
}
fn instance() -> Option<Arc<Registry>> {
    let _monitor = PROCESS.monitor.enter();
    lock(&PROCESS.registry).clone()
}
fn live(entry: &Arc<Entry>) -> bool { entry.surface.strong_count() != 0 }
fn text(writer: &BorrowedWriter<'_>, value: &str) -> Result<(), CallbackFailure> {
    writer.print(Some(&value.to_utf16_vec()))
}
fn line(writer: &BorrowedWriter<'_>, value: &str) -> Result<(), CallbackFailure> {
    writer.println(Some(&value.to_utf16_vec()))
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
