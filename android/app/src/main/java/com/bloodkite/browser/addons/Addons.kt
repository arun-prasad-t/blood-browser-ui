package com.bloodkite.browser.addons

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.util.Log
import android.webkit.CookieManager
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
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Extensions: ours, and those of other developers. What they may do and what they are told is decided in Rust
 * ([Native]); this carries messages between it and the pages, and shows or runs the extensions' own pages.
 * Used on the main thread, except for [serve], [blocks] and [judge].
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
    val collection = Collection(this, network, context.cacheDir)

    /** 0 if extensions can't run here at all. */
    private val at: Long = runCatching {
        Native.open(File(context.filesDir, "addons").path, platform().toString(), store.settings.blockAds)
    }.onFailure { Log.e(TAG, "Extensions can't run", it) }.getOrDefault(0)

    private val answers = HashMap<Long, (String) -> Unit>()
    private var lastAnswer = 0L
    private val backgrounds = HashMap<String, WebView>()
    private val setups = HashMap<Boolean, Setup>()

    /** How pages in the Blood engine get commands, by tab. Requests wait for them, so they are sent at once. */
    private val doors = HashMap<Long, (String, JSONObject) -> Unit>()
    private val verdicts = HashMap<Long, (JSONObject) -> Unit>()

    /** An extension wants to see what pages load. Read for every request of every page. */
    @Volatile private var watching = false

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
    internal fun ask(what: String, vararg args: Pair<String, Any?>): Any? {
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
            when (action.getString("do")) {
                "reply" -> answers.remove(action.getLong("reply"))?.invoke(action.getString("text"))
                "devTools" -> doors[action.getLong("tab")]?.invoke(action.getString("method"), action.getJSONObject("params"))
                "verdict" -> verdicts.remove(action.getLong("reply"))?.invoke(action.getJSONObject("verdict"))
                "watch" -> watching = action.getBoolean("on")
                "blocked" -> Unit
                // Later, since whoever called may be in the middle of something.
                else -> main.post { perform(action) }
            }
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

    /** Reads a packed extension, which can be [entry] of Mozilla's collection. Nothing of it runs before [decide]. */
    fun offer(file: File, entry: JSONObject? = null): Offer = (ask("offer", "path" to file.path, "entry" to entry) as? JSONObject ?: error("Extensions can’t run on this phone."))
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

    /** A page in the Blood engine is there and has loaded nothing yet. Extensions send it commands through [door]. */
    fun openFast(tab: Long, private: Boolean, door: (String, JSONObject) -> Unit) {
        doors[tab] = door
        val first = call("devtoolsOpen", "tab" to tab, "private" to private) as? JSONArray ?: return
        for (i in 0 until first.length()) door(first.getJSONArray(i).getString(0), first.getJSONArray(i).getJSONObject(1))
    }

    /** The engine of such a page said something that extensions may want to know. */
    fun devtools(tab: Long, method: String, params: JSONObject) = call("devtools", "tab" to tab, "method" to method, "params" to params)

    /**
     * What a page in Android's own engine gets for [request], if extensions have a say in it, or null to let it load.
     * [page] is the page's address, and [move] takes the whole page elsewhere. Waits, so never call this on the main thread.
     */
    fun judge(tab: Long, private: Boolean, page: String, request: WebResourceRequest, move: (String) -> Unit): WebResourceResponse? {
        if (!watching) return null
        val said = ArrayBlockingQueue<JSONObject>(1)
        val url = request.url.toString()
        main.post {
            val reply = ++lastAnswer
            verdicts[reply] = { said.offer(it) }
            val headers = JSONArray(request.requestHeaders.orEmpty().map { (name, value) -> JSONArray(listOf(name, value)) })
            call("request", "tab" to tab, "private" to private, "page" to page, "url" to url, "method" to request.method, "headers" to headers,
                "main" to request.isForMainFrame, "reply" to reply)
        }
        val verdict = said.poll(PATIENCE, TimeUnit.SECONDS) ?: return null
        return when (verdict.getString("is")) {
            "cancel" -> blocked()
            "instead" -> WebResourceResponse(verdict.getString("mime").substringBefore(';'), "utf-8", 200, "OK", mapOf("Access-Control-Allow-Origin" to "*"),
                ByteArrayInputStream(Base64.decode(verdict.getString("body"), Base64.DEFAULT)))
            "redirect" -> {
                val to = verdict.getString("url")
                // This engine takes no answer that leads elsewhere, so a page starts anew and the rest is loaded here.
                if (request.isForMainFrame) {
                    main.post { move(to) }
                    WebResourceResponse("text/html", "utf-8", ByteArrayInputStream(ByteArray(0)))
                } else if (request.method != "GET") null
                else runCatching { Http.open(to, request.requestHeaders.orEmpty(), if (private) null else CookieManager.getInstance().getCookie(to)) }.getOrNull()
            }
            else -> null
        }
    }

    /**
     * A script said [text]. [respond] gets the answer, now or later. [context] is where the script runs, if the engine
     * has a number for that.
     */
    fun hear(addon: String, kind: String, tab: Long?, text: String, context: Int?, respond: (String) -> Unit) {
        val reply = ++lastAnswer
        answers[reply] = respond
        call("message", "addon" to addon, "kind" to kind, "tab" to tab, "text" to text, "context" to context, "reply" to reply)
    }

    /** The page of a tab is gone, with everything that ran in it. */
    fun pageGone(tab: Long) {
        doors.remove(tab)
        call("tabGone", "tab" to tab)
    }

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
        Channel.own(view, addon) { text, respond -> hear(addon, kind, null, text, null, respond) }
        return view
    }

    init {
        // Extensions with something to do at the start have asked for it by now.
        if (at != 0L) call("list")
    }

    companion object {
        private const val TAG = "Addons"
        private const val HOST = "moz-extension."

        /** Seconds that a request waits. The Rust side gives up a little sooner, unless this side is stuck. */
        private const val PATIENCE = 12L
        private const val AD_BLOCKER = "ad-blocker@bloodkite"

        /** The engine only has all its features on secure pages, so extensions get addresses that look like it. */
        const val ORIGIN = "https://$HOST"

        fun isOwn(url: String) = url.startsWith(ORIGIN)

        /** The answer to a request that isn't let through. */
        fun blocked() = WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
    }
}
