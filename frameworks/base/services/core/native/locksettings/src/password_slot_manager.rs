// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner of the Weaver slots shared between the host OS and live GSIs.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::Path;

const DIRECTORY: &str = "/metadata/password_slots";

pub(in crate::locksettings_storage) struct PasswordSlotManager {
    // Loaded only after a Weaver provider has supplied its configuration.
    slot_map: Option<BTreeMap<i32, String>>,
}

impl PasswordSlotManager {
    pub(in crate::locksettings_storage) fn new() -> Self { Self { slot_map: None } }

    fn image() -> Result<String, native_framework::native_system_properties::Error> {
        let gsi = native_framework::native_system_properties::get_int("ro.gsid.image_running", 0)?;
        Ok(if gsi > 0 { format!("gsi{gsi}") } else { "host".to_owned() })
    }

    fn load() -> io::Result<BTreeMap<i32, String>> {
        let data = match std::fs::read_to_string(Path::new(DIRECTORY).join("slot_map")) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(error) => return Err(error),
        };
        // AOSP Properties.store emits decimal keys, ASCII host/gsi values and comments.
        // A corrupt ownership map must never make an occupied hardware slot look free.
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid Weaver slot map");
        let mut slots = BTreeMap::new();
        for line in data.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['#', '!']) { continue; }
            let (slot, owner) = line.split_once('=').ok_or_else(invalid)?;
            let slot = slot.trim().parse::<i32>().map_err(|_| invalid())?;
            let owner = owner.trim();
            if slot < 0 || !valid_owner(owner) || slots.insert(slot, owner.to_owned()).is_some() {
                return Err(invalid());
            }
        }
        Ok(slots)
    }

    fn save(slots: &BTreeMap<i32, String>) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_atomic_file::AtomicFile;
        use native_framework::native_handler_runtime::CallbackFailure;
        let directory = Path::new(DIRECTORY);
        match std::fs::metadata(directory) {
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let path = directory.join("slot_map");
        let mut contents = Vec::new();
        for (slot, owner) in slots {
            writeln!(contents, "{slot}={owner}").map_err(CallbackFailure::new)?;
        }
        let mut file = AtomicFile::from_native_path(&path).map_err(CallbackFailure::new)?;
        let mut output = file.start_write(0).map_err(CallbackFailure::new)?;
        if let Err(error) = output.write_all(&contents).and_then(|()| output.sync_all()) {
            file.fail_write(Some(&output)).map_err(CallbackFailure::new)?;
            return Err(CallbackFailure::new(error));
        }
        file.finish_write(Some(&output)).map_err(CallbackFailure::new)?;
        if std::fs::read(path).map_err(CallbackFailure::new)? != contents {
            return Err(CallbackFailure::new(io::Error::other("Weaver slot map did not commit")));
        }
        std::fs::File::open(directory).and_then(|file| file.sync_all()).map_err(CallbackFailure::new)
    }

    pub(super) fn reserve(&mut self, active: &BTreeSet<i32>, frp: Option<i32>, capacity: i32)
        -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let image = Self::image().map_err(CallbackFailure::new)?;
        let mut slots = match &self.slot_map {
            Some(slots) => slots.clone(),
            None => {
                let mut slots = Self::load().map_err(CallbackFailure::new)?;
                slots.retain(|_, owner| owner != &image);
                for slot in active {
                    if slots.insert(*slot, image.clone()).is_some() {
                        return Err(CallbackFailure::new(io::Error::other("Weaver slot has conflicting OS owners")));
                    }
                }
                slots
            }
        };
        let slot = (0..capacity)
            .find(|slot| Some(*slot) != frp && !active.contains(slot) && !slots.contains_key(slot))
            .ok_or_else(|| CallbackFailure::new(io::Error::other("Run out of Weaver slots")))?;
        slots.insert(slot, image);
        Self::save(&slots)?;
        self.slot_map = Some(slots);
        Ok(slot)
    }

    pub(super) fn release(&mut self, slot: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::CallbackFailure;
        let mut slots = self.slot_map.clone()
            .ok_or_else(|| CallbackFailure::new(io::Error::other("Weaver slot map was not loaded")))?;
        let image = Self::image().map_err(CallbackFailure::new)?;
        if slots.get(&slot) != Some(&image) {
            return Err(CallbackFailure::new(io::Error::other("Cannot release a Weaver slot owned by another OS")));
        }
        slots.remove(&slot);
        Self::save(&slots)?;
        self.slot_map = Some(slots);
        Ok(())
    }
}

fn valid_owner(owner: &str) -> bool {
    owner == "host" || owner.strip_prefix("gsi")
        .and_then(|index| index.parse::<i32>().ok()).is_some_and(|index| index > 0)
}
