package com.bloodkite.browser

import android.app.Application
import com.bloodkite.browser.addons.Addons
import com.bloodkite.browser.blood.Blood
import com.bloodkite.browser.core.Store
import java.io.File

class App : Application() {
    val store by lazy { Store(File(filesDir, "browser")) }
    val addons by lazy { Addons(this, store) }
    val blood by lazy { Blood(this) }
}
