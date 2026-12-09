// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GapWorker registration on the RecyclerView's Looper. The TLS slot owns the
//! worker and each registered entry retains the same View allocation.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewResult};
use std::{cell::{Cell, RefCell}, ffi::c_void, rc::{Rc, Weak}, sync::Mutex};

// One fixed field in this original owner, not a Java key or a shared TLS map.
static GAP_WORKER_KEY: Mutex<Option<u32>> = Mutex::new(None);
extern "C" {
    fn pthread_key_create(key: *mut u32, destructor: Option<unsafe extern "C" fn(*mut c_void)>) -> i32;
    fn pthread_getspecific(key: u32) -> *mut c_void;
    fn pthread_setspecific(key: u32, value: *const c_void) -> i32;
}
// ABI-INTEROP: pthread_key_create
unsafe extern "C" fn retire_worker(pointer: *mut c_void) {
    // pthread has cleared this slot. Retire its one Rc on the originating Looper.
    drop(unsafe { Rc::from_raw(pointer.cast::<GapWorker>()) });
}
fn tls_error(code: i32) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::from_raw_os_error(code))
}
fn worker_key() -> Result<u32, CallbackFailure> {
    let result = {
        let mut stored = GAP_WORKER_KEY.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(key) = *stored { return Ok(key); }
        let mut key = 0;
        let code = unsafe { pthread_key_create(&mut key, Some(retire_worker)) };
        if code == 0 { *stored = Some(key); Ok(key) } else { Err(code) }
    };
    result.map_err(tls_error) // No CF constructor or callback under the key-initialization lock.
}
fn current_worker(key: u32) -> Option<Rc<GapWorker>> {
    // publish_worker is the only issuer for this TLS key on this thread.
    let worker = unsafe { pthread_getspecific(key) }.cast::<GapWorker>();
    if worker.is_null() { return None; }
    unsafe {
        Rc::increment_strong_count(worker);
        Some(Rc::from_raw(worker))
    }
}
fn publish_worker(key: u32, worker: &Rc<GapWorker>) -> Result<(), CallbackFailure> {
    let slot = Rc::into_raw(worker.clone());
    // Display lookup can reenter attach. Replace the current slot at publication.
    let previous = unsafe { pthread_getspecific(key) }.cast::<GapWorker>();
    let code = unsafe { pthread_setspecific(key, slot.cast()) };
    if code != 0 {
        drop(unsafe { Rc::from_raw(slot) });
        return Err(tls_error(code));
    }
    // Publish before final release of the previous worker or any of its Views.
    if !previous.is_null() { drop(unsafe { Rc::from_raw(previous) }); }
    Ok(())
}
pub struct GapWorker {
    recycler_views: RefCell<Vec<ViewMember>>,
    pub post_time_ns: Cell<i64>,
    pub frame_interval_ns: Cell<i64>,
}
#[derive(Clone)]
pub struct WorkerBinding(WorkerOwner);
#[derive(Clone)]
enum WorkerOwner{
    // The original RV assignment happens before refresh-rate query and TLS
    // set. A failure there must leave a genuinely owned new worker in the RV.
    Constructing(Rc<GapWorker>),
    NativeTls(Weak<GapWorker>),
}
impl GapWorker{
    fn new() -> Rc<Self> {
        Rc::new(Self {
            recycler_views: RefCell::new(Vec::new()),
            post_time_ns: Cell::new(0),
            frame_interval_ns: Cell::new(0),
        })
    }
    /// Original TLS get -> assignment/new -> display query -> TLS set -> add.
    /// Publication is only the actual Rust field assignment, not a fallible
    /// support transaction. Existing workers never query the display again.
    /// The caller is the View's attach callback on its Looper.
    pub(super) fn attach(view:&ViewResult,
        mut publish:impl FnMut(Option<WorkerBinding>),
        new_interval:impl FnOnce()->Result<i64,CallbackFailure>)->Result<(),CallbackFailure>{
        let key=worker_key()?;
        let previous=current_worker(key);
        let worker=if let Some(worker)=previous{
            publish(Some(WorkerBinding(WorkerOwner::NativeTls(Rc::downgrade(&worker)))));
            worker
        }else{
            publish(None);
            let worker=Self::new();
            publish(Some(WorkerBinding(WorkerOwner::Constructing(worker.clone()))));
            worker.frame_interval_ns.set(new_interval()?);
            publish_worker(key, &worker)?;
            // Fold the inward RV edge only after the real TLS owner exists,
            // and before the worker acquires any registered View data.
            publish(Some(WorkerBinding(WorkerOwner::NativeTls(Rc::downgrade(&worker)))));
            worker
        };
        worker.add(view.member())
    }
    fn add(&self, view: &ViewMember) -> Result<(), CallbackFailure> {
        let mut views = self.recycler_views.borrow_mut();
        if views.try_reserve(1).is_err() {
            drop(views);
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        views.push(view.clone());
        Ok(())
    }
    fn remove(&self, view: &ViewMember) {
        let removed = {
            let mut views = self.recycler_views.borrow_mut();
            views.iter().position(|child| child.identity() == view.identity()).map(|index| views.remove(index))
        };
        drop(removed);
    }
}
impl WorkerBinding{
    pub(super) fn remove(&self,view:&ViewResult)->Result<(),CallbackFailure>{
        let worker=match &self.0{
            WorkerOwner::Constructing(worker)=>worker.clone(),
            WorkerOwner::NativeTls(worker)=>worker.upgrade().ok_or_else(||boundary(
                "original GapWorker TLS lifetime invariant lost"))?,
        };
        worker.remove(view.member());
        Ok(())
    }
}
fn boundary(message:&'static str)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))
}
