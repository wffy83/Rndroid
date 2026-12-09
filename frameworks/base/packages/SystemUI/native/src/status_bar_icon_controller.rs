// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! StatusBarIconControllerImpl's legacy icon slots and actual CommandQueue callbacks.

use crate::command_queue::{CommandCallback, CommandQueue};
use crate::configuration_controller::{ConfigurationControllerImpl, ConfigurationListener};
use crate::dump_manager::{DumpManager, Dumpable};
use crate::status_bar_icon_list::{IconHolder, StatusBarIconList};
use crate::tuner_service::TunableRegistration;
use native_handler_runtime::CallbackFailure;
use native_status_bar_icon_sdk::StatusBarIcon;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

const PRIMARY: i32 = 0;
const EXTERNAL_SLOT_SUFFIX: &str = "__external";

/// A legacy StatusBarIconHolder retains the same descriptor received by the
/// CommandQueue callback. The IconManager's view decides when to call clone().
pub struct LegacyIconHolder {
    icon: StatusBarIcon,
    tag: i32,
}

impl LegacyIconHolder {
    pub fn icon(&self) -> &StatusBarIcon { &self.icon }
}

impl IconHolder for LegacyIconHolder {
    fn tag(&self) -> i32 { self.tag }

    fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.icon.description()
    }
}

/// Original IconManager operations over its own status-icon ViewGroup.
/// Indexes come solely from StatusBarIconList, including hidden child views.
pub trait IconManager: Send + Sync {
    fn set_controller(&self, controller: &Arc<StatusBarIconControllerImpl>);
    fn group_identity(&self) -> usize;
    fn on_icon_added(&self, index: i32, slot: Option<&[u16]>, blocked: bool,
        holder: &LegacyIconHolder) -> Result<(), CallbackFailure>;
    fn on_set_icon_holder(&self, index: i32, holder: &LegacyIconHolder)
        -> Result<(), CallbackFailure>;
    fn on_remove_icon(&self, index: i32) -> Result<(), CallbackFailure>;
    fn destroy(&self) -> Result<(), CallbackFailure>;
}

pub struct StatusBarIconControllerImpl {
    slots: StatusBarIconList<LegacyIconHolder>,
    groups: Mutex<Vec<Arc<dyn IconManager>>>,
    hide_list: Mutex<BTreeSet<Vec<u16>>>,
    // Original live TunerService subscription. It refers back to this same controller weakly.
    tuning: Mutex<Option<TunableRegistration>>,
    // ConfigurationController's immediate density callback may run before the
    // provider returns. This inward edge also avoids a controller/group cycle.
    self_weak: std::sync::Weak<Self>,
}

impl StatusBarIconControllerImpl {
    pub(crate) fn new(slots: Vec<Option<Vec<u16>>>, queue: &CommandQueue,
        configuration: &ConfigurationControllerImpl, dump: &DumpManager,
        bind_tuning: impl FnOnce(&Arc<Self>) -> Result<TunableRegistration, CallbackFailure>)
        -> Result<Arc<Self>, CallbackFailure> {
        let controller = Self::construct(slots);
        configuration.add_callback(controller.clone())?;
        queue.add_callback(controller.clone())?;
        let tuning = bind_tuning(&controller)?;
        *lock(&controller.tuning) = Some(tuning);
        dump.register_dumpable("StatusBarIconControllerImpl", controller.clone())?;
        Ok(controller)
    }

    fn construct(slots: Vec<Option<Vec<u16>>>) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            slots: StatusBarIconList::new(slots), groups: Mutex::new(Vec::new()),
            hide_list: Mutex::new(BTreeSet::new()), tuning: Mutex::new(None), self_weak: weak.clone(),
        })
    }

    pub fn add_icon_group(self: &Arc<Self>, group: Arc<dyn IconManager>) -> Result<(), CallbackFailure> {
        for current in self.groups() {
            if current.group_identity() == group.group_identity() {
                let tag: Vec<u16> = "StatusBarIconController".encode_utf16().collect();
                let message: Vec<u16> = "Adding new IconManager for the same ViewGroup. This could cause unexpected results."
                    .encode_utf16().collect();
                native_log_output::error_nullable(native_log_output::MAIN, Some(&tag), Some(&message))?;
            }
        }
        group.set_controller(self);
        lock(&self.groups).push(group.clone());
        let mut index = 0;
        while index < self.slots.slots().len() {
            let slot = self.slots.slots().get(index)?;
            let blocked = self.is_hidden(slot.name());
            for holder in slot.holder_list_in_view_order() {
                let view_index = self.slots.view_index(slot.name(), holder.tag())?;
                group.on_icon_added(view_index, slot.name(), blocked, &holder)?;
            }
            index += 1;
        }
        Ok(())
    }

    pub fn remove_icon_group(&self, group: &Arc<dyn IconManager>) -> Result<(), CallbackFailure> {
        group.destroy()?;
        let retired = {
            let mut groups = lock(&self.groups);
            groups.iter().position(|current| Arc::ptr_eq(current, group))
                .map(|index| groups.remove(index))
        };
        drop(retired);
        Ok(())
    }

    pub fn set_icon_hide_list(&self, hidden: BTreeSet<Vec<u16>>) -> Result<(), CallbackFailure> {
        *lock(&self.hide_list) = hidden;
        let slots = self.slots.slots();
        let mut saved = Vec::with_capacity(slots.len());
        for index in (0..slots.len()).rev() {
            let slot = slots.get(index)?;
            saved.push((slot.clone(), slot.holder_list()));
            self.remove_slot_icons(slot.name())?;
        }
        for (slot, holders) in saved.into_iter().rev() {
            for holder in holders { self.set_icon_holder(slot.name(), holder)?; }
        }
        Ok(())
    }

    fn groups(&self) -> Vec<Arc<dyn IconManager>> { lock(&self.groups).clone() }

    fn is_hidden(&self, name: Option<&[u16]>) -> bool {
        name.is_some_and(|name| lock(&self.hide_list).contains(name))
    }

    fn set_icon_holder(&self, name: Option<&[u16]>, holder: Arc<LegacyIconHolder>)
        -> Result<(), CallbackFailure> {
        let new = self.slots.icon_holder(name, holder.tag())?.is_none();
        self.slots.set_icon(name, holder.clone())?;
        let index = self.slots.view_index(name, holder.tag())?;
        if new {
            let blocked = self.is_hidden(name);
            for group in self.groups() { group.on_icon_added(index, name, blocked, &holder)?; }
        } else {
            for group in self.groups() { group.on_set_icon_holder(index, &holder)?; }
        }
        Ok(())
    }

    fn remove_slot_icons(&self, name: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let slot = self.slots.slot(name)?;
        for holder in slot.holder_list_in_view_order() {
            let index = self.slots.view_index(name, holder.tag())?;
            slot.remove_for_tag(holder.tag())?;
            for group in self.groups() { group.on_remove_icon(index)?; }
        }
        Ok(())
    }
}

impl Dumpable for StatusBarIconControllerImpl {}

impl ConfigurationListener for StatusBarIconControllerImpl {
    fn on_density_or_font_scale_changed(&self) -> Result<(), CallbackFailure> {
        let owner = self.self_weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let count = lock(&self.groups).len();
        for index in (0..count).rev() {
            let group = lock(&self.groups).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            owner.remove_icon_group(&group)?;
            owner.add_icon_group(group)?;
        }
        Ok(())
    }
}

impl CommandCallback for StatusBarIconControllerImpl {
    fn set_icon(&self, slot: Option<&[u16]>, icon: Option<&StatusBarIcon>) -> Result<(), CallbackFailure> {
        let name = external_slot(slot)?;
        match icon {
            Some(icon) => self.set_icon_holder(Some(&name), Arc::new(LegacyIconHolder {
                icon: icon.clone(), tag: PRIMARY,
            })),
            None => self.remove_slot_icons(Some(&name)),
        }
    }

    fn remove_icon(&self, slot: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.remove_slot_icons(Some(&external_slot(slot)?))
    }
}

fn external_slot(name: Option<&[u16]>) -> Result<Vec<u16>, CallbackFailure> {
    let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let suffix: Vec<u16> = EXTERNAL_SLOT_SUFFIX.encode_utf16().collect();
    let mut external = name.to_vec();
    if !name.ends_with(&suffix) { external.extend_from_slice(&suffix); }
    Ok(external)
}

fn lock<T>(field: &Mutex<T>) -> MutexGuard<'_, T> {
    field.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_icon_sdk::Icon;
    use native_user_handle_sdk::UserHandle;

    type Child = (String, bool, i32);

    #[derive(Default)]
    struct Group(Mutex<Vec<Child>>);

    impl IconManager for Group {
        fn set_controller(&self, _controller: &Arc<StatusBarIconControllerImpl>) {}
        fn group_identity(&self) -> usize { self as *const Self as usize }
        fn on_icon_added(&self, index: i32, slot: Option<&[u16]>, blocked: bool,
            holder: &LegacyIconHolder) -> Result<(), CallbackFailure> {
            let name = String::from_utf16(slot.unwrap()).unwrap();
            lock(&self.0).insert(index as usize, (name, blocked, holder.icon().fields()?.number));
            Ok(())
        }
        fn on_set_icon_holder(&self, index: i32, holder: &LegacyIconHolder)
            -> Result<(), CallbackFailure> {
            lock(&self.0)[index as usize].2 = holder.icon().fields()?.number;
            Ok(())
        }
        fn on_remove_icon(&self, index: i32) -> Result<(), CallbackFailure> {
            lock(&self.0).remove(index as usize);
            Ok(())
        }
        fn destroy(&self) -> Result<(), CallbackFailure> {
            lock(&self.0).clear();
            Ok(())
        }
    }

    fn icon(number: i32) -> StatusBarIcon {
        let package = text("android");
        let resource = Icon::create_resource_package(Some(&package), 0x01080000).unwrap();
        StatusBarIcon::new(Some(&UserHandle::of(0).unwrap()), Some(&package), Some(&resource),
            0, number, None).unwrap()
    }

    fn text(value: &str) -> Vec<u16> { value.encode_utf16().collect() }

    #[test]
    fn command_queue_external_icon_keeps_its_slot_during_update_and_removal() {
        let controller = StatusBarIconControllerImpl::construct(vec![Some(text("wifi"))]);
        let wifi = text("wifi");
        let external = text("wifi__external");
        controller.set_icon_holder(Some(&wifi), Arc::new(LegacyIconHolder {
            icon: icon(1), tag: PRIMARY,
        })).unwrap();
        controller.set_icon(Some(&wifi), Some(&icon(2))).unwrap();
        let group = Arc::new(Group::default());
        controller.add_icon_group(group.clone()).unwrap();
        assert_eq!(*lock(&group.0), [("wifi__external".into(), false, 2), ("wifi".into(), false, 1)]);

        controller.set_icon(Some(&external), Some(&icon(3))).unwrap();
        controller.set_icon_hide_list(BTreeSet::from([external])).unwrap();
        assert_eq!(*lock(&group.0), [("wifi__external".into(), true, 3), ("wifi".into(), false, 1)]);
        controller.on_density_or_font_scale_changed().unwrap();
        assert_eq!(*lock(&group.0), [("wifi__external".into(), true, 3), ("wifi".into(), false, 1)]);

        controller.remove_icon(Some(&wifi)).unwrap();
        assert_eq!(*lock(&group.0), [("wifi".into(), false, 1)]);
    }
}
