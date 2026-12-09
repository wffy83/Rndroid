// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Bounded Quickstep ViewPool. A miss inflates on the owning UI thread,
//! and the original recycle path fills slots as cards leave the view.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_layout_inflater_client::LayoutInflaterResident;
use native_view_client::{
    ConstructorContext, OwnedView, ViewMember, ViewClass, ViewOwner, ViewResult, ViewWeak,
};
use std::sync::{Arc, Mutex, MutexGuard};

struct Slots<T> {
    values: Vec<Option<ViewMember<T>>>,
    current: usize,
}
pub struct ViewPool<T: 'static> {
    slots: Mutex<Slots<T>>,
    class: &'static ViewClass<T>,
    inflater: LayoutInflaterResident,
    parent: Option<ViewWeak>,
    layout_id: u32,
}
impl<T: 'static> ViewPool<T> {
    pub fn new(
        context: &ConstructorContext,
        parent: Option<&ViewResult>,
        layout_id: u32,
        max_size: usize,
        class: &'static ViewClass<T>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let parent = parent.map(|view| view.weak_binding()).transpose()?;
        let inflater = LayoutInflaterResident::from_context(context)?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(max_size)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(max_size, || None);
        Ok(Arc::new(Self {
            slots: Mutex::new(Slots { values, current: 0 }),
            class,
            inflater,
            parent,
            layout_id,
        }))
    }

    fn add_to_pool(&self, member: ViewMember<T>) -> Result<(), CallbackFailure> {
        let mut slots = lock(&self.slots);
        if slots.current >= slots.values.len() {
            return Ok(());
        }
        let current = slots.current;
        let old = std::mem::replace(&mut slots.values[current], Some(member));
        slots.current += 1;
        drop(slots);
        drop(old);
        Ok(())
    }
    /// The Reusable implementor has completed onRecycle before storing its
    /// original ViewMember back in the bounded array.
    pub fn recycle_view(&self, view: &ViewResult) -> Result<(), CallbackFailure> {
        let view = self.class.borrow(view)?.ok_or_else(cast_failure)?;
        self.add_to_pool(view.member())
    }

    pub fn get_view(&self, owner: &ViewOwner<'_>) -> Result<OwnedView<T>, CallbackFailure> {
        let found = {
            let mut slots = lock(&self.slots);
            if slots.current > 0 {
                slots.current -= 1;
                slots.values[slots.current].clone()
            } else {
                None
            }
        };
        // Deliberately do not null the popped array element: original Object[]
        // keeps it strong until overwritten or this actual pool finally dies.
        if let Some(view) = found {
            return view.acquire(owner);
        }
        let parent = self
            .parent
            .as_ref()
            .map(|parent| parent.rooted())
            .transpose()?;
        let view = self.inflater.inflate_with_attach(
            self.layout_id,
            parent.as_ref().map(|view| view.view()),
            false,
        )?;
        self.class.own(view)?.ok_or_else(cast_failure)
    }
}
fn cast_failure() -> CallbackFailure {
    native_throwable_sdk::class_cast_message(Some(
        &"View has no required original Quickstep declaring class".to_utf16_vec(),
    ))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
