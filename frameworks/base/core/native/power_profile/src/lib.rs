// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/PowerProfile.java
//   Copyright (C) 2009 The Android Open Source Project

//! Reached CPU-cluster projection of the shared Framework PowerProfile owner.
//!
//! BatteryStatsService constructs PowerProfile from its Context before BatteryStatsImpl or
//! BatteryExternalStatsWorker. This owner keeps PowerProfile's process-global resource maps and
//! monitor in their Framework location. The rest of PowerProfile.initLocked (power brackets,
//! displays and modem fallback) is not yet wired, so this projection is not a completed
//! replacement for the constructor and must not be used to mark BatteryStats ready.

use crate::native_context_impl::NativeApplicationContext;
use native_system_resources_client::XmlResourceParser;
use once_cell::sync::Lazy;
use std::collections::BTreeMap;
use std::sync::Mutex;

mod ids {
    include!(concat!(env!("OUT_DIR"), "/power_profile_resource_ids.rs"));
}

#[derive(Default)]
struct StaticProfileValues {
    items: BTreeMap<Option<String>, f64>,
    arrays: BTreeMap<Option<String>, Vec<f64>>,
    modem: BTreeMap<i32, f64>,
}

fn static_values() -> &'static Mutex<StaticProfileValues> {
    static VALUES: Lazy<Mutex<StaticProfileValues>> =
        Lazy::new(|| Mutex::new(StaticProfileValues::default()));
    &VALUES
}

/// One PowerProfile instance's CPU cluster keys, built from the shared XML maps under sLock.
/// Its identity is retained by BatteryStatsService; the maps are not copied into BatteryStats.
#[derive(Debug)]
pub struct PowerProfileCpuProjection {
    core_counts: Vec<i32>,
    speed_step_counts: Vec<usize>,
    power_brackets: Vec<Vec<i32>>,
    power_bracket_count: i32,
    display_count: usize,
    battery_capacity_mah: f64,
}

impl PowerProfileCpuProjection {
    /// The original Context.getResources().getXml at PowerProfile(context)'s construction slot.
    /// Other PowerProfile.initLocked effects remain a readiness gate in the Battery caller.
    pub fn read_at_constructor(context: &NativeApplicationContext) -> Result<Self, String> {
        let mut values = static_values()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if values.items.is_empty() && values.arrays.is_empty() {
            read_power_values_from_xml(context, &mut values)?;
        }
        let core_counts =
            if let Some(array) = values.arrays.get(&Some("cpu.clusters.cores".to_owned())) {
                array.iter().map(|cores| java_round(*cores)).collect()
            } else {
                vec![values
                    .items
                    .get(&Some("cpu.clusters.cores".to_owned()))
                    .map_or(1, |cores| java_round(*cores))]
            };
        let speed_step_counts = (0..core_counts.len())
            .map(|cluster| {
                values
                    .arrays
                    .get(&Some(format!("cpu.core_speeds.cluster{cluster}")))
                    .map_or(1, Vec::len)
            })
            .collect::<Vec<_>>();
        let (power_brackets, power_bracket_count) =
            init_cpu_power_brackets(&values, &speed_step_counts)?;
        let display_count = init_displays(&mut values)?;
        init_modem_fallback(&mut values);
        let battery_capacity_mah = average_power(&values, "battery.capacity", 0);
        Ok(Self {
            core_counts,
            speed_step_counts,
            power_brackets,
            power_bracket_count,
            display_count,
            battery_capacity_mah,
        })
    }

    /// PowerProfile.getNumCpuClusters.
    pub fn cpu_cluster_count(&self) -> usize {
        self.core_counts.len()
    }

    /// PowerProfile.getNumCoresInCpuCluster, including its invalid-index zero fallback.
    pub fn cores_in_cluster(&self, cluster: usize) -> i32 {
        self.core_counts.get(cluster).copied().unwrap_or(0)
    }

    /// PowerProfile.getNumSpeedStepsInCpuCluster, including its missing-array one-step fallback.
    pub fn speed_steps_in_cluster(&self, cluster: usize) -> usize {
        self.speed_step_counts.get(cluster).copied().unwrap_or(0)
    }

    /// PowerProfile.getPowerBracketForCpuCore's invalid-index zero fallback.
    pub fn power_bracket_for_core(&self, cluster: usize, step: usize) -> i32 {
        self.power_brackets
            .get(cluster)
            .and_then(|steps| steps.get(step))
            .copied()
            .unwrap_or(0)
    }

    /// PowerProfile.getCpuPowerBracketCount after initCpuPowerBrackets(3).
    pub fn power_bracket_count(&self) -> i32 {
        self.power_bracket_count
    }

    /// PowerProfile.getCpuPowerBracketDescription uses the instance's brackets but reads the
    /// shared static XML values live, just as the original test reinitialization path does.
    pub fn power_bracket_description(&self, bracket: i32) -> String {
        let values = static_values()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let mut parts = Vec::new();
        for (cluster, steps) in self.power_brackets.iter().enumerate() {
            let frequencies = values
                .arrays
                .get(&Some(format!("cpu.core_speeds.cluster{cluster}")));
            for (step, &value) in steps.iter().enumerate() {
                if value != bracket {
                    continue;
                }
                let mut part = String::new();
                if self.power_brackets.len() > 1 {
                    part.push_str(&format!("{cluster}/"));
                }
                if let Some(frequency) = frequencies.and_then(|array| array.get(step)) {
                    part.push_str(&format!("{}", (*frequency as i32) / 1000));
                }
                part.push_str(&format!(
                    "({:.1})",
                    average_cpu_core_power(&values, cluster, step)
                ));
                parts.push(part);
            }
        }
        parts.join(", ")
    }

    /// PowerProfile.getNumDisplays after initDisplays.
    pub fn display_count(&self) -> usize {
        self.display_count
    }

    /// PowerProfile.getBatteryCapacity; BatteryStatsImpl narrows this to int on first injection.
    pub fn battery_capacity_mah(&self) -> f64 {
        self.battery_capacity_mah
    }
}

fn average_power(values: &StaticProfileValues, key: &str, level: usize) -> f64 {
    average_power_entries(&values.items, &values.arrays, key, level)
}

fn average_power_entries(
    items: &BTreeMap<Option<String>, f64>,
    arrays: &BTreeMap<Option<String>, Vec<f64>>,
    key: &str,
    level: usize,
) -> f64 {
    let key = Some(key.to_owned());
    if let Some(value) = items.get(&key) {
        return *value;
    }
    let Some(array) = arrays.get(&key) else { return 0.0; };
    array
        .get(level)
        .copied()
        .or_else(|| array.last().copied())
        .unwrap_or(0.0)
}

fn init_displays(values: &mut StaticProfileValues) -> Result<usize, String> {
    let groups = [
        "ambient.on.display",
        "screen.on.display",
        "screen.full.display",
    ];
    let mut count = 0usize;
    loop {
        let mut found = false;
        for group in groups {
            let key = Some(format!("{group}{count}"));
            if values.items.contains_key(&key) || values.arrays.contains_key(&key) {
                if values.arrays.get(&key).map_or(false, Vec::is_empty) {
                    return Err(format!(
                        "PowerProfile empty display power array {group}{count}"
                    ));
                }
                found = true;
                break;
            }
        }
        if !found {
            break;
        }
        count += 1;
    }
    let legacy = [
        ("ambient.on", "ambient.on.display0"),
        ("screen.on", "screen.on.display0"),
        ("screen.full", "screen.full.display0"),
    ];
    let mut replaced = false;
    for (old, new) in legacy {
        if let Some(value) = values.items.get(&Some(old.to_owned())).copied() {
            if count == 0 {
                crate::native_log_output::warning(
                    crate::native_log_output::SYSTEM,
                    "PowerProfile",
                    &format!("{old} is deprecated! Use {new} instead."),
                );
                values.items.insert(Some(new.to_owned()), value);
                replaced = true;
            }
        }
    }
    Ok(if replaced { 1 } else { count })
}

fn init_modem_fallback(values: &mut StaticProfileValues) {
    let deprecated = [
        (0, "modem.controller.sleep", 0usize),
        (0x1000_0000, "modem.controller.idle", 0),
        (0x2000_0000, "modem.controller.rx", 0),
        (0x3000_0000, "modem.controller.tx", 0),
        (0x3100_0000, "modem.controller.tx", 1),
        (0x3200_0000, "modem.controller.tx", 2),
        (0x3300_0000, "modem.controller.tx", 3),
        (0x3400_0000, "modem.controller.tx", 4),
    ];
    let items = &values.items;
    let arrays = &values.arrays;
    for (key, old, level) in deprecated {
        if let std::collections::btree_map::Entry::Vacant(entry) = values.modem.entry(key) {
            let power = average_power_entries(items, arrays, old, level);
            entry.insert(power);
        }
    }
}

fn init_cpu_power_brackets(
    values: &StaticProfileValues,
    speed_steps: &[usize],
) -> Result<(Vec<Vec<i32>>, i32), String> {
    let explicit = speed_steps
        .iter()
        .enumerate()
        .map(|(cluster, _)| {
            values
                .arrays
                .get(&Some(format!("cpu.power_brackets.cluster{cluster}")))
        })
        .collect::<Vec<_>>();
    let any = explicit.iter().any(|entry| entry.is_some());
    let all = explicit.iter().all(|entry| entry.is_some());
    if any && !all {
        return Err(
            "Power brackets should be specified for all clusters or no clusters".to_owned(),
        );
    }
    if all {
        let mut count = 0_i32;
        let brackets = explicit
            .into_iter()
            .zip(speed_steps)
            .enumerate()
            .map(|(cluster, (source, &steps))| {
                let source = source.expect("all clusters have bracket arrays");
                if source.len() != steps {
                    return Err(format!(
                        "Wrong number of items in cpu.power_brackets.cluster{cluster}"
                    ));
                }
                Ok(source
                    .iter()
                    .map(|value| {
                        let bracket = java_round(*value);
                        count = count.max(bracket);
                        bracket
                    })
                    .collect::<Vec<_>>())
            })
            .collect::<Result<Vec<_>, String>>()?;
        return Ok((brackets, count.wrapping_add(1)));
    }
    let state_count = speed_steps.iter().sum::<usize>();
    if state_count <= 3 {
        let mut next = 0_i32;
        let brackets = speed_steps
            .iter()
            .map(|&steps| {
                (0..steps)
                    .map(|_| {
                        let value = next;
                        next = next.wrapping_add(1);
                        value
                    })
                    .collect()
            })
            .collect();
        return Ok((brackets, state_count as i32));
    }
    let power = speed_steps
        .iter()
        .enumerate()
        .map(|(cluster, &steps)| {
            (0..steps)
                .map(move |step| average_cpu_core_power(values, cluster, step))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let min_power = power.iter().flatten().copied().fold(f64::MAX, f64::min);
    // Java Double.MIN_VALUE is the smallest positive subnormal, not Rust MIN_POSITIVE.
    let max_power = power
        .iter()
        .flatten()
        .copied()
        .fold(f64::from_bits(1), f64::max);
    let min_log = min_power.ln();
    let log_bracket = (max_power.ln() - min_log) / 3.0;
    let brackets = power
        .into_iter()
        .map(|steps| {
            steps
                .into_iter()
                .map(|value| {
                    let bracket = ((value.ln() - min_log) / log_bracket) as i32;
                    if bracket >= 3 {
                        2
                    } else {
                        bracket
                    }
                })
                .collect()
        })
        .collect();
    Ok((brackets, 3))
}

fn average_cpu_core_power(values: &StaticProfileValues, cluster: usize, step: usize) -> f64 {
    let key = Some(format!("cpu.core_power.cluster{cluster}"));
    if let Some(value) = values.items.get(&key) {
        return *value;
    }
    let Some(array) = values.arrays.get(&key) else { return 0.0; };
    if array.is_empty() {
        return 0.0;
    }
    array
        .get(step)
        .copied()
        .unwrap_or_else(|| array[array.len() - 1])
}

fn java_round(value: f64) -> i32 {
    // Java Math.round(double) returns a long, then PowerProfile narrows it to int.
    let rounded = (value + 0.5).floor() as i64;
    rounded as i32
}

fn read_power_values_from_xml(
    context: &NativeApplicationContext,
    values: &mut StaticProfileValues,
) -> Result<(), String> {
    let mut parser = context.context_xml(ids::POWER_PROFILE)?;
    begin_device(&mut parser)?;
    let mut array_name: Option<Option<String>> = None;
    let mut array = Vec::new();
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        if event.event_type == 1 {
            break;
        }
        if event.event_type != 2 {
            continue;
        }
        let Some(element) = event.name.as_deref() else { continue; };
        if array_name.is_some() && element != "value" {
            values.arrays.insert(
                array_name.take().expect("array marked active"),
                std::mem::take(&mut array),
            );
        }
        match element {
            "array" => {
                array_name = Some(parser.attribute_value(None, "name")?);
            }
            "item" | "value" => {
                let name = if array_name.is_none() {
                    parser.attribute_value(None, "name")?
                } else {
                    None
                };
                let next = parser.next_event().map_err(|error| error.to_string())?;
                if next.event_type == 4 {
                    let power = next
                        .text
                        .as_deref()
                        .unwrap_or_default()
                        .trim()
                        .parse::<f64>()
                        .unwrap_or(0.0);
                    if element == "item" {
                        values.items.insert(name, power);
                    } else if array_name.is_some() {
                        array.push(power);
                    }
                }
            }
            "modem" => parse_modem_subtree(&mut parser, event.depth, &mut values.modem)?,
            _ => {}
        }
    }
    if let Some(name) = array_name {
        values.arrays.insert(name, array);
    }
    parser.close();
    let fallback = [
        (
            "bluetooth.controller.idle",
            ids::CONFIG_BLUETOOTH_IDLE_CUR_MA,
        ),
        ("bluetooth.controller.rx", ids::CONFIG_BLUETOOTH_RX_CUR_MA),
        ("bluetooth.controller.tx", ids::CONFIG_BLUETOOTH_TX_CUR_MA),
        (
            "bluetooth.controller.voltage",
            ids::CONFIG_BLUETOOTH_OPERATING_VOLTAGE_MV,
        ),
    ];
    for (name, id) in fallback {
        let key = Some(name.to_owned());
        if values.items.get(&key).map_or(false, |value| *value > 0.0) {
            continue;
        }
        let value = context.context_integer(id)?;
        if value > 0 {
            values.items.insert(key, f64::from(value));
        }
    }
    Ok(())
}

fn begin_device(parser: &mut XmlResourceParser) -> Result<(), String> {
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        match event.event_type {
            1 => return Err("PowerProfile: no device start tag".to_owned()),
            2 if event.name.as_deref() == Some("device") => return Ok(()),
            2 => {
                return Err(format!(
                    "PowerProfile: expected device, got {:?}",
                    event.name
                ))
            }
            _ => {}
        }
    }
}

fn parse_modem_subtree(
    parser: &mut XmlResourceParser,
    depth: i32,
    constants: &mut BTreeMap<i32, f64>,
) -> Result<(), String> {
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        if event.event_type == 1 {
            return Err("PowerProfile: unterminated modem element".to_owned());
        }
        if event.event_type == 3 && event.depth == depth {
            return Ok(());
        }
        if event.event_type != 2 || event.depth <= depth {
            continue;
        }
        match event.name.as_deref() {
            Some("sleep" | "idle") => {
                let key = if event.name.as_deref() == Some("sleep") {
                    0
                } else {
                    0x1000_0000
                };
                read_modem_value(parser, constants, key)?;
            }
            Some("active") => parse_active_modem(parser, event.depth, constants)?,
            Some(name) => {
                crate::native_log_output::error(
                    crate::native_log_output::SYSTEM,
                    "ModemPowerProfile",
                    &format!("Unexpected element parsed: {name}"),
                );
            }
            None => {}
        }
    }
}

fn parse_active_modem(
    parser: &mut XmlResourceParser,
    depth: i32,
    constants: &mut BTreeMap<i32, f64>,
) -> Result<(), String> {
    let rat = parser.attribute_value(None, "rat")?;
    let rat_bits = match rat.as_deref() {
        None | Some("DEFAULT") => 0,
        Some("LTE") => 0x0010_0000,
        Some("NR") => 0x0020_0000,
        Some(value) => {
            crate::native_log_output::error(
                crate::native_log_output::SYSTEM,
                "ModemPowerProfile",
                &format!("Unexpected rat value : {value}"),
            );
            return skip_element(parser, depth);
        }
    };
    let frequency_bits = if rat_bits == 0x0020_0000 {
        match parser.attribute_value(None, "nrFrequency")?.as_deref() {
            None | Some("DEFAULT") => 0,
            Some("LOW") => 0x0001_0000,
            Some("MID") => 0x0002_0000,
            Some("HIGH") => 0x0003_0000,
            Some("MMWAVE") => 0x0004_0000,
            Some(value) => {
                crate::native_log_output::error(
                    crate::native_log_output::SYSTEM,
                    "ModemPowerProfile",
                    &format!("Unexpected nrFrequency value : {value}"),
                );
                return skip_element(parser, depth);
            }
        }
    } else {
        0
    };
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        if event.event_type == 1 {
            return Err("PowerProfile: unterminated active modem element".to_owned());
        }
        if event.event_type == 3 && event.depth == depth {
            return Ok(());
        }
        if event.event_type != 2 || event.depth <= depth {
            continue;
        }
        match event.name.as_deref() {
            Some("receive") => {
                read_modem_value(parser, constants, 0x2000_0000 | rat_bits | frequency_bits)?;
            }
            Some("transmit") => {
                let level = parser
                    .attribute_value(None, "level")?
                    .as_deref()
                    .and_then(|value| value.parse::<i32>().ok())
                    .unwrap_or(-1);
                if !(0..=4).contains(&level) {
                    crate::native_log_output::error(
                        crate::native_log_output::SYSTEM,
                        "ModemPowerProfile",
                        &format!("Unexpected tx level: {level}. Must be between 0 and 4"),
                    );
                    // Java advances the parser to the TEXT event before checking the level.
                    let _ = parser.next_event().map_err(|error| error.to_string())?;
                } else {
                    read_modem_value(
                        parser,
                        constants,
                        0x3000_0000 | (level << 24) | rat_bits | frequency_bits,
                    )?;
                }
            }
            Some(name) => {
                crate::native_log_output::error(
                    crate::native_log_output::SYSTEM,
                    "ModemPowerProfile",
                    &format!("Unexpected element parsed: {name}"),
                );
            }
            None => {}
        }
    }
}

fn read_modem_value(
    parser: &mut XmlResourceParser,
    constants: &mut BTreeMap<i32, f64>,
    key: i32,
) -> Result<(), String> {
    let next = parser.next_event().map_err(|error| error.to_string())?;
    if next.event_type != 4 {
        return Ok(());
    }
    let raw = next.text.as_deref().unwrap_or_default();
    match raw.trim().parse::<f64>() {
        Ok(value) => {
            constants.insert(key, value);
        }
        Err(error) => {
            crate::native_log_output::error(
                crate::native_log_output::SYSTEM,
                "ModemPowerProfile",
                &format!("Failed to set power constant 0x{key:x} to {raw}: {error}"),
            );
        }
    }
    Ok(())
}

fn skip_element(parser: &mut XmlResourceParser, depth: i32) -> Result<(), String> {
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        if event.event_type == 1 {
            return Err("PowerProfile: unterminated XML element".to_owned());
        }
        if event.event_type == 3 && event.depth == depth {
            return Ok(());
        }
    }
}
