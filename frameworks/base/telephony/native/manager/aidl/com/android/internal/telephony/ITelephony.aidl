// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original API-34 Phone owner protocol; selected method keeps its original transaction ID.
package com.android.internal.telephony;
interface ITelephony {
    int checkCarrierPrivilegesForPackageAnyPhone(@nullable String pkgName) = 121;
    oneway void userActivity() = 286;
    @nullable String getCarrierServicePackageNameForLogicalSlot(int logicalSlotIndex) = 345;
    int getSimStateForSlotIndex(int slotIndex) = 349;
}
