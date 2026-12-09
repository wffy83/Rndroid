// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResolveIntentHelper's direct activity selection, shared by Package's current consumers.
//! Preferred selection, its restrictions writes and ResolverActivity launch remain unfinished.

use native_framework::native_intent::{ComponentName, IntentQuery};
use crate::native_package_state::component_resolver::ResolvedComponent;
use crate::native_package_state::user_state::{
    PackageUserStateRegistry, PreferredActivityMutation, PreferredActivityRecord,
};

const MATCH_CATEGORY_MASK: i32 = 0x0fff_0000;
const INSTALL_REASON_DEVICE_SETUP: i32 = 3;

/// Identity projection of PMS mCustomResolverComponentName/mResolveActivity. This is not
/// generated from declared activities: InstallPackageHelper updates it at package commit.
#[derive(Clone, Debug)]
pub(crate) struct ResolverIdentity {
    custom: Option<ComponentName>,
    selected: Option<ComponentName>,
    replaced: bool,
}

impl ResolverIdentity {
    pub(crate) fn new(config: &str) -> Self {
        Self {
            custom: ComponentName::unflatten(config),
            selected: None,
            replaced: false,
        }
    }

    pub(crate) fn record_package(&mut self, package: &str) {
        // commitPackageSettings invokes custom setup before setPlatformPackage, including
        // when the custom component itself belongs to android. Replacement is sticky.
        if let Some(custom) = &self.custom {
            if custom.package_name() == package {
                self.selected = Some(custom.clone());
                self.replaced = true;
            }
        }
        if package == "android" && !self.replaced {
            self.selected = Some(ComponentName::new(
                package,
                "com.android.internal.app.ResolverActivity",
            ));
        }
    }

    pub(crate) fn is_component(&self, package: &str, class: &str) -> Result<bool, String> {
        let selected = self.selected.as_ref().ok_or_else(|| {
            "PMS resolver identity has not been initialized by package commit".to_owned()
        })?;
        Ok(selected.package_name() == package && selected.class_name() == class)
    }

    pub(crate) fn component(&self) -> Option<&ComponentName> { self.selected.as_ref() }
}

/// The Package-owned result of ResolveIntentHelper.chooseBestActivity. Mutations are applied
/// under PMS mLock by the caller before returning the snapped selection to ATMS.
pub(crate) enum BestActivity {
    Candidate(ResolvedComponent),
    Resolver,
    UpdatePreferred {
        candidate: ResolvedComponent,
        record: PreferredActivityRecord,
        mutation: PreferredActivityMutation,
    },
    DropPreferred {
        record: PreferredActivityRecord,
    },
}

/// Original chooser after ComponentResolver ordering, only entered when the first two rows tie
/// on priority, preferredOrder (zero for this parser), and isDefault. A direct winner never
/// reads Settings.Global.DEVICE_PROVISIONED or the preferred resolver.
pub(crate) fn needs_preferred_activity(components: &[ResolvedComponent]) -> bool {
    components.len() > 1 && components[0].priority == components[1].priority
        && components[0].is_default == components[1].is_default
}

pub(crate) fn choose_best_activity(
    components: &[ResolvedComponent],
    intent: &IntentQuery,
    user: &PackageUserStateRegistry,
    default_only: bool,
    device_provisioned: bool,
    setup_wizard_package: Option<&str>,
    query_may_be_filtered: bool,
) -> BestActivity {
    if !needs_preferred_activity(components) {
        return components.first().cloned().map_or(BestActivity::Resolver,
            BestActivity::Candidate);
    }
    find_preferred_activity(components,intent,user,default_only,device_provisioned,setup_wizard_package,query_may_be_filtered)
}

/// Computer.getHomeActivities calls findPreferredActivityInternal even for a
/// singleton query, unlike ResolveIntentHelper's preceding direct-winner test.
/// The SAME original persistent/preferred record engine below serves both.
pub(crate) fn find_preferred_activity(
    components:&[ResolvedComponent],intent:&IntentQuery,user:&PackageUserStateRegistry,
    default_only:bool,device_provisioned:bool,setup_wizard_package:Option<&str>,query_may_be_filtered:bool,
) -> BestActivity {
    for component in user.persistent_preferred_activity_components(intent, default_only) {
        if let Some(chosen) = components.iter().find(|candidate|
            candidate.package_name == component.package_name()
                && candidate.class_name == component.class_name()) {
            return BestActivity::Candidate(chosen.clone());
        }
    }
    let best_match = components.iter().map(|candidate| candidate.match_value)
        .max().unwrap_or(0) & MATCH_CATEGORY_MASK;
    let is_home_intent = intent.action.as_deref() == Some("android.intent.action.MAIN")
        && intent.categories.contains("android.intent.category.HOME")
        && intent.categories.contains("android.intent.category.DEFAULT");
    let exclude_setup_wizard = is_home_intent && !device_provisioned;
    let allow_set_mutation = !exclude_setup_wizard && !query_may_be_filtered;
    for record in user.preferred_activity_records(intent, default_only) {
        if record.match_category != best_match || !record.always { continue; }
        let Some(chosen) = components.iter().find(|candidate|
            candidate.package_name == record.component.package_name()
                && candidate.class_name == record.component.class_name()) else { continue; };
        let considered: Vec<_> = components.iter().filter(|candidate| {
            !(exclude_setup_wizard && setup_wizard_package == Some(candidate.package_name.as_str()))
                && user.preferred_install_reason(&candidate.package_name)
                    != INSTALL_REASON_DEVICE_SETUP
        }).collect();
        let contains = |candidate: &ResolvedComponent| record.set.iter().any(|entry|
            entry.package_name() == candidate.package_name
                && entry.class_name() == candidate.class_name);
        let matched_count = considered.iter().filter(|candidate| contains(candidate)).count();
        if matched_count == considered.len() && matched_count == record.set.len() {
            return BestActivity::Candidate(chosen.clone());
        }
        // PreferredComponent.isSuperset excludes only SetupWizard's transient HOME row. Its
        // INSTALL_REASON_DEVICE_SETUP exclusion belongs to sameSet, not this second test.
        let superset_candidates: Vec<_> = components.iter().filter(|candidate|
            !(exclude_setup_wizard && setup_wizard_package
                == Some(candidate.package_name.as_str()))).collect();
        let is_superset = (exclude_setup_wizard || record.set.len() >= components.len())
            && superset_candidates.iter().all(|candidate| contains(candidate));
        if is_superset {
            if !allow_set_mutation { return BestActivity::Candidate(chosen.clone()); }
            let retained = record.set.iter().filter(|entry| components.iter().any(|candidate|
                candidate.package_name == entry.package_name()
                    && candidate.class_name == entry.class_name())).cloned().collect();
            return BestActivity::UpdatePreferred { candidate: chosen.clone(), record,
                mutation: PreferredActivityMutation::RefreshSet(retained) };
        }
        if allow_set_mutation {
            return BestActivity::DropPreferred { record };
        }
        return BestActivity::Resolver;
    }
    BestActivity::Resolver
}

pub(crate) fn choose_direct_activity<'a>(
    components: &'a [ResolvedComponent],
    label: &str,
) -> Result<Option<&'a ResolvedComponent>, String> {
    let Some(first) = components.first() else { return Ok(None); };
    // preferredOrder is zero in ComponentResolver's current original registration path.
    if components.get(1).map_or(false, |second| {
        first.priority == second.priority && first.is_default == second.is_default
    }) {
        return Err(format!("Package {label} legacy resolution is ambiguous; PreferredActivity/ResolverActivity authority is not attached"));
    }
    Ok(Some(first))
}
