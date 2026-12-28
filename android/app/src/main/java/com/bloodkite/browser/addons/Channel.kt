package com.bloodkite.browser.addons

import android.annotation.SuppressLint
import android.util.Log
import android.webkit.WebView
import androidx.webkit.JavaScriptExecutionException
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.ScriptHandler
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import androidx.webkit.WebViewOutcomeReceiver

/**
 * Puts the scripts of extensions into the web pages of one view, each extension's in a world of its own that the
 * page can't reach, and carries what they say. The view's first page may only load after [use].
 */
@SuppressLint("RequiresFeature") // [works] and [worlds] ask.
class Channel(private val view: WebView, private val hear: (addon: String, text: String, respond: (String) -> Unit) -> Unit) {
    private val open = HashSet<String>()
    private val scripts = ArrayList<ScriptHandler>()

    /** The way into the world of each extension in the main frame. The engine only gives it with a message from there. */
    private val frames = HashMap<String, JavaScriptReplyProxy>()

    /** The scripts for all pages from the next one on. */
    fun use(setup: Addons.Setup) {
        if (!worlds) return
        scripts.forEach(ScriptHandler::remove)
        scripts.clear()
        for ((addon, name) in setup.worlds) {
            val world = WebViewCompat.getExecutionWorld(view, name)
            if (open.add(addon)) {
                WebViewCompat.addWebMessageListener(view, NAME, ANYWHERE, world) { _, message, _, isMainFrame, frame ->
                    if (isMainFrame) frames[addon] = frame
                    message.data?.let { take(it, frame) { text, respond -> hear(addon, text, respond) } }
                }
            }
            scripts += WebViewCompat.addJavaScriptOnEvent(view, HELLO, WebViewCompat.INJECTION_EVENT_DOCUMENT_START, ANYWHERE, world)
        }
        for (script in setup.scripts) {
            scripts += if (script.world == null) WebViewCompat.addDocumentStartJavaScript(view, script.source, ANYWHERE)
            else WebViewCompat.addJavaScriptOnEvent(view, script.source, WebViewCompat.INJECTION_EVENT_DOCUMENT_START, ANYWHERE,
                WebViewCompat.getExecutionWorld(view, script.world))
        }
    }

    /** Runs a script in the main frame, for an extension or, without a [world], among the page's own. */
    fun run(addon: String, world: String?, script: String) {
        if (world == null) return view.evaluateJavascript(script, null)
        frames[addon]?.executeJavaScript(script, object : WebViewOutcomeReceiver<String, JavaScriptExecutionException> {
            override fun onResult(result: String?) = Unit
            override fun onError(error: JavaScriptExecutionException) {
                Log.w("Addons", "A script of $addon failed: ${error.message}")
            }
        })
    }

    companion object {
        /** What `crates/android` calls it too. */
        private const val NAME = "bloodkiteChannel"
        private const val HELLO = "if(window.top===window)$NAME.postMessage('hello')"
        private val ANYWHERE = setOf("*")

        /** Whether this WebView can carry messages at all, and so run an extension's own pages. */
        val works by lazy { WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) }

        /** Whether it can also keep scripts apart from the page's. Without that a page could speak for an extension. */
        val worlds by lazy {
            works && WebViewFeature.isFeatureSupported(WebViewFeature.JS_INJECTION_IN_FRAME_AND_WORLD) &&
                WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)
        }

        /** Lets the own pages of an extension speak, in a view that shows nothing else. */
        @SuppressLint("RequiresFeature")
        fun own(view: WebView, addon: String, hear: (text: String, respond: (String) -> Unit) -> Unit) {
            check(works) { "This WebView is too old for extensions" }
            WebViewCompat.addWebMessageListener(view, NAME, setOf(Addons.ORIGIN + addon)) { _, message, _, _, frame ->
                message.data?.let { take(it, frame, hear) }
            }
        }

        /** A message is a number for its answer, a colon and a text. */
        private fun take(message: String, frame: JavaScriptReplyProxy, hear: (String, (String) -> Unit) -> Unit) {
            val number = message.substringBefore(':', "").ifEmpty { return }
            hear(message.substringAfter(':')) { answer -> frame.postMessage("$number:$answer") }
        }
    }
}
