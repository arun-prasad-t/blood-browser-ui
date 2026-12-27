package com.bloodui.browser

import android.app.Application
import com.bloodui.browser.blood.Blood
import com.bloodui.browser.core.Blocklist
import com.bloodui.browser.core.Store
import java.io.File

class App : Application() {
    val store by lazy { Store(File(filesDir, "browser")) }
    val blocklist by lazy { assets.open("blocklist.txt").bufferedReader().useLines { Blocklist(it) } }
    val blood by lazy {
        // Read by the proxy's threads, so the setting is checked for every connection.
        Blood(this) { host -> store.settings.blockAds && blocklist.blocks(host) }
    }
}
