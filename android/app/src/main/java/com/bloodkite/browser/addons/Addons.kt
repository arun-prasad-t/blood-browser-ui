package com.bloodkite.browser.addons

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import com.bloodkite.browser.core.Store
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File
import java.util.Locale
import java.util.concurrent.Executors

/**
 * Extensions: ours, and those of other developers. What they may do and what they are told is decided in Rust
 * ([Native]); this carries messages between it and the pages, and shows or runs the extensions' own pages.
 * Used on the main thread, except for [serve] and [blocks].
 */
class Addons(private val context: Context, private val store: Store) {
    /** What only the browser's window can do. */
    interface App {
        /** The open tabs, as the Rust side reads them. */
        fun addonTabs(): JSONArray
        fun act(action: JSONObject)
    }

    /** What a page needs before it loads, so that extensions work in it. */
    class Setup(
        /** Extensions and the names of the worlds their scripts live in. */
        val worlds: List<Pair<String, String>>,
        val scripts: List<Script>,
    )

    /** [world] is null for a script that runs among the page's own. */
    class Script(val addon: String, val world: String?, val source: String)

    private val main = Handler(Looper.getMainLooper())
    private val network = Executors.newCachedThreadPool { Thread(it, "addon-fetch").apply { isDaemon = true } }
    private val library = Library(store)

    /** 0 if extensions can't run here at all. */
    private val at: Long = runCatching {
        Native.open(File(context.filesDir, "addons").path, platform().toString(), store.settings.blockAds)
    }.onFailure { Log.e(TAG, "Extensions can't run", it) }.getOrDefault(0)

    private val answers = HashMap<Long, (String) -> Unit>()
    private var lastAnswer = 0L
    private val backgrounds = HashMap<String, WebView>()
    private val setups = HashMap<Boolean, Setup>()

    /** The tabs changed since the Rust side last heard of them. */
    private var stale = true
    private var known: List<Addon>? = null

    /** Actions wait here while there is no window. */
    private val waiting = ArrayList<JSONObject>()

    var app: App? = null
        set(value) {
            field = value
            if (value == null) return
            stale = true
            val late = waiting.toList()
            waiting.clear()
            late.forEach(value::act)
        }

    private fun platform() = JSONObject().put("os", "android")
        .put("arch", when (Build.SUPPORTED_ABIS.first()) { "arm64-v8a" -> "aarch64"; "armeabi-v7a" -> "arm"; "x86_64" -> "x86-64"; else -> "x86-32" })
        .put("name", "Bloodkite").put("version", context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty())
        .put("language", Locale.getDefault().toLanguageTag()).put("send", "").put("origin", ORIGIN)

    /** Asks the Rust side for something, and does what it wants in return. Null if that went wrong. */
    fun call(what: String, vararg args: Pair<String, Any?>): Any? =
        runCatching { ask(what, *args) }.onFailure { Log.w(TAG, "$what: ${it.message}") }.getOrNull()

    /** The same, but throws what went wrong. */
    private fun ask(what: String, vararg args: Pair<String, Any?>): Any? {
        if (at == 0L) return null
        if (stale && what != "tabs") app?.let {
            stale = false
            call("tabs", "tabs" to it.addonTabs())
        }
        val asked = JSONObject().apply { args.forEach { (name, value) -> put(name, value ?: JSONObject.NULL) } }
        val answer = JSONObject(Native.call(at, what, asked.toString()))
        known = null
        val actions = answer.getJSONArray("actions").objects()
        for (action in actions) {
            if (action.getString("do") == "reply") answers.remove(action.getLong("reply"))?.invoke(action.getString("text"))
            // Later, since whoever called may be in the middle of something.
            else main.post { perform(action) }
        }
        if (what != "tick") soon(100)
        answer.text("x")?.let { throw IllegalStateException(it) }
        return answer.opt("v").takeIf { it != JSONObject.NULL }
    }

    /** Alarms, and background pages that have nothing to do any more. */
    private val tick = Runnable { (call("tick") as? Number)?.let { soon(it.toLong()) } }

    private fun soon(after: Long) {
        main.removeCallbacks(tick)
        main.postDelayed(tick, after)
    }

    private fun perform(action: JSONObject) {
        when (action.getString("do")) {
            "startBackground" -> {
                val addon = action.getString("addon")
                backgrounds.remove(addon)?.destroy()
                runCatching { view(context, addon, "background") {} }.onSuccess {
                    backgrounds[addon] = it
                    it.loadUrl(action.getString("url"))
                }.onFailure {
                    Log.e(TAG, "An extension didn't start", it)
                    call("backgroundGone", "addon" to addon)
                }
            }
            "stopBackground" -> backgrounds.remove(action.getString("addon"))?.destroy()
            "fetch" -> network.execute {
                val result = runCatching { Http.load(action) }
                main.post {
                    call("fetched", "addon" to action.getString("addon"), "reply" to action.getLong("reply"), "value" to result.getOrNull(),
                        "error" to result.exceptionOrNull()?.let { "NetworkError: ${it.message}" })
                }
            }
            "ask" -> {
                val result = runCatching { library.ask(action.getString("method"), action.getJSONArray("args")) }
                call("answer", "reply" to action.getLong("reply"), "value" to result.getOrNull(), "error" to result.exceptionOrNull()?.message)
            }
            else -> {
                if (action.getString("do") == "scriptsChanged") setups.clear()
                app?.act(action) ?: waiting.add(action)
            }
        }
    }

    // The lists of the app

    val works get() = at != 0L

    fun list(): List<Addon> = known ?: (call("list") as? JSONArray)?.objects()?.map(::Addon).orEmpty().also { known = it }

    fun adBlocker(): Addon? = list().find { it.id == AD_BLOCKER }

    fun enable(addon: Addon, on: Boolean) = call("enable", "addon" to addon.uuid, "on" to on)
    fun allowPrivate(addon: Addon, on: Boolean) = call("allowPrivate", "addon" to addon.uuid, "on" to on)
    fun remove(addon: Addon) = call("remove", "addon" to addon.uuid)
    fun press(addon: Addon) = call("press", "addon" to addon.uuid)
    fun pressMenu(addon: Addon, item: Addon.Item) = call("pressMenu", "addon" to addon.uuid, "id" to item.id)

    /** Reads a packed extension. Nothing of it runs before [decide]. */
    fun offer(file: File): Offer = (ask("offer", "path" to file.path) as? JSONObject ?: error("Extensions can’t run on this phone."))
        .let { Offer(it.getLong("number"), it.getJSONObject("offer")) }

    fun decide(offer: Offer, yes: Boolean) = ask("decide", "number" to offer.number, "yes" to yes)

    // Pages

    /** The open tabs are not what they were. The Rust side hears of it in a moment, or before anything else. */
    fun tabsChanged() {
        if (at == 0L || stale) return
        stale = true
        main.post { if (stale && app != null) call("list") }
    }

    /** The extension whose own page [url] is. */
    fun owner(url: String): String? = if (isOwn(url)) call("owner", "url" to url) as? String else null

    fun setup(private: Boolean): Setup = setups.getOrPut(private) {
        val o = call("page", "private" to private) as? JSONObject ?: return@getOrPut Setup(emptyList(), emptyList())
        val worlds = o.getJSONArray("worlds").let { list -> (0 until list.length()).map { list.getJSONArray(it).strings() }.map { it[0] to it[1] } }
        Setup(worlds, o.getJSONArray("scripts").objects().map { Script(it.getString("addon"), it.text("world"), it.getString("source")) })
    }

    /** Addresses with wildcards that a page of the host [page] must not load, for the Blood engine. */
    fun patterns(page: String, private: Boolean): JSONArray = call("patterns", "page" to page, "private" to private) as? JSONArray ?: JSONArray()

    fun blocks(url: String, page: String, private: Boolean): Boolean = at != 0L && Native.blocks(at, url, page, private)

    /** A script said [text]. [respond] gets the answer, now or later. */
    fun hear(addon: String, kind: String, tab: Long?, text: String, respond: (String) -> Unit) {
        val reply = ++lastAnswer
        answers[reply] = respond
        call("message", "addon" to addon, "kind" to kind, "tab" to tab, "text" to text, "reply" to reply)
    }

    /** The page of a tab is gone, with everything that ran in it. */
    fun pageGone(tab: Long) = call("tabGone", "tab" to tab)

    fun popupGone(addon: String) = call("popupGone", "addon" to addon)

    /** A file of an extension if [url] asks for one. [own] is the extension whose page asks, and [kind] which page. */
    fun serve(url: Uri, own: String?, kind: String): WebResourceResponse? {
        val addon = url.host?.takeIf { it.startsWith(HOST) }?.removePrefix(HOST) ?: return null
        val found = if (at == 0L) null else Native.resource(at, addon, url.encodedPath.orEmpty(), if (own == addon) kind else "")
        val end = found?.indexOf('\n'.code.toByte()) ?: return blocked()
        val about = JSONObject(String(found, 0, end))
        val headers = HashMap<String, String>()
        about.text("csp")?.let { headers["Content-Security-Policy"] = it }
        // Fonts and modules that a web page may load need this too.
        if (own != addon) headers["Access-Control-Allow-Origin"] = "*"
        val status = about.getInt("status")
        return WebResourceResponse(about.getString("mime"), "utf-8", status, if (status == 200) "OK" else "Not Found", headers,
            ByteArrayInputStream(found, end + 1, found.size - end - 1))
    }

    /** A view for an extension's pop-up or background page. [onLink] gets addresses that aren't the extension's own. */
    @SuppressLint("SetJavaScriptEnabled")
    fun view(from: Context, addon: String, kind: String, onLink: (String) -> Unit): WebView {
        val view = WebView(from)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) = serve(request.url, addon, kind)

            /** A web page in this view would get the extension's rights. */
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val url = request.url.toString()
                if (url.startsWith("$ORIGIN$addon/")) return false
                if (request.isForMainFrame) onLink(url)
                return request.isForMainFrame
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                main.post { if (kind == "background") call("backgroundGone", "addon" to addon) else call("popupGone", "addon" to addon) }
                return true
            }
        }
        Channel.own(view, addon) { text, respond -> hear(addon, kind, null, text, respond) }
        return view
    }

    init {
        // Extensions with something to do at the start have asked for it by now.
        if (at != 0L) call("list")
    }

    companion object {
        private const val TAG = "Addons"
        private const val HOST = "moz-extension."
        private const val AD_BLOCKER = "ad-blocker@bloodkite"

        /** The engine only has all its features on secure pages, so extensions get addresses that look like it. */
        const val ORIGIN = "https://$HOST"

        fun isOwn(url: String) = url.startsWith(ORIGIN)

        /** The answer to a request that isn't let through. */
        fun blocked() = WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
    }
}
