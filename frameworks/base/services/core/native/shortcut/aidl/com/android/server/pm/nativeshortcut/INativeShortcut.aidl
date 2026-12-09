// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.INativePinItemRequest;
import com.android.server.pm.nativeshortcut.INativePinResultCallback;
import com.android.server.pm.nativeshortcut.NativeIntent;
import com.android.server.pm.nativeshortcut.NativePinRequest;
import com.android.server.pm.nativeshortcut.NativeShareShortcut;
import com.android.server.pm.nativeshortcut.NativeShortcutInfo;
import com.android.server.pm.nativeshortcut.NativeShortcutMutation;
import com.android.server.pm.nativeshortcut.NativeShortcutMutationResult;
import com.android.server.pm.nativeshortcut.NativeShortcutQuery;
import com.android.server.pm.nativeshortcut.NativeUsageLimit;

/** @hide Coarse typed Native Framework surface for ShortcutManagerService. */
interface INativeShortcut {
    NativeShortcutMutationResult mutate(in NativeShortcutMutation mutation);
    NativeShortcutInfo[] query(in NativeShortcutQuery query);
    NativeShareShortcut[] getShareTargets(String callingPackage, in NativeIntent filter,
            int userId);
    boolean isSharingShortcut(int userId, String callingPackage, String packageName,
            String shortcutId, in NativeIntent filter);
    boolean hasShareTargets(String packageName, String packageToCheck, int userId);
    void reportShortcutUsed(String packageName, String shortcutId, int userId);
    NativeUsageLimit getUsageLimit(String packageName, int userId);
    boolean requestPinShortcut(in NativePinRequest request,
            in @nullable INativePinResultCallback resultCallback);
    @nullable INativePinItemRequest createShortcutResultIntent(in NativePinRequest request);
    boolean isRequestPinItemSupported(int userId, int requestType);
    byte[] getBackupPayload(int userId);
    void applyRestore(in byte[] payload, int userId);
}
