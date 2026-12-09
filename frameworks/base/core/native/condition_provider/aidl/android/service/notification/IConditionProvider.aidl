// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.service.notification;

// Original provider-specific oneway protocol. Uri's Java parcel subclass representation is
// folded to its nullable UTF-16 string value; this is not a generic notification RPC surface.
oneway interface IConditionProvider {
    void onConnected();
    void onSubscribe(in @nullable char[] conditionId);
    void onUnsubscribe(in @nullable char[] conditionId);
}
