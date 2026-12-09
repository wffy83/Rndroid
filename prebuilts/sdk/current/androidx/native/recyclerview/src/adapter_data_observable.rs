// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecyclerView.AdapterDataObservable. Reverse notification reads the original
//! Framework Observable.mObservers/Core ArrayList live slot on EVERY iteration.
use native_database_observable_client::{Observable, ObserverClass};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewWeak;
use std::rc::Rc;

pub trait AdapterDataObserver {
    fn class_name(&self) -> &'static str;
    fn on_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_item_range_changed(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_item_range_inserted(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_item_range_removed(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_item_range_moved(&self, _from: i32, _to: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_state_restoration_policy_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
/// One original AdapterDataObserver. Observable owns it while registered.
/// Its enclosing View is held only while a selected notification runs.
pub struct Observer {
    implementation: Rc<dyn AdapterDataObserver>, enclosing: ViewWeak,
}
impl Observer {
    pub fn new(implementation: Rc<dyn AdapterDataObserver>, enclosing: ViewWeak) -> Rc<Self> {
        Rc::new(Self { implementation, enclosing })
    }
}
impl native_database_observable_client::Observer for Observer {
    fn class_name(&self) -> &'static str { self.implementation.class_name() }
    fn enclosing_view(&self) -> Option<&ViewWeak> { Some(&self.enclosing) }
}

static ADAPTER_DATA_OBSERVER: ObserverClass<Observer> = ObserverClass::new();

pub struct AdapterDataObservable { original: Observable<Observer> }
impl AdapterDataObservable {
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { original: Observable::new(&ADAPTER_DATA_OBSERVER)? })
    }
    pub fn register(&self, observer: Option<&Rc<Observer>>) -> Result<(), CallbackFailure> {
        self.original.register(observer)
    }
    pub fn unregister(&self, observer: Option<&Rc<Observer>>) -> Result<(), CallbackFailure> {
        self.original.unregister(observer)
    }
    pub fn has_observers(&self) -> Result<bool, CallbackFailure> { Ok(self.original.observer_count()? != 0) }
    fn notify(&self, mut call: impl FnMut(&dyn AdapterDataObserver) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        // Reentrant edits affect subsequent reads, just as in AndroidX.
        let mut index = self.original.observer_count()?.wrapping_sub(1);
        while index >= 0 {
            self.original.with_observer(index, |observer| call(observer.implementation.as_ref()))?;
            index -= 1;
        }
        Ok(())
    }
    pub fn notify_changed(&self) -> Result<(), CallbackFailure> { self.notify(|observer| observer.on_changed()) }
    pub fn notify_item_range_changed(&self, start: i32, count: i32) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_item_range_changed(start, count))
    }
    pub fn notify_item_range_inserted(&self, start: i32, count: i32) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_item_range_inserted(start, count))
    }
    pub fn notify_item_range_removed(&self, start: i32, count: i32) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_item_range_removed(start, count))
    }
    pub fn notify_item_moved(&self, from: i32, to: i32) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_item_range_moved(from, to, 1))
    }
    pub fn notify_state_restoration_policy_changed(&self) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_state_restoration_policy_changed())
    }
}
