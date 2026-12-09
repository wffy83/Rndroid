// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativePersistableBundle;
import com.android.server.restrictions.nativerestrictions.NativeRestrictionsBundle;
import com.android.server.restrictions.nativerestrictions.NativeRestrictionsLocalApprovalIntent;

/**
 * @hide Owner-specific Restrictions surface for Native Framework and Native system applications.
 *
 * Binder captures the app UID/PID itself.  Package ownership, user identity, the selected
 * DevicePolicy restrictions provider, and broadcast sender identity are never caller arguments.
 */
interface INativeRestrictions {
    NativeRestrictionsBundle getApplicationRestrictions(String packageName);
    NativeRestrictionsBundle[] getApplicationRestrictionsPerAdminForUser(int userId,
            String packageName);
    boolean hasRestrictionsProvider();

    void requestPermission(String packageName, String requestType, String requestId,
            in NativePersistableBundle requestData);
    void notifyPermissionResponse(String packageName, in NativePersistableBundle response);

    @nullable NativeRestrictionsLocalApprovalIntent createLocalApprovalIntent();
}
