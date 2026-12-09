// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeBroadcastDelivery;

/** @hide Native carrier of the original IIntentReceiver callback, not an AMS service. */
oneway interface INativeIntentReceiver {
    void performReceive(in NativeBroadcastDelivery delivery);
}
