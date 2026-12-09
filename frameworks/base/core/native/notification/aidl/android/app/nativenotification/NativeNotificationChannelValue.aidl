// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** NotificationChannel's value at callback serialization; NMS keeps the original shared Arc. */
parcelable NativeNotificationChannelValue {
    @nullable char[] id;
    @nullable char[] name;
    @nullable char[] description;
    int importance;
    int originalImportance;
    boolean bypassDnd;
    int lockscreenVisibility;
    @nullable char[] soundUri;
    boolean soundRestored;
    boolean lights;
    int lightColor;
    @nullable long[] vibration;
    int userLockedFields;
    boolean userVisibleTaskShown;
    boolean vibrationEnabled;
    boolean showBadge;
    boolean deleted;
    @nullable char[] group;
    boolean hasAudioAttributes;
    int audioUsage;
    int audioContentType;
    int audioSource;
    int audioRawFlags;
    boolean blockableSystem;
    int allowBubbles;
    boolean importanceLockedDefaultApp;
    @nullable char[] parentId;
    @nullable char[] conversationId;
    boolean demoted;
    boolean importantConversation;
    long deletedTime;
}
