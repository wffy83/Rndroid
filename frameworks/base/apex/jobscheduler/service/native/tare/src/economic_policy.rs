// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-only policy state. setup(properties), modifiers' registrations and pricing
//! callbacks remain separate required paths; constructor defaults are not live configuration.
use crate::native_tare_service::{InternalResourceService, Result};
use native_framework::native_context_impl::NativeContextPowerManager;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

pub(crate) const POLICY_ALARM: i32 = 1 << 28;
pub(crate) const POLICY_JOB: i32 = 2 << 28;
const TYPE_ACTION: i32 = 1 << 30;
const TYPE_REWARD: i32 = i32::MIN;
const ARC: i64 = 1_000_000_000;
debug_flag!(charging_debug, b"TARE-ChargingModifier\0", crate::native_tare_service::service::debug_enabled());
debug_flag!(device_idle_debug, b"TARE-DeviceIdleModifier\0", crate::native_tare_service::service::debug_enabled());
debug_flag!(power_save_debug, b"TARE-PowerSaveModeModifier\0", crate::native_tare_service::service::debug_enabled());

#[derive(Clone, Copy)]
pub(crate) struct Action { pub id: i32, pub ctp: i64, pub price: i64, pub respects_stock: bool }
pub(crate) struct Reward { pub id: i32, pub instant: i64, pub ongoing: i64, pub maximum: i64 }
pub(crate) struct Policy {
    pub actions: BTreeMap<i32, Action>,
    pub rewards: BTreeMap<i32, Reward>,
    pub min_other: i64,
    pub min_headless: i64,
    pub min_exempt: i64,
    pub min_incremental_updater: i64,
    pub max_balance: i64,
    pub min_consumption: i64,
    pub initial_consumption: i64,
    pub max_consumption: i64,
}
enum Modifier {
    Charging { irs: Arc<InternalResourceService>, is_setup: bool, charging: bool },
    DeviceIdle { irs: Arc<InternalResourceService>, power: Option<NativeContextPowerManager>,
        is_setup: bool, idle: bool, light_idle: bool },
    PowerSave { irs: Arc<InternalResourceService>, power: Option<NativeContextPowerManager>,
        is_setup: bool, enabled: bool },
    ProcessState { irs: Arc<InternalResourceService>, lock: native_monitor_client::Monitor,
        package_uids: BTreeMap<(i32, String), i32>, uid_buckets: BTreeMap<i32, i32> },
}
// EconomicPolicy owns ONE static array, not one set per policy. Installed entries retain the
// original IRS even if a later constructor throws. No listener is registered by these ctors.
static MODIFIERS: Mutex<[Option<Arc<Modifier>>; 4]> = Mutex::new([None, None, None, None]);
fn init_modifiers(irs: &Arc<InternalResourceService>) -> Result<()> {
    for id in 0..4 {
        if MODIFIERS.lock().expect("EconomicPolicy modifiers")[id].is_some() { continue; }
        match id { 0 => { let _ = charging_debug(); }, 1 => { let _ = device_idle_debug(); },
            2 => { let _ = power_save_debug(); }, _ => {} }
        let modifier = Arc::new(match id {
            0 => Modifier::Charging { irs: irs.clone(), is_setup: false, charging: false },
            1 => Modifier::DeviceIdle { irs: irs.clone(), power: irs.context.power_manager()?,
                is_setup: false, idle: false, light_idle: false },
            // The nested PowerSaveModeTracker constructor performs its own Context lookup.
            // It sees the same cached PowerManager, but the call must not be omitted.
            2 => Modifier::PowerSave { irs: irs.clone(), power: irs.context.power_manager()?,
                is_setup: false, enabled: false },
            3 => Modifier::ProcessState { irs: irs.clone(), lock: native_monitor_client::Monitor::new(),
                package_uids: BTreeMap::new(), uid_buckets: BTreeMap::new() },
            _ => unreachable!(),
        });
        let old = MODIFIERS.lock().expect("EconomicPolicy modifiers")[id].replace(modifier);
        drop(old); // No external release under the short Rust data lock.
    }
    Ok(())
}
impl Policy {
    fn actions(policy: i32, values: &[(i64, i64, bool)]) -> BTreeMap<i32, Action> {
        values.iter().enumerate().map(|(index, &(ctp, price, respects_stock))| {
            let id = TYPE_ACTION | policy | index as i32;
            (id, Action { id, ctp: ctp * ARC, price: price * ARC, respects_stock })
        }).collect()
    }
    fn rewards(values: &[(i32, i64, i64, i64)]) -> BTreeMap<i32, Reward> {
        values.iter().map(|&(id, instant, ongoing, maximum)| (id,
            Reward { id, instant: instant * ARC, ongoing, maximum: maximum * ARC })).collect()
    }
    fn alarm(irs: &Arc<InternalResourceService>) -> Result<Self> {
        init_modifiers(irs)?; // EconomicPolicy super(), before loadConstants("", null).
        Ok(Self {
            min_other: 160 * ARC, min_headless: 256 * ARC, min_exempt: 500 * ARC,
            min_incremental_updater: 0, max_balance: 960 * ARC,
            min_consumption: 1440 * ARC, initial_consumption: 2880 * ARC,
            max_consumption: 15000 * ARC,
            actions: Self::actions(POLICY_ALARM, &[
                (3, 5, false), (3, 4, false), (3, 4, false), (3, 3, false),
                // Original exact-nonwakeup-AWI branch deliberately uses the INEXACT
                // default price (2), not the similarly named exact constant (3).
                (1, 2, false), (1, 2, false), (1, 2, true), (1, 1, true), (5, 10, false)]),
            rewards: Self::rewards(&[(TYPE_REWARD, 3, 0, 60),
                (TYPE_REWARD | 1, 5, 0, 500), (TYPE_REWARD | 2, 0, 10_000_000, 500),
                (TYPE_REWARD | 3, 10, 0, 500), (TYPE_REWARD | 4, 10, 0, 500)]),
        })
    }
    fn job(irs: &Arc<InternalResourceService>) -> Result<Self> {
        init_modifiers(irs)?;
        Ok(Self {
            min_other: 2000 * ARC, min_headless: 7500 * ARC, min_exempt: 15000 * ARC,
            min_incremental_updater: 408 * ARC / 14, max_balance: 60000 * ARC,
            min_consumption: 17000 * ARC, initial_consumption: 29000 * ARC,
            max_consumption: 250000 * ARC,
            actions: Self::actions(POLICY_JOB, &[(3, 10, true), (2, 5, true),
                (3, 8, true), (2, 4, true), (3, 6, true), (2, 3, true),
                (3, 4, true), (2, 2, true), (3, 2, true), (2, 1, true), (30, 60, true)]),
            rewards: Self::rewards(&[(TYPE_REWARD, 1, 0, 10),
                (TYPE_REWARD | 1, 5, 0, 5000), (TYPE_REWARD | 2, 0, ARC / 2, 15000),
                (TYPE_REWARD | 3, 10, 0, 5000), (TYPE_REWARD | 4, 10, 0, 5000),
                (TYPE_REWARD | POLICY_JOB, 408, 0, 4000)]),
        })
    }
}
pub(crate) struct CompleteEconomicPolicy {
    pub enabled_ids: i32,
    // Named references only: not an invented traversal order for the original ArraySet.
    // Its hash order must be retained for setup/getReward's observable traversal.
    // action() below only uses side-effect-free lookups and commutative wrapping sums.
    pub alarm: Option<Policy>,
    pub job: Option<Policy>,
    pub actions: BTreeMap<i32, Option<Action>>,
    pub rewards: BTreeMap<i32, Reward>,
    pub cost_modifiers: Vec<i32>,
    pub initial_consumption: i64,
    pub min_consumption: i64,
    pub max_consumption: i64,
}
impl CompleteEconomicPolicy {
    pub fn action(&mut self, id: i32) -> Option<Action> {
        if let Some(action) = self.actions.get(&id) { return *action; }
        // These leaf getters are side-effect-free map lookups; wrapping sums commute.
        // This does not impose an order on the policy ArraySet's setup/callback consumers.
        let mut result: Option<Action> = None;
        for policy in [&self.alarm, &self.job].into_iter().flatten() {
            if let Some(action) = policy.actions.get(&id) {
                let total = result.get_or_insert(Action { id, ctp: 0, price: 0,
                    respects_stock: true }); // Original three-argument Action constructor.
                total.ctp = total.ctp.wrapping_add(action.ctp);
                total.price = total.price.wrapping_add(action.price);
            }
        }
        self.actions.insert(id, result); // The original cache retains null results too.
        result
    }
    pub fn new(irs: &Arc<InternalResourceService>) -> Result<Self> {
        // Complete's super() sees its overridden getCostModifiers() return EmptyArray.
        // Both original default-enable values are true when Properties is null; no live
        // DeviceConfig read, setup, modifier registration or updateLimits occurs here.
        let mut result = Self { enabled_ids: 0, alarm: None, job: None,
            actions: BTreeMap::new(), rewards: BTreeMap::new(), cost_modifiers: Vec::new(),
            initial_consumption: 0, min_consumption: 0, max_consumption: 0 };
        result.enabled_ids |= POLICY_ALARM;
        result.alarm = Some(Policy::alarm(irs)?);
        result.enabled_ids |= POLICY_JOB;
        result.job = Some(Policy::job(irs)?);
        Ok(result)
    }
}
