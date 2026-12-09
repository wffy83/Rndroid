// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original pending ArrayList and reusable field array. Return retired
//! values to the caller so their owner/code is never released under storage locks.
use std::collections::TryReserveError;

pub(super) struct Targets<T> {
    pub(super) pending: Vec<Option<T>>,
    temp: Vec<Option<T>>,
}

impl<T> Default for Targets<T> {
    fn default() -> Self { Self { pending: Vec::new(), temp: Vec::new() } }
}

impl<T> Targets<T> {
    // ArrayList.remove(Object) removes only the first matching stock View.
    pub(super) fn remove_first(&mut self, matches: impl Fn(&T) -> bool) -> Option<T> {
        let index = self.pending.iter().position(|value| value.as_ref().map_or(false, &matches))?;
        self.pending.remove(index)
    }

    pub(super) fn begin(&mut self) -> Result<(usize, Vec<Option<T>>, Option<T>), TryReserveError> {
        let count = self.pending.len();
        // Original run skips toArray/clear entirely for an empty pending list.
        if count == 0 { return Ok((0, Vec::new(), None)); }
        if count > self.temp.len() {
            self.temp.try_reserve_exact(count - self.temp.len())?;
            self.temp.resize_with(count, || None);
        }
        let mut retired = std::mem::take(&mut self.pending);
        for (index, target) in retired.iter_mut().enumerate() {
            std::mem::swap(target, &mut self.temp[index]);
        }
        // ArrayList.toArray nulls only the first slot after the copied prefix.
        // A later suffix left by a thrown callback remains in the actual field.
        let tail = if count < self.temp.len() { self.temp[count].take() } else { None };
        Ok((count, retired, tail))
    }

    pub(super) fn current(&self, index: usize) -> Option<&T> {
        self.temp.get(index).and_then(Option::as_ref)
    }

    pub(super) fn clear_current(&mut self, index: usize) -> Option<T> {
        self.temp[index].take()
    }

    pub(super) fn reuse_storage(&mut self, retired: &mut Vec<Option<T>>) {
        debug_assert!(retired.is_empty());
        if self.pending.is_empty() && self.pending.capacity() < retired.capacity() {
            std::mem::swap(&mut self.pending, retired);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Targets;
    use std::sync::Arc;

    #[test]
    fn cancellation_removes_first_duplicate_but_not_running_array() {
        let mut targets = Targets::default();
        let view = Arc::new(());
        let weak = Arc::downgrade(&view);
        targets.pending.extend([Some(view.clone()), Some(view)]);
        drop(targets.remove_first(|_| true));
        assert_eq!(targets.pending.len(), 1);
        let (count, mut retired, tail) = targets.begin().unwrap();
        assert_eq!(count, 1);
        retired.clear(); drop(tail);
        targets.reuse_storage(&mut retired);
        assert!(targets.remove_first(|_| true).is_none());
        assert!(weak.upgrade().is_some());
        let selected = targets.current(0).unwrap().clone();
        drop(targets.clear_current(0));
        assert!(weak.upgrade().is_some());
        drop(selected);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn failure_keeps_unvisited_suffix_until_actual_overwrite_or_owner_drop() {
        let views = [Arc::new(0), Arc::new(1), Arc::new(2), Arc::new(3)];
        let weak: Vec<_> = views.iter().map(Arc::downgrade).collect();
        let mut targets = Targets::default();
        targets.pending.extend(views.into_iter().map(Some));
        drop(targets.begin().unwrap());
        drop(targets.clear_current(0));
        assert!(weak[0].upgrade().is_none());
        // The failing receiver is retained by the original CF guard; no later
        // slot is cleared as a side effect of that failed virtual call.
        let failed = targets.current(1).unwrap().clone();
        assert_eq!(targets.begin().unwrap().0, 0);
        assert!(weak[1..].iter().all(|value| value.upgrade().is_some()));
        targets.pending.push(Some(Arc::new(4)));
        let (count, retired, tail) = targets.begin().unwrap();
        assert_eq!(count, 1);
        drop(retired); drop(tail);
        assert!(targets.current(1).is_none());
        assert_eq!(**targets.current(2).unwrap(), 2);
        assert_eq!(**targets.current(3).unwrap(), 3);
        drop(targets);
        assert!(weak[2..].iter().all(|value| value.upgrade().is_none()));
        assert!(weak[1].upgrade().is_some());
        drop(failed);
        assert!(weak[1].upgrade().is_none());
    }

    #[test]
    fn reentry_changes_current_slot_but_keeps_selected_receiver_until_return() {
        let old = Arc::new(1);
        let old_weak = Arc::downgrade(&old);
        let new = Arc::new(2);
        let new_weak = Arc::downgrade(&new);
        let mut targets = Targets::default();
        targets.pending.push(Some(old));
        drop(targets.begin().unwrap());
        let selected = targets.current(0).unwrap().clone();
        targets.pending.push(Some(new));
        drop(targets.begin().unwrap());
        assert_eq!(**targets.current(0).unwrap(), 2);
        assert!(old_weak.upgrade().is_some());
        drop(targets.clear_current(0));
        assert!(new_weak.upgrade().is_none());
        drop(selected);
        assert!(old_weak.upgrade().is_none());
    }
}
