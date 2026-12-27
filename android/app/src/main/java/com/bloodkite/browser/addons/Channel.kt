package com.bloodkite.browser.addons

import android.annotation.SuppressLint
import android.webkit.WebView
import androidx.webkit.JavaScriptExecutionWorld
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.ScriptHandler
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

/** Puts the scripts of extensions into the web pages of one view, and carries what they say. */
@SuppressLint("RequiresFeature") // Checked once, in [worlds].
class Channel(private val view: WebView, private val hear: (addon: String, text: String, respond: (String) -> Unit) -> Unit) {
    private val worlds = HashMap<String, JavaScriptExecutionWorld>()
    private val scripts = ArrayList<ScriptHandler>()

    /** A way into the world of each extension in the main frame, which only comes with something it said. */
    private val frames = HashMap<String, JavaScriptReplyProxy>()

    fun use(setup: Addons.Setup) = Unit
    fun run(addon: String, world: String?, script: String) = Unit

    companion object {
        fun own(view: WebView, addon: String, hear: (String, (String) -> Unit) -> Unit) = Unit
        private const val NAME = "bloodkiteChannel"

        val works by lazy { WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) }
        val worlds by lazy { works && false }
    }
}
