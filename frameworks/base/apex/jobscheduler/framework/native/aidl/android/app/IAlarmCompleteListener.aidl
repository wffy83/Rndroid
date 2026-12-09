// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app;

/** Java's original IBinder parameter accepts null; keep its explicit owner-side null branch. */
interface IAlarmCompleteListener {
    void alarmComplete(in @nullable IBinder who);
}
