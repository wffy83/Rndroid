// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Current Native consumer surface of the original API-34 ISub wire protocol, not a new service.
// getActiveSubIdList is method 35 (zero-based ID 34) in telephony/java/.../ISub.aidl.
package com.android.internal.telephony;
interface ISub {
    int getSubId(int slotIndex) = 25;
    int getDefaultSubId() = 26;
    @nullable int[] getActiveSubIdList(boolean visibleOnly) = 34;
}
