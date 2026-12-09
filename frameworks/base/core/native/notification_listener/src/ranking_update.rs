// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 NotificationRankingUpdate/RankingMap typed value owner.
//!
//! NMS supplies the visible Ranking.populate inputs under mNotificationLock. This owner retains
//! their order and carries the same Channel reference across the owner-specific callback.

use native_notification_channel_sdk::NotificationChannel;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeRankingUpdate::NativeRankingUpdate;

use crate::native_notification_listener_client::ranking_v2::{NativeRanking, NativeRankingFields};

/// The original value has a non-null RankingMap when constructed by NMS. The nullable variant
/// only arises when a remote typed callback explicitly carries null.
pub struct NativeNotificationRankingUpdate {
    rankings: Option<Vec<NativeRanking>>,
}

/// Failures of the actual Ranking v2 and nested typed value owners.
#[derive(Debug)]
pub enum RankingValueError {
    /// An actual nonempty Notification.Action list requires its original value owner.
    SmartActionParcelUnavailable,
    /// An actual nonnull ShortcutInfo requires its original value owner.
    ShortcutInfoParcelUnavailable,
    /// An actual styled CharSequence requires TextUtils' original span owner.
    SpannedCharSequenceUnavailable,
    /// The typed Channel owner rejected a nondefault nested AudioAttributes payload.
    ChannelValue(binder::Status),
    /// The typed wire did not contain a valid null/empty Action-list state.
    InvalidTypedSmartActionsState(i32),
    /// A null Ranking element in an otherwise non-null ordered RankingMap is not a record.
    NullTypedRanking,
}

impl std::fmt::Display for RankingValueError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SmartActionParcelUnavailable => {
                out.write_str("Notification.Action Parcel producer is not paired")
            }
            Self::ShortcutInfoParcelUnavailable => {
                out.write_str("ShortcutInfo Parcel producer is not paired")
            }
            Self::SpannedCharSequenceUnavailable => {
                out.write_str("styled CharSequence Parcel producer is not paired")
            }
            Self::ChannelValue(error) => {
                write!(out, "nested typed Ranking Channel failed: {error}")
            }
            Self::InvalidTypedSmartActionsState(state) => {
                write!(out, "invalid typed Ranking smartActions state {state}")
            }
            Self::NullTypedRanking => out.write_str("null Ranking in typed RankingMap"),
        }
    }
}
impl std::error::Error for RankingValueError {}

impl RankingValueError {
    /// Native typed value-boundary diagnostic. Nested owner Status is retained unchanged;
    /// unpaired payloads remain explicit P1, not a successful empty RankingMap.
    pub fn into_binder_status(self) -> binder::Status {
        match self {
            Self::ChannelValue(status) => status,
            other => {
                let code = match &other {
                    Self::SmartActionParcelUnavailable
                    | Self::ShortcutInfoParcelUnavailable
                    | Self::SpannedCharSequenceUnavailable => {
                        binder::ExceptionCode::UNSUPPORTED_OPERATION
                    }
                    _ => binder::ExceptionCode::ILLEGAL_ARGUMENT,
                };
                binder::Status::new_exception_str(code, Some(&other.to_string()))
            }
        }
    }
}

impl NativeNotificationRankingUpdate {
    /// Assistant.onNotificationPosted's RankingMap.getRanking(key,out) only proceeds when the
    /// actual matching Ranking has a nonnull Channel. The lookup preserves the original
    /// UTF-16 key equality and returns the Channel object retained by that RankingMap.
    pub fn channel_for_key(&self, key: &[u16]) -> Option<NotificationChannel> {
        self.rankings
            .as_ref()?
            .iter()
            .find(|ranking| ranking.fields.key == key)
            .and_then(|ranking| ranking.fields.channel.clone())
    }

    /// Snapshot the real NMS visible ranking sequence at its outgoing typed Binder call.
    /// A null map remains distinct from a genuine zero-entry map; no empty fallback is made.
    pub fn to_native_value(&self) -> Result<NativeRankingUpdate, RankingValueError> {
        Ok(NativeRankingUpdate {
            rankings: self
                .rankings
                .as_ref()
                .map(|rankings| {
                    rankings
                        .iter()
                        .map(|ranking| ranking.to_native_value().map(Some))
                        .collect()
                })
                .transpose()?,
        })
    }

    /// Reconstitute the APP's RankingMap from the owner-specific same-version typed payload.
    pub fn from_native_value(value: &NativeRankingUpdate) -> Result<Self, RankingValueError> {
        Ok(Self {
            rankings: value
                .rankings
                .as_ref()
                .map(|rankings| {
                    rankings
                        .iter()
                        .map(|ranking| {
                            ranking
                                .as_ref()
                                .ok_or(RankingValueError::NullTypedRanking)
                                .and_then(NativeRanking::from_native_value)
                        })
                        .collect()
                })
                .transpose()?,
        })
    }
    /// Consume the real NMS-visible sequence in its original order. NMS must first traverse its
    /// mNotificationList and apply its original visibility and lockdown checks; the value owner
    /// does not manufacture an empty result or rerank the inputs.
    pub fn from_visible_rankings(
        rankings: impl IntoIterator<Item = NativeRankingFields>,
    ) -> Result<Self, RankingValueError> {
        rankings
            .into_iter()
            .map(NativeRanking::from_populate)
            .collect::<Result<Vec<_>, _>>()
            .map(|rankings| Self {
                rankings: Some(rankings),
            })
    }

    /// Distinguishes a nullable RankingMap from the genuine zero-entry map.
    pub fn has_ranking_map(&self) -> bool {
        self.rankings.is_some()
    }

    /// Number of rankings actually decoded or constructed by this value owner.
    pub fn ranking_count(&self) -> usize {
        self.rankings.as_ref().map_or(0, Vec::len)
    }
}
