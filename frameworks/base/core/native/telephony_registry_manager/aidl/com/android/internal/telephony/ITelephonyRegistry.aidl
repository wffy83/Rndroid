// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original API-34 descriptor/transaction. IPhoneStateListener is carried as its Binder;
// this selected declaration neither creates a second Registry nor renumbers the protocol.
package com.android.internal.telephony;
interface ITelephonyRegistry {
    void listenWithEventList(boolean renounceFineLocationAccess, boolean renounceCoarseLocationAccess,
        int subId, @nullable String pkg, @nullable String featureId, @nullable IBinder callback,
        in int[] events, boolean notifyNow) = 3;
}
