// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationListenerService.Ranking's API-34 value. NMS supplies the original 26
//! `populate` inputs; this owner derives ambient and carries the original ordered values.

use crate::native_notification_listener_client::ranking_update::RankingValueError;
use native_notification_channel_sdk::NotificationChannel;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNullableUtf16Value::NativeNullableUtf16Value;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeRankingValue::NativeRankingValue;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeSnoozeCriterionValue::NativeSnoozeCriterionValue;

const IMPORTANCE_LOW: i32 = 2;

/// A nullable Java typed list whose element producer has not yet reached this Native path.
/// `NonEmptyUnavailable` is an error, never a request to serialize an empty list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeferredTypedList {
    /// Original null list, serialized as -1.
    Null,
    /// Original nonnull list containing zero elements.
    Empty,
    /// Original nonempty list; its element owner must be paired before serialization.
    NonEmptyUnavailable,
}

/// A nullable ShortcutInfo whose concrete Parcelable owner has not reached this path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeferredShortcutInfo {
    /// Original null ShortcutInfo.
    Null,
    /// A real ShortcutInfo exists; serialization must fail until its value owner is paired.
    PresentUnavailable,
}

/// TextUtils.writeToParcel's reached plain String path. A Spanned producer is explicit debt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeCharSequence {
    /// Original unstyled String, including exact UTF-16 code units.
    Plain(Vec<u16>),
    /// A real styled CharSequence exists and needs its original span owner.
    SpannedUnavailable,
}

/// SnoozeCriterion's three original nullable fields, including CharSequence kind markers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeSnoozeCriterion {
    /// Original nullable criterion id.
    pub id: Option<Vec<u16>>,
    /// Original nullable visible explanation.
    pub explanation: Option<NativeCharSequence>,
    /// Original nullable confirmation text.
    pub confirmation: Option<NativeCharSequence>,
}

/// Exact `Ranking.populate` input order. NMS alone selects visible records and fills these
/// fields under mNotificationLock; the Framework value owner never filters or reranks them.
#[derive(Clone, Debug)]
pub struct NativeRankingFields {
    /// StatusBarNotification key, not a generated index string.
    pub key: Vec<u16>,
    /// Index in the post-filter visible list.
    pub rank: i32,
    /// The original `!record.isIntercepted()` input.
    pub matches_interruption_filter: bool,
    /// Record package visibility override.
    pub visibility_override: i32,
    /// Record suppressed visual effects.
    pub suppressed_visual_effects: i32,
    /// Record importance; also determines ambient.
    pub importance: i32,
    /// Original nullable importance explanation, including its CharSequence kind.
    pub importance_explanation: Option<NativeCharSequence>,
    /// StatusBarNotification nullable override group key.
    pub override_group_key: Option<Vec<u16>>,
    /// The exact mutable Channel object retained by PreferencesHelper and NotificationRecord.
    pub channel: Option<NotificationChannel>,
    /// Nullable people list; each Java String element may itself be null.
    pub override_people: Option<Vec<Option<Vec<u16>>>>,
    /// Nullable SnoozeCriterion typed list; null elements retain their presence marker.
    pub snooze_criteria: Option<Vec<Option<NativeSnoozeCriterion>>>,
    /// Record badge eligibility.
    pub show_badge: bool,
    /// Record user sentiment.
    pub user_sentiment: i32,
    /// Record hidden state.
    pub hidden: bool,
    /// Last audible alert time in milliseconds.
    pub last_audibly_alerted_ms: i64,
    /// True when the record has sound or vibration.
    pub noisy: bool,
    /// Nullable Notification.Action list; actual nonempty values cannot be faked.
    pub smart_actions: DeferredTypedList,
    /// Nullable CharSequence list; null elements and plain String values are preserved.
    pub smart_replies: Option<Vec<Option<NativeCharSequence>>>,
    /// Original canBubble predicate.
    pub can_bubble: bool,
    /// Original text-changed flag.
    pub is_text_changed: bool,
    /// Original conversation flag.
    pub is_conversation: bool,
    /// Nullable ShortcutInfo; actual nonnull values cannot be faked.
    pub shortcut_info: DeferredShortcutInfo,
    /// Ranking score sign converted by NMS to PROMOTED/DEMOTED/UNCHANGED.
    pub ranking_adjustment: i32,
    /// Original Notification.isBubbleNotification result.
    pub is_bubble: bool,
    /// Original proposed importance.
    pub proposed_importance: i32,
    /// Original sensitive-content flag.
    pub sensitive_content: bool,
}

pub(super) struct NativeRanking {
    pub(super) fields: NativeRankingFields,
    ambient: bool,
    ranking_score: f32,
}

impl NativeRanking {
    pub(super) fn to_native_value(&self) -> Result<NativeRankingValue, RankingValueError> {
        check_supported(&self.fields)?;
        let fields = &self.fields;
        let channel = fields.channel.as_ref()
            .map(NotificationChannel::to_native_value).transpose()
            .map_err(RankingValueError::ChannelValue)?;
        let override_people = fields.override_people.as_ref().map(|people| {
            people
                .iter()
                .map(|person| {
                    Some(NativeNullableUtf16Value {
                        codeUnits: person.clone(),
                    })
                })
                .collect()
        });
        let snooze_criteria = fields
            .snooze_criteria
            .as_ref()
            .map(|criteria| {
                criteria
                    .iter()
                    .map(|criterion| {
                        let item = if let Some(criterion) = criterion {
                            NativeSnoozeCriterionValue {
                                present: true,
                                id: criterion.id.clone(),
                                explanation: plain_units(criterion.explanation.as_ref())?,
                                confirmation: plain_units(criterion.confirmation.as_ref())?,
                            }
                        } else {
                            NativeSnoozeCriterionValue::default()
                        };
                        Ok(Some(item))
                    })
                    .collect::<Result<Vec<_>, RankingValueError>>()
            })
            .transpose()?;
        let smart_actions_state = match fields.smart_actions {
            DeferredTypedList::Null => 0,
            DeferredTypedList::Empty => 1,
            DeferredTypedList::NonEmptyUnavailable => {
                return Err(RankingValueError::SmartActionParcelUnavailable)
            }
        };
        let smart_replies = fields
            .smart_replies
            .as_ref()
            .map(|replies| {
                replies
                    .iter()
                    .map(|reply| {
                        Ok(Some(NativeNullableUtf16Value {
                            codeUnits: plain_units(reply.as_ref())?,
                        }))
                    })
                    .collect::<Result<Vec<_>, RankingValueError>>()
            })
            .transpose()?;
        Ok(NativeRankingValue {
            key: fields.key.clone(),
            rank: fields.rank,
            ambient: self.ambient,
            matchesInterruptionFilter: fields.matches_interruption_filter,
            visibilityOverride: fields.visibility_override,
            suppressedVisualEffects: fields.suppressed_visual_effects,
            importance: fields.importance,
            importanceExplanation: plain_units(fields.importance_explanation.as_ref())?,
            rankingScore: self.ranking_score,
            overrideGroupKey: fields.override_group_key.clone(),
            channel,
            overridePeople: override_people,
            snoozeCriteria: snooze_criteria,
            showBadge: fields.show_badge,
            userSentiment: fields.user_sentiment,
            hidden: fields.hidden,
            lastAudiblyAlertedMs: fields.last_audibly_alerted_ms,
            noisy: fields.noisy,
            smartActionsState: smart_actions_state,
            smartReplies: smart_replies,
            canBubble: fields.can_bubble,
            isTextChanged: fields.is_text_changed,
            isConversation: fields.is_conversation,
            hasShortcutInfo: false,
            rankingAdjustment: fields.ranking_adjustment,
            isBubble: fields.is_bubble,
            proposedImportance: fields.proposed_importance,
            sensitiveContent: fields.sensitive_content,
        })
    }

    pub(super) fn from_native_value(value: &NativeRankingValue) -> Result<Self, RankingValueError> {
        if value.hasShortcutInfo {
            return Err(RankingValueError::ShortcutInfoParcelUnavailable);
        }
        let smart_actions = match value.smartActionsState {
            0 => DeferredTypedList::Null,
            1 => DeferredTypedList::Empty,
            other => return Err(RankingValueError::InvalidTypedSmartActionsState(other)),
        };
        let fields = NativeRankingFields {
            key: value.key.clone(),
            rank: value.rank,
            matches_interruption_filter: value.matchesInterruptionFilter,
            visibility_override: value.visibilityOverride,
            suppressed_visual_effects: value.suppressedVisualEffects,
            importance: value.importance,
            importance_explanation: value
                .importanceExplanation
                .clone()
                .map(NativeCharSequence::Plain),
            override_group_key: value.overrideGroupKey.clone(),
            channel: value
                .channel
                .as_ref()
                .map(|channel| {
                    NotificationChannel::from_native_value(channel)
                        .map_err(RankingValueError::ChannelValue)
                })
                .transpose()?,
            override_people: value.overridePeople.as_ref().map(|people| {
                people
                    .iter()
                    .map(|person| person.as_ref().and_then(|person| person.codeUnits.clone()))
                    .collect()
            }),
            snooze_criteria: value.snoozeCriteria.as_ref().map(|criteria| {
                criteria
                    .iter()
                    .map(|item| {
                        let Some(item) = item.as_ref() else { return None; };
                        if !item.present {
                            return None;
                        }
                        Some(NativeSnoozeCriterion {
                            id: item.id.clone(),
                            explanation: item.explanation.clone().map(NativeCharSequence::Plain),
                            confirmation: item.confirmation.clone().map(NativeCharSequence::Plain),
                        })
                    })
                    .collect()
            }),
            show_badge: value.showBadge,
            user_sentiment: value.userSentiment,
            hidden: value.hidden,
            last_audibly_alerted_ms: value.lastAudiblyAlertedMs,
            noisy: value.noisy,
            smart_actions,
            smart_replies: value.smartReplies.as_ref().map(|replies| {
                replies
                    .iter()
                    .map(|reply| {
                        reply
                            .as_ref()
                            .and_then(|reply| reply.codeUnits.clone())
                            .map(NativeCharSequence::Plain)
                    })
                    .collect()
            }),
            can_bubble: value.canBubble,
            is_text_changed: value.isTextChanged,
            is_conversation: value.isConversation,
            shortcut_info: DeferredShortcutInfo::Null,
            ranking_adjustment: value.rankingAdjustment,
            is_bubble: value.isBubble,
            proposed_importance: value.proposedImportance,
            sensitive_content: value.sensitiveContent,
        };
        Ok(Self {
            fields,
            ambient: value.ambient,
            ranking_score: value.rankingScore,
        })
    }
    pub(super) fn from_populate(fields: NativeRankingFields) -> Result<Self, RankingValueError> {
        check_supported(&fields)?;
        Ok(Self {
            ambient: fields.importance < IMPORTANCE_LOW,
            ranking_score: 0.0,
            fields,
        })
    }
}

fn check_supported(value: &NativeRankingFields) -> Result<(), RankingValueError> {
    if value.smart_actions == DeferredTypedList::NonEmptyUnavailable {
        return Err(RankingValueError::SmartActionParcelUnavailable);
    }
    if value.shortcut_info == DeferredShortcutInfo::PresentUnavailable {
        return Err(RankingValueError::ShortcutInfoParcelUnavailable);
    }
    if value.importance_explanation.as_ref().is_some_and_spanned()
        || value.smart_replies.as_ref().map_or(false, |list| {
            list.iter()
                .any(|value| value.as_ref().is_some_and_spanned())
        })
        || value.snooze_criteria.as_ref().map_or(false, |list| {
            list.iter().any(|value| {
                value.as_ref().map_or(false, |criterion| {
                    criterion.explanation.as_ref().is_some_and_spanned()
                        || criterion.confirmation.as_ref().is_some_and_spanned()
                })
            })
        })
    {
        return Err(RankingValueError::SpannedCharSequenceUnavailable);
    }
    Ok(())
}

fn plain_units(value: Option<&NativeCharSequence>) -> Result<Option<Vec<u16>>, RankingValueError> {
    match value {
        None => Ok(None),
        Some(NativeCharSequence::Plain(units)) => Ok(Some(units.clone())),
        Some(NativeCharSequence::SpannedUnavailable) => {
            Err(RankingValueError::SpannedCharSequenceUnavailable)
        }
    }
}

trait OptionalCharSequenceExt {
    fn is_some_and_spanned(&self) -> bool;
}
impl OptionalCharSequenceExt for Option<&NativeCharSequence> {
    fn is_some_and_spanned(&self) -> bool {
        matches!(self, Some(NativeCharSequence::SpannedUnavailable))
    }
}
