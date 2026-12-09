// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.compat.nativecompat;

import com.android.server.compat.nativecompat.CompatOverrideParcel;
import com.android.server.compat.nativecompat.CompatOverrideRemovalParcel;

/** @hide Native Framework client surface for the PlatformCompat owner. */
interface INativePlatformCompat {
    void reportChangeByPackageName(long changeId, String packageName, int userId);
    void reportChangeByUid(long changeId, int uid);
    // Native carrier for the original nullable String. This owner-specific interface
    // retains every UTF-16 unit instead of the generated Rust String's UTF-8 projection.
    boolean isChangeEnabledByPackageName(long changeId, in @nullable char[] packageName, int userId);
    boolean isChangeEnabledByUid(long changeId, int uid);

    /** Folded Native form of setOverrides/setOverridesForTest. */
    void setOverrides(String packageName, in long[] enabledChangeIds,
            in long[] disabledChangeIds, boolean killPackage);
    /** Folded Native form of clearOverride/clearOverrideForTest. */
    boolean clearOverride(long changeId, String packageName, boolean killPackage);
    /** Folded Native form of clearOverrides/clearOverridesForTest. */
    void clearOverrides(String packageName, boolean killPackage);
    /** Folded Native form of enableTargetSdkChanges/disableTargetSdkChanges. */
    int setTargetSdkChanges(String packageName, int targetSdkVersion, boolean enabled);

    void putAllOverridesOnReleaseBuilds(in CompatOverrideParcel[] overrides);
    void removeAllOverridesOnReleaseBuilds(in CompatOverrideRemovalParcel[] removals);
}
