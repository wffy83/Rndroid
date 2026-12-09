// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeNotificationChannelValue;
import android.app.nativenotification.NativeNullableUtf16Value;
import android.app.nativenotification.NativeSnoozeCriterionValue;

/** Original Ranking.populate inputs plus the two derived Ranking fields. */
parcelable NativeRankingValue {
    char[] key;
    int rank;
    boolean ambient;
    boolean matchesInterruptionFilter;
    int visibilityOverride;
    int suppressedVisualEffects;
    int importance;
    @nullable char[] importanceExplanation;
    float rankingScore;
    @nullable char[] overrideGroupKey;
    @nullable NativeNotificationChannelValue channel;
    @nullable NativeNullableUtf16Value[] overridePeople;
    @nullable NativeSnoozeCriterionValue[] snoozeCriteria;
    boolean showBadge;
    int userSentiment;
    boolean hidden;
    long lastAudiblyAlertedMs;
    boolean noisy;
    // 0 = null, 1 = non-null empty. Nonempty Action requires its original value owner.
    int smartActionsState;
    @nullable NativeNullableUtf16Value[] smartReplies;
    boolean canBubble;
    boolean isTextChanged;
    boolean isConversation;
    // Non-null ShortcutInfo cannot be sent before its value owner is paired.
    boolean hasShortcutInfo;
    int rankingAdjustment;
    boolean isBubble;
    int proposedImportance;
    boolean sensitiveContent;
}
