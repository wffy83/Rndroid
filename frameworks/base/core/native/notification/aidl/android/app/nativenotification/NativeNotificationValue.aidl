// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativePendingIntentRef;
import android.app.nativenotification.NativeBuilderApplicationInfoValue;

/** Same-version Native value of the reached Notification object at a Binder delivery boundary. */
parcelable NativeNotificationValue {
    @nullable String channelId;
    boolean hasSmallResourceIcon;
    @nullable String smallIconPackage;
    int smallIconResourceId;
    boolean hasLargeResourceIcon;
    @nullable String largeIconPackage;
    int largeIconResourceId;
    long whenMillis;
    long creationTimeMillis;
    int flags;
    int defaults;
    @nullable char[] soundUri;
    boolean hasAudioAttributes;
    int audioUsage;
    int audioContentType;
    int audioSource;
    int audioRawFlags;
    int audioStreamType;
    @nullable long[] vibrate;
    int ledArgb;
    int ledOnMs;
    int ledOffMs;
    int priority;
    @nullable char[] ticker;
    int color;
    // NotificationRecord.hasUndecoratedRemoteView: unknown is not a false observation.
    boolean undecoratedRemoteViewKnown;
    boolean undecoratedRemoteView;
    // NMS.checkRemoteViews and NotificationRecord.isConversation consume these independently;
    // an unpaired producer must keep the respective completeness bit false.
    boolean remoteViewsComplete;
    boolean contentViewPresent;
    boolean bigContentViewPresent;
    boolean headsUpContentViewPresent;
    boolean publicVersionPresent;
    boolean styleComplete;
    boolean messagingStyle;
    // The original extras Bundle can contain a null String under EXTRA_TEMPLATE. Preserve
    // membership separately from getString's nullable result; cloneLight retains this String.
    boolean extraTemplatePresent;
    @nullable char[] extraTemplate;
    // Three actual nullable/presence facts from Notification/its Builder extras. Nonempty
    // payloads are rejected by the current value owner rather than decoded as absent.
    boolean bubbleMetadataPresent;
    boolean extraPeopleListPresent;
    boolean extraPeoplePresent;
    @nullable char[] contentTitle;
    @nullable char[] contentTitleBig;
    @nullable char[] contentText;
    // Exact original extras.keySet predicates consumed by NotificationUsageStats. A false
    // completeness bit is an unpaired Bundle producer, never proof all keys were absent.
    boolean extrasUsageComplete;
    int extrasUsageKeys;
    // NMS.fixNotification reads these independently at two original permission checks.
    // Completeness is false for any unpaired external Bundle, never inferred absence.
    boolean extrasFixupComplete;
    boolean allowDuringSetupPresent;
    boolean allowDuringSetupValue;
    boolean colorizedPresent;
    boolean colorizedValue;
    boolean substituteAppNamePresent;
    @nullable char[] substituteAppName;
    @nullable IBinder contentIntent;
    @nullable IBinder allowlistToken;
    @nullable IBinder fullScreenIntent;
    // Null until the original first-marshal PendingIntent collection; non-null retains the
    // ArraySet's IIntentSender Binder identities used by NMS allowlisting.
    @nullable NativePendingIntentRef[] allPendingIntents;
    int visibility;
    int progressMax;
    int progress;
    boolean progressIndeterminate;
    boolean progressPresent;
    boolean progressMaxPresent;
    String builderPackage;
    int builderTargetSdk;
    boolean builderApplicationInfoPresent;
    // The payload is from the same NMS fixNotification PackageManager result, never an APP
    // re-query. Null with the presence bit set means the Native producer is not yet paired.
    @nullable NativeBuilderApplicationInfoValue builderApplicationInfo;
    int fgsDeferBehavior;
    @nullable String category;
    @nullable char[] groupKey;
    @nullable char[] sortKey;
    @nullable char[] shortcutId;
    long timeoutMillis;
    int groupAlertBehavior;
    boolean allowSystemGeneratedContextualActions;
    boolean hasActionArray;
    int actionCount;
    boolean mediaStyle;
    boolean hasMediaSession;
    // Original EXTRA_REDUCED_IMAGES Boolean and key membership; not a UsageStats mask bit.
    boolean reducedImagesPresent;
    boolean reducedImagesValue;
    @nullable char[] extraBigText;
    boolean extraSummaryTextPresent;
    @nullable char[] extraSummaryText;
    boolean contentTitleBigPresent;
}
