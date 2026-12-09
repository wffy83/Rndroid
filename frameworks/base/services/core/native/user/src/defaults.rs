// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `DefaultCrossProfileIntentFiltersUtils` values owned by User type configuration.

use super::types::{CrossProfileDirection, DefaultCrossProfileIntentFilter, IntentFilter};

const SKIP_CURRENT_PROFILE: u32 = 0x0000_0002;
const ONLY_IF_NO_MATCH_FOUND: u32 = 0x0000_0004;
const CLONE_FILTER_FLAGS: u32 = 0x0000_0018;

struct FilterBuilder {
    direction: CrossProfileDirection,
    flags: u32,
    lets_personal_data_into_profile: bool,
    actions: Vec<String>,
    categories: Vec<String>,
    data_types: Vec<String>,
    data_schemes: Vec<String>,
}

impl FilterBuilder {
    fn new(
        direction: CrossProfileDirection,
        flags: u32,
        lets_personal_data_into_profile: bool,
    ) -> Self {
        Self {
            direction,
            flags,
            lets_personal_data_into_profile,
            actions: Vec::new(),
            categories: Vec::new(),
            data_types: Vec::new(),
            data_schemes: Vec::new(),
        }
    }

    fn actions(mut self, values: &[&str]) -> Self {
        self.actions
            .extend(values.iter().map(|value| (*value).into()));
        self
    }

    fn categories(mut self, values: &[&str]) -> Self {
        self.categories
            .extend(values.iter().map(|value| (*value).into()));
        self
    }

    fn types(mut self, values: &[&str]) -> Self {
        self.data_types
            .extend(values.iter().map(|value| (*value).into()));
        self
    }

    fn schemes(mut self, values: &[&str]) -> Self {
        self.data_schemes
            .extend(values.iter().map(|value| (*value).into()));
        self
    }

    fn build(self) -> DefaultCrossProfileIntentFilter {
        DefaultCrossProfileIntentFilter {
            filter: IntentFilter {
                actions: self.actions.into_iter().collect(),
                categories: self.categories.into_iter().collect(),
                mime_types: self.data_types,
                schemes: self.data_schemes,
                ..IntentFilter::default()
            },
            flags: self.flags,
            direction: self.direction,
            lets_personal_data_into_profile: self.lets_personal_data_into_profile,
        }
    }
}

fn managed(
    direction: CrossProfileDirection,
    flags: u32,
    lets_personal_data_into_profile: bool,
) -> FilterBuilder {
    FilterBuilder::new(direction, flags, lets_personal_data_into_profile)
}

pub(crate) fn managed_profile_intent_filters() -> Vec<DefaultCrossProfileIntentFilter> {
    use CrossProfileDirection::{ToParent, ToProfile};
    let phone_types = [
        "vnd.android.cursor.item/phone",
        "vnd.android.cursor.item/phone_v2",
        "vnd.android.cursor.item/person",
        "vnd.android.cursor.dir/calls",
        "vnd.android.cursor.item/calls",
    ];
    vec![
        managed(ToParent, SKIP_CURRENT_PROFILE, false)
            .actions(&[
                "android.intent.action.CALL_EMERGENCY",
                "android.intent.action.CALL_PRIVILEGED",
            ])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .types(&phone_types)
            .build(),
        managed(ToParent, SKIP_CURRENT_PROFILE, false)
            .actions(&[
                "android.intent.action.CALL_EMERGENCY",
                "android.intent.action.CALL_PRIVILEGED",
            ])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .schemes(&["tel", "sip", "voicemail"])
            .build(),
        managed(ToParent, ONLY_IF_NO_MATCH_FOUND, false)
            .actions(&["android.intent.action.CALL_BUTTON"])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, 0, false)
            .actions(&[
                "android.intent.action.SET_ALARM",
                "android.intent.action.SHOW_ALARMS",
                "android.intent.action.SET_TIMER",
            ])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, ONLY_IF_NO_MATCH_FOUND, true)
            .actions(&[
                "android.media.action.IMAGE_CAPTURE",
                "android.media.action.IMAGE_CAPTURE_SECURE",
                "android.media.action.VIDEO_CAPTURE",
                "android.provider.MediaStore.RECORD_SOUND",
                "android.media.action.STILL_IMAGE_CAMERA",
                "android.media.action.STILL_IMAGE_CAMERA_SECURE",
                "android.media.action.VIDEO_CAMERA",
            ])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, ONLY_IF_NO_MATCH_FOUND, false)
            .actions(&["android.speech.action.RECOGNIZE_SPEECH"])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, 0, true)
            .actions(&["android.intent.action.PICK"])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, 0, true)
            .actions(&["android.intent.action.PICK"])
            .categories(&["android.intent.category.DEFAULT"])
            .types(&["*/*"])
            .build(),
        managed(ToParent, 0, true)
            .actions(&["android.provider.action.PICK_IMAGES"])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, 0, true)
            .actions(&["android.provider.action.PICK_IMAGES"])
            .categories(&["android.intent.category.DEFAULT"])
            .types(&["image/*", "video/*"])
            .build(),
        managed(ToParent, 0, true)
            .actions(&["android.intent.action.OPEN_DOCUMENT"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.OPENABLE",
            ])
            .types(&["*/*"])
            .build(),
        managed(ToParent, 0, true)
            .actions(&["android.intent.action.GET_CONTENT"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.OPENABLE",
            ])
            .types(&["*/*"])
            .build(),
        managed(ToProfile, 0, false)
            .actions(&[
                "android.hardware.usb.action.USB_DEVICE_ATTACHED",
                "android.hardware.usb.action.USB_ACCESSORY_ATTACHED",
            ])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToProfile, 0, true)
            .actions(&[
                "android.intent.action.SEND",
                "android.intent.action.SEND_MULTIPLE",
            ])
            .categories(&["android.intent.category.DEFAULT"])
            .types(&["*/*"])
            .build(),
        managed(ToParent, SKIP_CURRENT_PROFILE, false)
            .actions(&["android.intent.action.MAIN"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.HOME",
            ])
            .build(),
        managed(ToParent, SKIP_CURRENT_PROFILE, false)
            .actions(&[
                "android.settings.DATA_ROAMING_SETTINGS",
                "android.settings.NETWORK_OPERATOR_SETTINGS",
            ])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, ONLY_IF_NO_MATCH_FOUND, false)
            .actions(&["android.intent.action.DIAL", "android.intent.action.VIEW"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .schemes(&["tel", "sip", "voicemail"])
            .build(),
        managed(ToParent, ONLY_IF_NO_MATCH_FOUND, false)
            .actions(&["android.intent.action.DIAL", "android.intent.action.VIEW"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .types(&phone_types)
            .build(),
        managed(ToParent, ONLY_IF_NO_MATCH_FOUND, false)
            .actions(&["android.intent.action.DIAL"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .build(),
        managed(ToParent, SKIP_CURRENT_PROFILE, false)
            .actions(&["android.intent.action.VIEW", "android.intent.action.SENDTO"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .schemes(&["sms", "smsto", "mms", "mmsto"])
            .build(),
    ]
}

pub(crate) fn clone_profile_intent_filters() -> Vec<DefaultCrossProfileIntentFilter> {
    use CrossProfileDirection::{ToParent, ToProfile};
    vec![
        managed(ToProfile, CLONE_FILTER_FLAGS, false)
            .actions(&[
                "android.intent.action.SEND",
                "android.intent.action.SEND_MULTIPLE",
                "android.intent.action.SENDTO",
            ])
            .types(&["*/*"])
            .build(),
        managed(ToProfile, CLONE_FILTER_FLAGS, false)
            .actions(&["android.intent.action.VIEW"])
            .schemes(&["https", "http"])
            .build(),
        clone_pick_insert(ToProfile),
        clone_dial(ToProfile),
        managed(ToParent, CLONE_FILTER_FLAGS, false)
            .actions(&[
                "android.media.action.IMAGE_CAPTURE",
                "android.media.action.IMAGE_CAPTURE_SECURE",
                "android.media.action.VIDEO_CAPTURE",
                "android.provider.MediaStore.RECORD_SOUND",
                "android.media.action.STILL_IMAGE_CAMERA",
                "android.media.action.STILL_IMAGE_CAMERA_SECURE",
                "android.media.action.VIDEO_CAMERA",
            ])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
        managed(ToParent, CLONE_FILTER_FLAGS, false)
            .actions(&[
                "android.intent.action.SEND",
                "android.intent.action.SEND_MULTIPLE",
                "android.intent.action.SENDTO",
            ])
            .types(&["*/*"])
            .build(),
        managed(ToParent, CLONE_FILTER_FLAGS, false)
            .actions(&["android.intent.action.VIEW"])
            .schemes(&["https", "http"])
            .build(),
        managed(ToParent, CLONE_FILTER_FLAGS, false)
            .actions(&["android.intent.action.VIEW"])
            .types(&["*/*"])
            .build(),
        clone_pick_insert(ToParent),
        clone_dial(ToParent),
        managed(ToParent, CLONE_FILTER_FLAGS, false)
            .actions(&["android.intent.action.VIEW", "android.intent.action.SENDTO"])
            .categories(&[
                "android.intent.category.DEFAULT",
                "android.intent.category.BROWSABLE",
            ])
            .schemes(&["sms", "smsto", "mms", "mmsto"])
            .build(),
        managed(ToParent, CLONE_FILTER_FLAGS, false)
            .actions(&["android.provider.action.USER_SELECT_IMAGES_FOR_APP"])
            .categories(&["android.intent.category.DEFAULT"])
            .build(),
    ]
}

fn clone_pick_insert(direction: CrossProfileDirection) -> DefaultCrossProfileIntentFilter {
    managed(direction, CLONE_FILTER_FLAGS, false)
        .actions(&[
            "android.intent.action.PICK",
            "android.intent.action.GET_CONTENT",
            "android.intent.action.EDIT",
            "android.intent.action.INSERT",
            "android.intent.action.INSERT_OR_EDIT",
            "android.intent.action.OPEN_DOCUMENT",
        ])
        .types(&["*/*"])
        .categories(&[
            "android.intent.category.DEFAULT",
            "android.intent.category.OPENABLE",
        ])
        .build()
}

fn clone_dial(direction: CrossProfileDirection) -> DefaultCrossProfileIntentFilter {
    managed(direction, CLONE_FILTER_FLAGS, false)
        .actions(&["android.intent.action.DIAL", "android.intent.action.VIEW"])
        .categories(&[
            "android.intent.category.DEFAULT",
            "android.intent.category.BROWSABLE",
        ])
        .schemes(&["tel", "sip", "voicemail"])
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api34_filter_population_and_order_are_stable() {
        let managed = managed_profile_intent_filters();
        assert_eq!(managed.len(), 20);
        assert_eq!(
            managed[0].filter.actions.as_slice(),
            [
                "android.intent.action.CALL_EMERGENCY",
                "android.intent.action.CALL_PRIVILEGED"
            ]
        );
        assert_eq!(managed[16].filter.schemes, ["tel", "sip", "voicemail"]);
        assert_eq!(managed[19].filter.schemes, ["sms", "smsto", "mms", "mmsto"]);

        let clone = clone_profile_intent_filters();
        assert_eq!(clone.len(), 12);
        assert_eq!(clone[0].direction, CrossProfileDirection::ToProfile);
        assert_eq!(clone[4].direction, CrossProfileDirection::ToParent);
        assert!(clone
            .iter()
            .all(|filter| filter.flags == CLONE_FILTER_FLAGS));
    }
}
