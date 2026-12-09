// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewGroup.TouchTarget and its one shared 32-entry linked pool.
//! Keep next mutable even after recycling: an old dispatch frame can retain
//! the same target while a reentrant callback recycles/reuses that allocation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
pub(super) struct TouchTarget { fields: Mutex<TargetFields> }
struct TargetFields { child: Option<ViewReference>, bits: i32, next: Option<Arc<TouchTarget>> }
struct Pool { head: Option<Arc<TouchTarget>>, count: usize }
static POOL: Mutex<Pool> = Mutex::new(Pool { head: None, count: 0 });
impl TouchTarget {
    pub(super) fn obtain(child: ViewReference, bits: i32) -> Arc<Self> {
        let target = {
            let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(target) = pool.head.take() {
                pool.head = target.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next.take();
                pool.count -= 1;
                target
            } else { Arc::new(Self { fields: Mutex::new(TargetFields { child: None, bits: 0, next: None }) }) }
        };
        let old = {
            let mut fields = target.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = fields.child.replace(child); fields.bits = bits; old
        };
        drop(old); target
    }
    pub(super) fn child(&self) -> Option<ViewReference> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child.clone()
    }
    pub(super) fn bits(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bits }
    pub(super) fn add_bits(&self, bits: i32) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bits |= bits; }
    pub(super) fn remove_bits(&self, bits: i32) -> bool {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.bits &= !bits; fields.bits == 0
    }
    pub(super) fn next(&self) -> Option<Arc<Self>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next.clone()
    }
    pub(super) fn set_next(&self, next: Option<Arc<Self>>) {
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next, next);
        drop(old);
    }
    pub(super) fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child.is_none() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"already recycled once".to_utf16_vec())));
        }
        let retired = {
            let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let next = if pool.count < 32 {
                let next = pool.head.replace(self.clone()); pool.count += 1; next
            } else { None };
            (std::mem::replace(&mut fields.next, next), fields.child.take())
        };
        // Foreign View/code retirement must not run under the pool or target
        // data lock. Pool records retain no child/context after recycle.
        drop(retired); Ok(())
    }
}
