// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Opt-in View leak report under the existing `debug.native.lifetime` switch.
//!
//! Every window root removed by ViewRootImpl.doDie, in any process (Activity, Dialog,
//! popup, IME or system window), has its View tree recorded as weak edges and scalar
//! identities only; trees removed at least two seconds earlier are reported then.
//! no View, APP payload, Context or code is retained by this report. While enabled, every
//! issued View member (the strong ViewBinding an APP field keeps), every member copy and
//! every outward physical lease records its stack, so a View that outlives its window is
//! accompanied by candidate creation/copy stacks. Their heuristic release pairing does
//! not identify the actual remaining owner. Root-most retained Views are investigation
//! starting points, not proof of a cycle. Holder stacks are a second, costly level: they
//! slow startup by tens of seconds, so they are captured only while separately enabled.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use super::View;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicU64, Ordering}};

static ENABLED: AtomicBool = AtomicBool::new(false);
static STACKS: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(1);
// Live member cells: (id, View address); their stacks are the `created` retains.
static MEMBERS: Mutex<Vec<(u64, usize)>> = Mutex::new(Vec::new());
static SNAPSHOTS: Mutex<Vec<Snapshot>> = Mutex::new(Vec::new());
static RETAINS: Mutex<Vec<Retain>> = Mutex::new(Vec::new());
static LEASES: Mutex<Vec<Lease>> = Mutex::new(Vec::new());
const MIN_AGE: std::time::Duration = std::time::Duration::from_secs(2);
const ROOT_LIMIT: usize = 12;
const FRAMES: usize = 22;

struct Lease { id: u64, view: usize, trace: Option<native_thread_client::StackTrace> }
// A member copy (C retain) records a candidate APP storage location.
// Each release is paired with the copy whose outer call chain it shares most deeply, so
// copies made and dropped by the same caller tend to cancel. Different fields/cells can
// share a call chain, so neither a remaining stack nor its count proves a live holder.
struct Retain { view: Weak<View>, address: usize, created: bool, pcs: Vec<u64>, trace: Option<native_thread_client::StackTrace> }
fn pcs(trace: &native_thread_client::StackTrace) -> Vec<u64> {
    (0..trace.info().count).filter_map(|index| trace.frame(index)).map(|frame| frame.pc).collect()
}
fn shared_outer(a: &[u64], b: &[u64]) -> usize {
    a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count()
}
struct Node { view: Weak<View>, address: usize, parent: usize, depth: u32, class: String }
struct Snapshot { id: u64, label: String, taken: std::time::Instant, nodes: Vec<Node> }

// Refreshed at each window removal; members issued before the first refresh carry no stack.
fn refresh() {
    let flag = |name| native_system_properties::get_boolean(name, false).unwrap_or(false);
    let enabled = flag("debug.native.lifetime");
    ENABLED.store(enabled, Ordering::Relaxed);
    STACKS.store(enabled && flag("debug.native.lifetime.stacks"), Ordering::Relaxed);
}

/// ViewRootImpl.doDie: reports earlier removed trees, then records this one.
pub fn window_removed(label: std::fmt::Arguments<'_>, root: &Arc<View>) {
    refresh();
    if !enabled() { return; }
    report();
    snapshot(&label.to_string(), root);
}
fn enabled() -> bool { ENABLED.load(Ordering::Relaxed) }
fn stacks() -> bool { STACKS.load(Ordering::Relaxed) }
fn log(message: &str) { crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeLifetime", message); }

pub(in crate::native_view) fn register_member(view: &Arc<View>) -> u64 {
    if !enabled() { return 0; }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    MEMBERS.lock().unwrap_or_else(|e| e.into_inner()).push((id, Arc::as_ptr(view) as usize));
    if stacks() { push_retain(view, true, native_thread_client::StackTrace::capture()); }
    id
}
fn push_retain(view: &Arc<View>, created: bool, trace: Option<native_thread_client::StackTrace>) {
    let pcs = trace.as_ref().map(pcs).unwrap_or_default();
    RETAINS.lock().unwrap_or_else(|e| e.into_inner()).push(Retain {
        view: Arc::downgrade(view), address: Arc::as_ptr(view) as usize, created, pcs, trace });
}
/// An outward physical View lease (APP-held ViewResult source, queued source).
pub(in crate::native_view) fn register_lease(view: &Arc<View>) -> u64 {
    if !stacks() { return 0; }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let trace = native_thread_client::StackTrace::capture();
    LEASES.lock().unwrap_or_else(|e| e.into_inner()).push(Lease { id, view: Arc::as_ptr(view) as usize, trace });
    id
}
pub(in crate::native_view) fn unregister_lease(id: u64) {
    if id == 0 { return; }
    let removed = {
        let mut leases = LEASES.lock().unwrap_or_else(|e| e.into_inner());
        leases.iter().position(|lease| lease.id == id).map(|index| leases.swap_remove(index))
    };
    drop(removed);
}
pub(in crate::native_view) fn note_retain(view: &Arc<View>) {
    if !stacks() { return; }
    push_retain(view, false, native_thread_client::StackTrace::capture());
}
pub(in crate::native_view) fn note_release(view: &Arc<View>) {
    if !stacks() { return; }
    let release = native_thread_client::StackTrace::capture().as_ref().map(pcs).unwrap_or_default();
    let address = Arc::as_ptr(view) as usize;
    let removed = {
        let mut retains = RETAINS.lock().unwrap_or_else(|e| e.into_inner());
        let best = retains.iter().enumerate().filter(|(_, retain)| retain.address == address)
            .map(|(index, retain)| (index, shared_outer(&retain.pcs, &release))).max_by_key(|(_, depth)| *depth);
        best.map(|(index, _)| retains.swap_remove(index))
    };
    drop(removed);
}
pub(in crate::native_view) fn unregister_member(id: u64) {
    if id == 0 { return; }
    let mut members = MEMBERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(index) = members.iter().position(|member| member.0 == id) { members.swap_remove(index); }
}

// Records `root`'s current tree before its window is removed. Only weak edges are kept.
fn snapshot(label: &str, root: &Arc<View>) {
    let mut nodes = Vec::new();
    let mut stack: Vec<(Arc<View>, Option<Arc<super::ViewGroup>>, usize, u32)> =
        vec![(root.clone(), root_group(root), 0, 0)];
    while let Some((view, group, parent, depth)) = stack.pop() {
        let address = Arc::as_ptr(&view) as usize;
        nodes.push(Node { view: Arc::downgrade(&view), address, parent, depth,
            class: String::from_utf16_lossy(&view.class_name) });
        if let Some(group) = group {
            for child in group.diag_children() {
                stack.push((child.inherited_view().clone(), child.inherited_group(), address, depth + 1));
            }
        }
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    log(&format!("event=view_leak_snapshot label={label} nodes={} snapshot={id}", nodes.len()));
    SNAPSHOTS.lock().unwrap_or_else(|e| e.into_inner())
        .push(Snapshot { id, label: label.to_owned(), taken: std::time::Instant::now(), nodes });
}
fn root_group(view: &Arc<View>) -> Option<Arc<super::ViewGroup>> {
    let allocation = view.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    allocation.and_then(|allocation| allocation.upgrade()).and_then(|allocation| allocation.inherited_group())
}

// Reports every snapshot at least two seconds old, then forgets it.
fn report() {
    let due: Vec<Snapshot> = {
        let mut snapshots = SNAPSHOTS.lock().unwrap_or_else(|e| e.into_inner());
        let (due, keep) = std::mem::take(&mut *snapshots).into_iter()
            .partition(|snapshot| snapshot.taken.elapsed() >= MIN_AGE);
        *snapshots = keep;
        due
    };
    for snapshot in due { report_one(snapshot); }
    // Copies of released Views carry no further information.
    let dead: Vec<Retain> = {
        let mut retains = RETAINS.lock().unwrap_or_else(|e| e.into_inner());
        let (dead, keep) = std::mem::take(&mut *retains).into_iter()
            .partition(|retain| retain.view.strong_count() == 0);
        *retains = keep;
        dead
    };
    drop(dead);
}

fn report_one(snapshot: Snapshot) {
    // Upgrade only for the duration of this report; strong counts exclude that upgrade.
    let live: Vec<(&Node, Arc<View>)> = snapshot.nodes.iter()
        .filter_map(|node| node.view.upgrade().map(|view| (node, view))).collect();
    log(&format!("event=view_leak label={} nodes={} leaked={} snapshot={}", snapshot.label, snapshot.nodes.len(), live.len(), snapshot.id));
    if live.is_empty() { return; }
    let leaked: std::collections::BTreeSet<usize> = live.iter().map(|(node, _)| node.address).collect();
    let mut classes = std::collections::BTreeMap::<&str, usize>::new();
    for (node, _) in &live { *classes.entry(node.class.as_str()).or_default() += 1; }
    let summary: Vec<String> = classes.iter().map(|(class, count)| format!("{class}x{count}")).collect();
    log(&format!("event=view_leak_classes label={} {}", snapshot.label, summary.join(" ")));
    let mut roots: Vec<&(&Node, Arc<View>)> = live.iter()
        .filter(|(node, _)| node.parent == 0 || !leaked.contains(&node.parent)).collect();
    roots.sort_by_key(|entry| entry.0.depth);
    for (rank, (node, view)) in roots.iter().take(ROOT_LIMIT).enumerate() {
        let members = MEMBERS.lock().unwrap_or_else(|e| e.into_inner())
            .iter().filter(|member| member.1 == node.address).count();
        log(&format!("event=view_leak_root label={} rank={rank} class={} depth={} strong={} members={members}",
            snapshot.label, node.class, node.depth, Arc::strong_count(view) - 1));
        // Candidate member stacks; heuristic pairing does not establish the live owner.
        let (created, copied): (Vec<_>, Vec<_>) = {
            let retains = RETAINS.lock().unwrap_or_else(|e| e.into_inner());
            retains.iter().filter(|retain| retain.address == node.address)
                .map(|retain| (retain.created, retain.trace.as_ref().and_then(|trace| trace.try_clone())))
                .partition(|(created, _)| *created)
        };
        let leases: Vec<Option<native_thread_client::StackTrace>> = {
            let leases = LEASES.lock().unwrap_or_else(|e| e.into_inner());
            leases.iter().filter(|lease| lease.view == node.address)
                .map(|lease| lease.trace.as_ref().and_then(|trace| trace.try_clone())).collect()
        };
        let created = dedup(created.into_iter().map(|x| x.1).collect()).into_iter().map(|trace| ("candidate-created", trace));
        let copied = dedup(copied.into_iter().map(|x| x.1).collect()).into_iter().map(|trace| ("candidate-copied", trace));
        let leased = dedup(leases).into_iter().map(|trace| ("live-lease", trace));
        for (kind, trace) in created.chain(copied).chain(leased) {
            let mut text = format!("event=view_leak_holder label={} rank={rank} kind={kind} count={}", snapshot.label, trace.1);
            if let Some(trace) = trace.0 {
                for index in 2..trace.info().count.min(FRAMES) {
                    if let Some(frame) = trace.format_frame(index) {
                        text.push_str(&format!("\n  #{index:02} {}", String::from_utf8_lossy(&frame)));
                    }
                }
            }
            log(&text);
        }
    }
    drop(live);
}

// Group identical creation stacks so one APP field is reported once with its count.
fn dedup(traces: Vec<Option<native_thread_client::StackTrace>>)
    -> Vec<(Option<native_thread_client::StackTrace>, usize)> {
    let mut groups: Vec<(Vec<u64>, Option<native_thread_client::StackTrace>, usize)> = Vec::new();
    for trace in traces {
        let key: Vec<u64> = trace.as_ref().map(|trace| (0..trace.info().count.min(FRAMES))
            .filter_map(|index| trace.frame(index)).map(|frame| frame.pc).collect()).unwrap_or_default();
        match groups.iter_mut().find(|group| group.0 == key) {
            Some(group) => group.2 += 1,
            None => groups.push((key, trace, 1)),
        }
    }
    groups.into_iter().map(|(_, trace, count)| (trace, count)).collect()
}
