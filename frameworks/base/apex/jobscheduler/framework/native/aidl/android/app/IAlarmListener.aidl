// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app;

import android.app.IAlarmCompleteListener;

/** Native transport for the original direct Alarm callback; descriptor/order/oneway unchanged. */
oneway interface IAlarmListener {
    void doAlarm(in IAlarmCompleteListener callback);
}
