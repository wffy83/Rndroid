// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app;

/** API-34 UID observer callback ABI. @hide */
oneway interface IUidObserver {
    void onUidGone(int uid, boolean disabled);
    void onUidActive(int uid);
    void onUidIdle(int uid, boolean disabled);
    void onUidStateChanged(int uid, int procState, long procStateSeq, int capability);
    void onUidProcAdjChanged(int uid, int adj);
    void onUidCachedChanged(int uid, boolean cached);
}
