package com.ubik.reader.app

import android.app.Application

/** Starts [Sync], which then follows the screens to sync when the app comes to the front. */
class ReaderApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Sync.start(this)
    }
}
