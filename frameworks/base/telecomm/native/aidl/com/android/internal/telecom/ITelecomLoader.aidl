// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/* Native view of the existing ITelecomLoader wire contract. */
package com.android.internal.telecom;

import android.os.IBinder;

interface ITelecomLoader {
    IBinder createTelecomService(IBinder retriever);
}
