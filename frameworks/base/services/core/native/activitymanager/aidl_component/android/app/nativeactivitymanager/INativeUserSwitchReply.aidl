// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

/** UserController's switching acknowledgement. Original IRemoteCallback result is unused. */
oneway interface INativeUserSwitchReply {
    void acknowledge();
}
