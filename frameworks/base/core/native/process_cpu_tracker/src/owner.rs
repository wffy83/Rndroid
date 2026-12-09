// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ProcessCpuTracker.java
//   Copyright (C) 2007 The Android Open Source Project

//! Android 14 com.android.internal.os.ProcessCpuTracker's shared sampling state.
//! The same tracker supports both AppProfiler's process samples and ANR's per-thread samples.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_simple_date_format_numeric;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_process_cpu_tracker;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_proc_stats_util;
#[cfg(not(native_framework_libcore))]
extern crate native_strictmode_runtime;

use std::cell::RefCell;
use std::ffi::c_void;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::sync::Mutex;
use std::fmt::Write;
use native_handler_runtime::CallbackFailure;

#[derive(Clone)]
struct Stats {
    pid: i32,
    uid: i32,
    base_name: String,
    name: String,
    // Actual nullable pre-getName state, retained if the proc read throws.
    name_ready: bool,
    vsize: u64,
    base_uptime: i64,
    rel_uptime: i64,
    base_utime: i64,
    base_stime: i64,
    base_minfaults: i64,
    base_majfaults: i64,
    rel_utime: i32,
    rel_stime: i32,
    rel_minfaults: i32,
    rel_majfaults: i32,
    interesting: bool,
    working: bool,
    active: bool,
    added: bool,
    removed: bool,
    // Original Stats.threadStats / workingThreads retain the same child Stats objects.
    thread_stats: Option<Vec<std::sync::Arc<Mutex<Stats>>>>,
    working_threads: Option<RefCell<Vec<std::sync::Arc<Mutex<Stats>>>>>,
}

#[derive(Default)]
struct State {
    first: bool,
    base: [i64; 6],
    rel: [i32; 6],
    good: bool,
    stats: Vec<Stats>,
    load: [f32; 3],
    current_sample_uptime: i64,
    last_sample_uptime: i64,
    current_sample_realtime: i64,
    last_sample_realtime: i64,
    current_sample_walltime: i64,
    last_sample_walltime: i64,
}

struct ProcessCpuTracker {
    include_threads: bool,
    jiffy_millis: i64,
    state: Mutex<State>,
}

#[allow(clippy::unnecessary_cast)] // libc time_t changes width between the x86 and x86_64 products.
fn clock_millis(clock: libc::clockid_t) -> i64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(clock, &mut time); }
    (time.tv_sec as i64).saturating_mul(1000)
        .saturating_add(time.tv_nsec as i64 / 1_000_000)
}

fn uptime_millis() -> i64 { clock_millis(libc::CLOCK_MONOTONIC) }

fn parse_proc_stat(content: &str) -> Option<(&str, Vec<&str>)> {
    // Linux comm is enclosed in parentheses and may itself contain spaces or ')'.
    let open = content.find('(')?;
    let close = content.rfind(") ")?;
    let name = &content[open + 1..close];
    let fields = content[close + 2..].split_ascii_whitespace().collect::<Vec<_>>();
    Some((name, fields))
}

fn proc_values(pid: i32, jiffy_millis: i64) -> Option<(String, i64, i64, i64, i64, u64)> {
    proc_values_at(&format!("/proc/{pid}/stat"), jiffy_millis)
}

fn proc_values_at(path: &str, jiffy_millis: i64)
    -> Option<(String, i64, i64, i64, i64, u64)> {
    let stat = fs::read_to_string(path).ok()?;
    let (name, fields) = parse_proc_stat(&stat)?;
    let read = |index: usize| fields.get(index)?.parse::<i64>().ok();
    Some((name.to_owned(), read(7)?, read(9)?,
        read(11)?.wrapping_mul(jiffy_millis), read(12)?.wrapping_mul(jiffy_millis),
        fields.get(20)?.parse::<u64>().ok()?))
}

// PROCESS_STATS_FORMAT stops at stime; only a newly detected Stats needs vsize/name.
fn proc_times_at(path: &str, jiffy_millis: i64) -> Option<(i64, i64, i64, i64)> {
    let stat = fs::read_to_string(path).ok()?;
    let (_, fields) = parse_proc_stat(&stat)?;
    let read = |index: usize| fields.get(index)?.parse::<i64>().ok();
    Some((read(7)?, read(9)?, read(11)?.wrapping_mul(jiffy_millis),
        read(12)?.wrapping_mul(jiffy_millis)))
}

fn process_name(pid: i32, base_name: &str, previous: Option<&str>) -> Result<String, CallbackFailure> {
    #[cfg(target_os = "android")]
    let name = crate::native_proc_stats_util::read_terminated_proc_file(
        &format!("/proc/{pid}/cmdline").encode_utf16().collect::<Vec<_>>(), 0)?;
    #[cfg(not(target_os = "android"))]
    let name = fs::read(format!("/proc/{pid}/cmdline")).ok().map(|bytes|
        String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or(&[])).encode_utf16().collect::<Vec<_>>());
    if let Some(name) = name {
        if name.len() > 1 {
            let start = name.iter().rposition(|unit| *unit == 47)
                .filter(|i| *i > 0 && *i + 1 < name.len()).map_or(0, |i| i + 1);
            // This pre-existing tracker stores native diagnostic/process names as UTF-8;
            // decode only after ProcStatsUtil has applied the original UTF-16 length/path rules.
            return Ok(String::from_utf16_lossy(&name[start..]));
        }
    }
    Ok(previous.unwrap_or(base_name).to_owned())
}

fn proc_pids() -> Vec<i32> { proc_pids_at("/proc") }

fn proc_pids_at(path: &str) -> Vec<i32> {
    let mut pids = fs::read_dir(path).ok().into_iter().flat_map(|entries| entries.flatten())
        .filter_map(|entry| entry.file_name().to_string_lossy().parse::<i32>().ok())
        .collect::<Vec<_>>();
    pids.sort_unstable();
    pids
}

impl ProcessCpuTracker {
    fn update(&self, state: &mut State) -> Result<(), CallbackFailure> {
        let now = uptime_millis();
        let realtime = clock_millis(libc::CLOCK_BOOTTIME);
        let walltime = clock_millis(libc::CLOCK_REALTIME);
        if let Ok(content) = fs::read_to_string("/proc/stat") {
            if let Some(line) = content.lines().find(|line| line.starts_with("cpu ")) {
                let values = line.split_ascii_whitespace().skip(1).take(7)
                    .map(str::parse::<i64>).collect::<Result<Vec<_>, _>>();
                if let Ok(values) = values {
                    if values.len() == 7 {
                        let current = [values[0].wrapping_add(values[1]), values[2], values[4],
                            values[5], values[6], values[3]];
                        for (index, value) in current.iter().enumerate() {
                            let time = value.wrapping_mul(self.jiffy_millis);
                            state.rel[index] = time.wrapping_sub(state.base[index]) as i32;
                            state.base[index] = time;
                        }
                        state.good = true;
                    }
                }
            }
        }
        state.last_sample_uptime = state.current_sample_uptime;
        state.current_sample_uptime = now;
        state.last_sample_realtime = state.current_sample_realtime;
        state.current_sample_realtime = realtime;
        state.last_sample_walltime = state.current_sample_walltime;
        state.current_sample_walltime = walltime;
        #[cfg(target_os = "android")]
        let policy = crate::native_strictmode_runtime::NativeStrictMode::allow_thread_disk_reads()
            .map_err(|error| error.into_callback_failure())?;
        let collect = self.collect_stats(state);
        #[cfg(target_os = "android")]
        policy.finish().map_err(|error| error.into_callback_failure())?;
        collect?;
        if let Ok(content) = fs::read_to_string("/proc/loadavg") {
            let load = content.split_ascii_whitespace().take(3)
                .map(str::parse::<f32>).collect::<Result<Vec<_>, _>>();
            if let Ok(load) = load {
                if load.len() == 3 { state.load.copy_from_slice(&load); }
            }
        }
        state.first = false;
        Ok(())
    }

    fn collect_stats(&self, state: &mut State) -> Result<(), CallbackFailure> {
        let pids = proc_pids();
        let mut index = 0;
        for pid in pids {
            while index < state.stats.len() && state.stats[index].pid < pid {
                let mut removed = state.stats.remove(index);
                mark_removed(&mut removed);
            }
            if index < state.stats.len() && state.stats[index].pid == pid {
                self.update_existing_stats(&mut state.stats[index], None)?;
            } else {
                // Original allProcs.add precedes proc parsing/getName. Errors retain both
                // the inserted Stats and all earlier mutations; no take-and-rollback snapshot.
                state.stats.insert(index, self.new_stats(pid, None));
                self.initialize_new_stats(&mut state.stats[index], None, state.first)?;
            }
            index += 1;
        }
        for mut removed in state.stats.drain(index..) { mark_removed(&mut removed); }
        Ok(())
    }

    fn update_existing_stats(&self, stats: &mut Stats, parent_pid: Option<i32>) -> Result<(), CallbackFailure> {
        stats.added = false;
        stats.working = false;
        if !stats.interesting { return Ok(()); }
        let uptime = uptime_millis();
        let path = match parent_pid {
            None => format!("/proc/{}/stat", stats.pid),
            Some(parent) => format!("/proc/{parent}/task/{}/stat", stats.pid),
        };
        let Some((minfaults, majfaults, utime, stime)) =
            proc_times_at(&path, self.jiffy_millis) else { return Ok(()); };
        if utime == stats.base_utime && stime == stats.base_stime {
            stats.rel_utime = 0;
            stats.rel_stime = 0;
            stats.rel_minfaults = 0;
            stats.rel_majfaults = 0;
            stats.active = false;
            return Ok(());
        }
        stats.active = true;
        if parent_pid.is_none() {
            if !stats.name_ready || stats.name == "app_process" || stats.name == "<pre-initialized>"
                || stats.name == "usap32" || stats.name == "usap64" {
                stats.name = process_name(stats.pid, &stats.base_name, stats.name_ready.then_some(stats.name.as_str()))?;
                stats.name_ready = true;
            }
            // Original recursive scan is conditional on the PROCESS having changed.
            // A thread-only Stats never has another threadStats list or cmdline read.
            if stats.thread_stats.is_some() { self.collect_thread_stats(stats, false)?; }
        }
        stats.rel_uptime = uptime.wrapping_sub(stats.base_uptime);
        stats.base_uptime = uptime;
        stats.rel_utime = utime.wrapping_sub(stats.base_utime) as i32;
        stats.rel_stime = stime.wrapping_sub(stats.base_stime) as i32;
        stats.base_utime = utime;
        stats.base_stime = stime;
        stats.rel_minfaults = minfaults.wrapping_sub(stats.base_minfaults) as i32;
        stats.rel_majfaults = majfaults.wrapping_sub(stats.base_majfaults) as i32;
        stats.base_minfaults = minfaults;
        stats.base_majfaults = majfaults;
        stats.working = true;
        Ok(())
    }

    fn new_stats(&self, pid: i32, parent_pid: Option<i32>) -> Stats {
        let directory = match parent_pid {
            None => format!("/proc/{pid}"),
            Some(parent) => format!("/proc/{parent}/task/{pid}"),
        };
        let uid = fs::metadata(&directory).map(|meta| meta.uid() as i32).unwrap_or(-1);
        let threads = self.include_threads && parent_pid.is_none();
        Stats { pid, uid, base_name: "<unknown>".to_owned(),
            name: "<unknown>".to_owned(), name_ready: false, vsize: 0, base_uptime: 0, rel_uptime: 0,
            base_utime: 0, base_stime: 0, base_minfaults: 0, base_majfaults: 0,
            rel_utime: 0, rel_stime: 0, rel_minfaults: 0, rel_majfaults: 0,
            interesting: false, working: false, active: false, added: false, removed: false,
            thread_stats: threads.then(Vec::new),
            working_threads: threads.then(|| RefCell::new(Vec::new())) }
    }

    fn initialize_new_stats(&self, stats: &mut Stats, parent_pid: Option<i32>, first: bool)
        -> Result<(), CallbackFailure> {
        let pid = stats.pid;
        stats.base_uptime = uptime_millis();
        let directory = match parent_pid {
            None => format!("/proc/{pid}"),
            Some(parent) => format!("/proc/{parent}/task/{pid}"),
        };
        if let Some((name, minfaults, majfaults, utime, stime, vsize)) =
            proc_values_at(&format!("{directory}/stat"), self.jiffy_millis) {
            stats.interesting = true;
            stats.base_name = name;
            stats.base_minfaults = minfaults;
            stats.base_majfaults = majfaults;
            stats.base_utime = utime;
            stats.base_stime = stime;
            stats.vsize = vsize;
        } else {
            // Same original non-throwing Slog.w after a failed new stat read.
            crate::native_log_output::warning(3, "ProcessCpuTracker",
                &format!("Skipping unknown process pid {pid}"));
        }
        if parent_pid.is_none() {
            stats.name = process_name(pid, &stats.base_name, None)?;
            stats.name_ready = true;
            if stats.thread_stats.is_some() { self.collect_thread_stats(stats, true)?; }
        } else if stats.interesting {
            stats.name = stats.base_name.clone();
            stats.name_ready = true;
        }
        stats.added = true;
        if !first && stats.interesting { stats.working = true; }
        Ok(())
    }

    fn collect_thread_stats(&self, parent: &mut Stats, first: bool) -> Result<(), CallbackFailure> {
        let pids = proc_pids_at(&format!("/proc/{}/task", parent.pid));
        let parent_pid = parent.pid;
        let entries = parent.thread_stats.as_mut().expect("threadStats exists at each call");
        let mut index = 0;
        for pid in pids {
            while index < entries.len() && entries[index].lock().unwrap().pid < pid {
                let removed = entries.remove(index);
                mark_removed(&mut removed.lock().unwrap());
            }
            if index < entries.len() && entries[index].lock().unwrap().pid == pid {
                self.update_existing_stats(&mut entries[index].lock().unwrap(), Some(parent_pid))?;
            } else {
                entries.insert(index, std::sync::Arc::new(Mutex::new(self.new_stats(pid, Some(parent_pid)))));
                self.initialize_new_stats(&mut entries[index].lock().unwrap(), Some(parent_pid), first)?;
            }
            index += 1;
        }
        for removed in entries.drain(index..) { mark_removed(&mut removed.lock().unwrap()); }
        Ok(())
    }

}

fn mark_removed(stats: &mut Stats) {
    stats.rel_utime = 0;
    stats.rel_stime = 0;
    stats.rel_minfaults = 0;
    stats.rel_majfaults = 0;
    stats.removed = true;
    stats.working = true;
}

fn compare_load(left: &Stats, right: &Stats) -> std::cmp::Ordering {
    compare_load_values(load_values(left), load_values(right))
}

fn load_values(stats: &Stats) -> (i32, bool, bool) {
    (stats.rel_utime.wrapping_add(stats.rel_stime), stats.added, stats.removed)
}

fn compare_load_values(left: (i32, bool, bool), right: (i32, bool, bool))
    -> std::cmp::Ordering {
    right.0.cmp(&left.0).then_with(|| right.1.cmp(&left.1))
        .then_with(|| {
            if left.2 == right.2 { std::cmp::Ordering::Equal }
            else if left.1 { std::cmp::Ordering::Less }
            else { std::cmp::Ordering::Greater }
        })
}

fn append_ratio(out: &mut String, numerator: i64, denominator: i32) {
    let thousands = numerator.wrapping_mul(1000) / i64::from(denominator);
    let hundreds = thousands / 10;
    let _ = write!(out, "{hundreds}");
    if hundreds < 10 {
        let remainder = thousands - hundreds * 10;
        if remainder != 0 { let _ = write!(out, ".{remainder}"); }
    }
}

#[allow(clippy::too_many_arguments)]
fn append_process_cpu(out: &mut String, prefix: &str, pid: i32, name: &str,
    total_time: i32, user: i32, system: i32, iowait: i32, irq: i32, softirq: i32,
    min_faults: i32, maj_faults: i32) {
    out.push_str(prefix);
    let total_time = if total_time == 0 { 1 } else { total_time };
    let total = user.wrapping_add(system).wrapping_add(iowait).wrapping_add(irq)
        .wrapping_add(softirq);
    append_ratio(out, i64::from(total), total_time);
    out.push_str("% ");
    if pid >= 0 { let _ = write!(out, "{pid}/"); }
    let _ = write!(out, "{name}: ");
    append_ratio(out, i64::from(user), total_time);
    out.push_str("% user + ");
    append_ratio(out, i64::from(system), total_time);
    out.push_str("% kernel");
    for (value, label) in [(iowait, "iowait"), (irq, "irq"), (softirq, "softirq")] {
        if value > 0 {
            out.push_str(" + ");
            append_ratio(out, i64::from(value), total_time);
            let _ = write!(out, "% {label}");
        }
    }
    if min_faults > 0 || maj_faults > 0 {
        out.push_str(" / faults:");
        if min_faults > 0 { let _ = write!(out, " {min_faults} minor"); }
        if maj_faults > 0 { let _ = write!(out, " {maj_faults} major"); }
    }
    out.push('\n');
}

fn working_stats(state: &State) -> Vec<&Stats> {
    let mut working = state.stats.iter().filter(|stat| stat.working).collect::<Vec<_>>();
    for stat in &working {
        if let Some(threads) = stat.thread_stats.as_ref().filter(|threads| threads.len() > 1) {
            let mut selected = stat.working_threads.as_ref().unwrap().borrow_mut();
            selected.clear();
            for thread in threads {
                if thread.lock().unwrap().working { selected.push(thread.clone()); }
            }
            // Acquire one actual Stats at a time: sort may compare an entry with itself.
            selected.sort_by(|left, right| {
                let left = load_values(&left.lock().unwrap());
                let right = load_values(&right.lock().unwrap());
                compare_load_values(left, right)
            });
        }
    }
    // Java Collections.sort is stable; equal-load entries stay in original PID order.
    working.sort_by(|left, right| compare_load(left, right));
    working
}

fn print_current_state_with_limit(state: &State, now: i64, max_processes: i32)
    -> Result<String, native_simple_date_format_numeric::Error> {
    // AOSP constructs SimpleDateFormat before it sorts the working processes.
    let (last_wall, current_wall) = native_simple_date_format_numeric::format_pair(
        state.last_sample_walltime, state.current_sample_walltime)?;
    let working = working_stats(state);
    let mut out = String::new();
    out.push_str("CPU usage from ");
    if now > state.last_sample_uptime {
        let _ = write!(out, "{}ms to {}ms ago", now.wrapping_sub(state.last_sample_uptime),
            now.wrapping_sub(state.current_sample_uptime));
    } else {
        let _ = write!(out, "{}ms to {}ms later", state.last_sample_uptime.wrapping_sub(now),
            state.current_sample_uptime.wrapping_sub(now));
    }
    let _ = write!(out, " ({last_wall} to {current_wall})");
    let sample_time = state.current_sample_uptime.wrapping_sub(state.last_sample_uptime);
    let sample_real_time = state.current_sample_realtime.wrapping_sub(state.last_sample_realtime);
    let percent_awake = if sample_real_time > 0 {
        sample_time.wrapping_mul(100) / sample_real_time
    } else { 0 };
    if percent_awake != 100 { let _ = write!(out, " with {percent_awake}% awake"); }
    out.push_str(":\n");
    let total_time = state.rel.iter().fold(0_i32, |sum, value| sum.wrapping_add(*value));
    for stat in working.into_iter().take(max_processes.max(0) as usize) {
        append_process_cpu(&mut out, if stat.added { " +" } else if stat.removed { " -" }
            else { "  " }, stat.pid, if stat.name_ready { &stat.name } else { "null" }, stat.rel_uptime as i32,
            stat.rel_utime, stat.rel_stime, 0, 0, 0, stat.rel_minfaults, stat.rel_majfaults);
        if !stat.removed {
            if let Some(threads) = &stat.working_threads {
                for thread in threads.borrow().iter() {
                    let thread = thread.lock().unwrap();
                    append_process_cpu(&mut out, if thread.added { "   +" }
                        else if thread.removed { "   -" } else { "    " }, thread.pid,
                        if thread.name_ready { &thread.name } else { "null" }, stat.rel_uptime as i32, thread.rel_utime,
                        thread.rel_stime, 0, 0, 0, 0, 0);
                }
            }
        }
    }
    append_process_cpu(&mut out, "", -1, "TOTAL", total_time,
        state.rel[0], state.rel[1], state.rel[2], state.rel[3], state.rel[4], 0, 0);
    Ok(out)
}

/// Original ProcessCpuTracker.printCurrentLoad, on this same tracker allocation.
/// The extra field-storage guard ends before the three original Float conversions.
/// # Safety
/// raw borrows the owner allocation issued to its live client. The caller retains that
/// client and holds the original external ProcessCpuTracker monitor until this returns.
/// This is a same-platform Rust reader, not a new SDK C interface or copied owner.
pub unsafe fn print_current_load(raw: *const c_void) -> String {
    let load = {
        let state = (*raw.cast::<ProcessCpuTracker>()).state.lock()
            .unwrap_or_else(|error| error.into_inner());
        state.load
    };
    let mut report = String::from("Load: ");
    report.push_str(&native_float_client::to_string(load[0]));
    report.push_str(" / ");
    report.push_str(&native_float_client::to_string(load[1]));
    report.push_str(" / ");
    report.push_str(&native_float_client::to_string(load[2]));
    report.push('\n');
    report
}

/// The existing formatter's original Calendar/Locale/ICU failure, without an opaque wrapper.
pub type PrintError = native_simple_date_format_numeric::Error;

/// Same original printCurrentState body and field read points, with its typed failure.
/// # Safety
/// raw is this owner's live tracker; its client and original external monitor remain
/// held until return. Returned errors retain their own original cause/source/readout;
/// their resident owner and destructor code must remain loaded until final error release.
pub unsafe fn print_current_state_original(raw: *const c_void, now: i64)
    -> Result<String, PrintError> {
    print_current_state_original_with_limit(raw, now, i32::MAX)
}

/// Original printCurrentState(now, maxProcessesToDump); all working lists are built
/// before limiting the parent rows, and each selected parent's threads still follow it.
/// # Safety
/// Same live client/monitor and escaped-error/source contract as the unlimited reader.
pub unsafe fn print_current_state_original_with_limit(raw: *const c_void, now: i64,
    max_processes: i32) -> Result<String, PrintError> {
    let state = (*raw.cast::<ProcessCpuTracker>()).state.lock()
        .unwrap_or_else(|error| error.into_inner());
    print_current_state_with_limit(&state, now, max_processes)
}

struct PrintResult(Result<String, native_simple_date_format_numeric::Error>);

#[no_mangle]
/// # Safety
/// `raw` borrows a live tracker; its original external monitor is held by the caller.
pub unsafe extern "C" fn native_process_cpu_tracker_print_current_state(raw: *const c_void,
    now: i64) -> *mut c_void {
    let state = (*raw.cast::<ProcessCpuTracker>()).state.lock()
        .unwrap_or_else(|error| error.into_inner());
    Box::into_raw(Box::new(PrintResult(print_current_state_with_limit(&state, now, i32::MAX)))).cast()
}

#[no_mangle]
/// # Safety
/// `raw` is a live print result and `emit` copies its borrowed text before returning.
pub unsafe extern "C" fn native_process_cpu_tracker_print_result_view(raw: *const c_void,
    context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> bool {
    match &(*raw.cast::<PrintResult>()).0 {
        Ok(report) => { emit(context, report.as_ptr(), report.len()); true }
        Err(error) => {
            let detail = error.to_string();
            emit(context, detail.as_ptr(), detail.len());
            false
        }
    }
}

#[no_mangle]
/// # Safety
/// `raw` is the unique owned print result with no outstanding borrows.
pub unsafe extern "C" fn native_process_cpu_tracker_print_result_release(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<PrintResult>()));
}

#[cfg_attr(not(native_framework_libcore), no_mangle)]
#[allow(clippy::unnecessary_cast)] // sysconf returns c_long, which is 32-bit for x86.
pub extern "C" fn native_process_cpu_tracker_create(include_threads: bool) -> *mut c_void {
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 { return std::ptr::null_mut(); }
    Box::into_raw(Box::new(ProcessCpuTracker { include_threads, jiffy_millis: 1000 / hz as i64,
        state: Mutex::new(State { first: true, ..State::default() }) })).cast()
}

#[cfg_attr(not(native_framework_libcore), no_mangle)]
/// # Safety
/// `raw` is the unique owned result of create and has no outstanding borrows.
pub unsafe extern "C" fn native_process_cpu_tracker_release(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<ProcessCpuTracker>()));
}

/// # Safety
/// `raw` borrows a live tracker, and the caller holds its original external monitor.
pub unsafe fn init(raw: *mut c_void) -> Result<(), CallbackFailure> {
    let tracker = &*raw.cast::<ProcessCpuTracker>();
    let mut state = tracker.state.lock().unwrap_or_else(|error| error.into_inner());
    state.first = true;
    tracker.update(&mut state)
}

/// # Safety
/// `raw` borrows a live tracker, and the caller holds its original external monitor.
pub unsafe fn update(raw: *mut c_void) -> Result<(), CallbackFailure> {
    let tracker = &*raw.cast::<ProcessCpuTracker>();
    let mut state = tracker.state.lock().unwrap_or_else(|error| error.into_inner());
    tracker.update(&mut state)
}

#[cfg_attr(not(native_framework_libcore), no_mangle)]
/// # Safety
/// `raw` borrows a live tracker; `times` has six writable i32 entries; `emit` only borrows each
/// name for the duration of the call and cannot retain it.
pub unsafe extern "C" fn native_process_cpu_tracker_snapshot(raw: *const c_void,
    context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, i32, i32, *const u8, usize, u64,
        i32, i32, i32, i32, bool, bool, bool), times: *mut i32) -> bool {
    let state = (*raw.cast::<ProcessCpuTracker>()).state.lock()
        .unwrap_or_else(|error| error.into_inner());
    std::ptr::copy_nonoverlapping(state.rel.as_ptr(), times, 6);
    let good = state.good;
    let stats = state.stats.clone();
    drop(state);
    for stat in &stats {
        emit(context, stat.pid, stat.uid, stat.name.as_ptr(), stat.name.len(), stat.vsize,
            stat.rel_utime, stat.rel_stime, stat.rel_minfaults, stat.rel_majfaults,
            stat.working, stat.active, stat.added);
    }
    good
}

#[cfg_attr(not(native_framework_libcore), no_mangle)]
/// # Safety
/// `raw` borrows a live tracker; `emit` synchronously copies each PID before returning.
pub unsafe extern "C" fn native_process_cpu_tracker_working_pids(raw: *const c_void,
    context: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, i32)) {
    let state = (*raw.cast::<ProcessCpuTracker>()).state.lock()
        .unwrap_or_else(|error| error.into_inner());
    for stat in working_stats(&state) { emit(context, stat.pid); }
}

#[cfg_attr(not(native_framework_libcore), no_mangle)]
/// # Safety
/// `raw` borrows a live tracker.
pub unsafe extern "C" fn native_process_cpu_tracker_pid_cpu_time(raw: *const c_void,
    pid: i32) -> i64 {
    let tracker = &*raw.cast::<ProcessCpuTracker>();
    proc_values(pid, tracker.jiffy_millis)
        .map(|(_, _, _, user, system, _)| user.wrapping_add(system)).unwrap_or(0)
}

#[no_mangle]
/// # Safety
/// `raw` borrows a live tracker.
pub unsafe extern "C" fn native_process_cpu_tracker_pid_delay_time(_: *const c_void,
    pid: i32) -> i64 {
    fs::read_to_string(format!("/proc/{pid}/schedstat")).ok()
        .and_then(|value| value.split_ascii_whitespace().nth(1)?.parse::<i64>().ok())
        .map(|nanoseconds| nanoseconds / 1_000_000).unwrap_or(0)
}
