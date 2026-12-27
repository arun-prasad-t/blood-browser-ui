package com.bloodkite.browser.page

import android.os.Bundle
import android.view.View
import com.bloodkite.browser.core.Engine

/** Why a fast page can't stay in fast mode. */
enum class SwitchReason { Password, Media, Crash }

/** [NoHttps] is ours: the site only answers without encryption, and HTTPS-only mode is on. */
enum class Failure { NotFound, Offline, Insecure, NoHttps, Other }

/** What was under a long press. */
data class Held(val link: String?, val image: String?)

/** One open page in one engine. The same interface for both, so the browser around it doesn't care which. */
interface Page {
    val engine: Engine
    val view: View
    val canGoBack: Boolean
    val canGoForward: Boolean

    /** Plays sound or video, so it must stay awake. */
    val playing get() = false

    fun load(url: String)
    fun reload()
    fun stop()
    fun back()
    fun forward()

    /** Empty text ends the search. */
    fun find(text: String)
    fun findNext(forward: Boolean)

    fun setDesktop(on: Boolean)

    /** Runs [script] in the page and hands over the text it returns, or null if it returned something else. */
    fun ask(script: String, answer: (String?) -> Unit)

    /** Something to hand to [restore] later, or null if only the address matters. */
    fun save(): Bundle?
    fun restore(state: Bundle): Boolean

    /** Runs a script of an extension in the page itself. [world] is null for the page's own scripts. */
    fun runAddon(addon: String, world: String?, script: String)

    /** The scripts of extensions changed. The next page gets the new ones. */
    fun renewAddons()

    /** Extensions block other things than before. */
    fun rulesChanged()

    fun shown()
    fun hidden()
    fun applySettings()
    fun destroy()
}

/** What a page tells the browser. */
interface PageHost {
    fun onAddress(url: String)
    fun onTitle(title: String)

    /** 0 to 100, and 100 when done. */
    fun onProgress(percent: Int)
    fun onNavigationChanged()
    fun onFailure(url: String, failure: Failure, detail: String)
    fun onFound(current: Int, total: Int)
    fun onHeld(held: Held)
    fun onSwitchNeeded(reason: SwitchReason)

    /** True if the browser opened the address itself, in another engine or another app. */
    fun takesOver(url: String, byGesture: Boolean): Boolean
    fun openTab(url: String)
    fun onDownload(url: String, name: String?, type: String?, agent: String?)
}
