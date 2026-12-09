// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeStatusBarNotificationValue;

/** NMS-owned one-shot Holder. get is synchronous and clears the retained SBN before return. */
interface INativeStatusBarNotificationHolder {
    @nullable NativeStatusBarNotificationValue get();
}
