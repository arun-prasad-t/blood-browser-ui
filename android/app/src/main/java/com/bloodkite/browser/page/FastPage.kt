package com.bloodkite.browser.page

import android.app.Activity
import android.app.AlertDialog
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.RectF
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Base64
import android.widget.EditText
import android.view.ViewGroup
import com.bloodkite.browser.addons.Addons
import com.bloodkite.browser.blood.Blood
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.Settings
import com.bloodkite.browser.core.SwitchReason
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.Executors
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.max

/** A page in the Blood engine. */
class FastPage(
    private val host: PageHost,
    private val activity: Activity,
    private val blood: Blood,
    private val settings: () -> Settings,
    private val context: String?,
    private val addons: Addons,
    private val tab: Long,
    private val private: Boolean,
) : Page, FastView.Source {
    override val engine = Engine.Fast
    override val view = FastView(activity, this)
    override var canGoBack = false
        private set
    override var canGoForward = false
        private set

    private val main = Handler(Looper.getMainLooper())
    private var target: Blood.Target? = null
    private var destroyed = false
    private var visible = true
    private var desktop = false

    /** Asked for before the engine was ready. */
    private var waitingUrl: String? = null
    private var waitingScroll = 0f

    /** Grows with every page, so that pictures of the last one are thrown away when they come late. */
    private var generation = 0
    private var looking = false
    private var lookAgain = false

    /** Where the page itself believes it is scrolled to. */
    private var pageX = 0f
    private var pageY = 0f

    /** The worlds of extensions in the main frame as it is now, with the number that the engine gave them. */
    private val worlds = HashMap<String, Int>()
    private val bound = HashSet<String>()

    /** What the engine calls the scripts that it was given for extensions. */
    private val scripts = ArrayList<String>()

    /** Grows when the scripts change, so that names that come late are for scripts that have to go. */
    private var scriptsAge = 0

    /** The host whose rules on what to block the engine has. */
    private var rulesFor: String? = null

    /** The pictures no longer show what the page looks like. */
    private var changed = true
    private var history: Pair<Int, List<Int>> = 0 to emptyList()

    init {
        view.layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    }

    /** An engine that says nothing is as good as a stopped one. */
    private val tooSlow = Runnable { if (!destroyed) host.onSwitchNeeded(SwitchReason.Crash) }

    private fun open() {
        if (target != null || destroyed) return
        main.postDelayed(tooSlow, START_TIMEOUT)
        blood.open(context, ::event) { made ->
            when {
                made == null -> {
                    main.removeCallbacks(tooSlow)
                    if (!destroyed) host.onSwitchNeeded(SwitchReason.Crash)
                }
                destroyed -> blood.close(made)
                else -> {
                    target = made
                    onResized()
                    send("Page.enable") { _, _ -> main.removeCallbacks(tooSlow) }
                    send("Emulation.setTouchEmulationEnabled", "enabled" to true)
                    sendAgent()
                    // The page says when it changed. Page.startScreencast would too, but it lays the page out again at
                    // the size of its pictures, and leaves it like that.
                    send("Runtime.enable")
                    send("Runtime.addBinding", "name" to TELL)
                    send("Page.addScriptToEvaluateOnNewDocument", "source" to SETUP)
                    send("Runtime.addBinding", "name" to NEEDS, "executionContextName" to WORLD)
                    send("Page.addScriptToEvaluateOnNewDocument", "source" to script("needs.js"), "worldName" to WORLD)
                    send("Page.addScriptToEvaluateOnNewDocument", "source" to script("hooks.js"))
                    addons.openFast(tab, private, ::command)
                    renewAddons()
                    waitingUrl?.let(::load)
                }
            }
        }
    }

    private fun script(name: String) = activity.assets.open(name).bufferedReader().use { it.readText() }

    // Pages that keep the engine busy

    /** When the page was asked whether it still answers, and hasn't. */
    private var pulseAt: Long? = null
    private var watchedUntil = 0L
    private var dialogOpen = false

    /** Asks the page every second for a while. Pages get stuck after they loaded something or were touched. */
    private fun watch() {
        val now = SystemClock.uptimeMillis()
        val running = now < watchedUntil || pulseAt != null
        watchedUntil = now + WATCHED_FOR
        if (!running) pulse.run()
    }

    private val pulse = object : Runnable {
        override fun run() {
            main.removeCallbacks(this)
            if (destroyed || target == null) return
            val now = SystemClock.uptimeMillis()
            val asked = pulseAt
            when {
                !visible || dialogOpen -> if (asked != null) pulseAt = now
                asked == null -> {
                    if (now >= watchedUntil) return
                    pulseAt = now
                    this@FastPage.run("0") { pulseAt = null }
                }
                now - asked >= PATIENCE -> {
                    pulseAt = null
                    watchedUntil = 0
                    return host.onSwitchNeeded(SwitchReason.Slow)
                }
            }
            main.postDelayed(this, 1000)
        }
    }

    private fun send(method: String, vararg params: Pair<String, Any>, answer: (JSONObject?, String?) -> Unit = { _, _ -> }) {
        val to = target ?: return answer(null, "not open")
        blood.send(method, JSONObject().apply { params.forEach { put(it.first, it.second) } }, to.session, answer)
    }

    private fun run(script: String, answer: (Any?) -> Unit = {}) =
        send("Runtime.evaluate", "expression" to script, "returnByValue" to true, "userGesture" to true) { r, _ ->
            answer(r?.optJSONObject("result")?.opt("value"))
        }

    override fun ask(script: String, answer: (String?) -> Unit) = run(script) { answer(it as? String) }

    private fun event(method: String, params: JSONObject) {
        if (destroyed) return
        if (method in TOLD || (holds && method in ENDS)) addons.devtools(tab, method, params)
        when (method) {
            "Page.frameNavigated" -> {
                val frame = params.getJSONObject("frame")
                if (frame.has("parentId")) return
                val url = frame.getString("url")
                if (url == "about:blank") return
                followRules(url)
                generation++
                pageX = 0f
                pageY = 0f
                watch()
                view.stopEditing()
                view.clear()
                host.onAddress(url)
                host.onProgress(60)
                readHistory()
            }
            "Page.navigatedWithinDocument" -> {
                if (params.optString("frameId") != target?.id) return
                host.onAddress(params.getString("url"))
                readHistory()
                look()
            }
            "Page.domContentEventFired" -> look()
            "Page.frameStartedLoading" -> if (params.optString("frameId") == target?.id) {
                watch()
                host.onProgress(15)
            }
            "Page.frameStoppedLoading" -> if (params.optString("frameId") == target?.id) {
                host.onProgress(100)
                watch()
                look()
            }
            // Pictures of a page that only scrolled are still good.
            "Runtime.bindingCalled" -> {
                val name = params.optString("name")
                if (name == NEEDS) needed(params.optString("payload"))
                else if (name == TELL) look(params.optString("payload") != "scroll")
                else if (name.startsWith(SEND)) hear(name.removePrefix(SEND), params.optInt("executionContextId"), params.optString("payload"))
            }
            "Runtime.executionContextCreated" -> {
                val made = params.getJSONObject("context")
                val about = made.optJSONObject("auxData")
                if (about?.optString("frameId") == target?.id && about?.optBoolean("isDefault") != true) worlds[made.optString("name")] = made.getInt("id")
            }
            "Runtime.executionContextDestroyed" -> worlds.values.remove(params.optInt("executionContextId"))
            "Runtime.executionContextsCleared" -> worlds.clear()
            "Page.javascriptDialogOpening" -> dialog(params)
            "Inspector.targetCrashed" -> {
                target?.let(blood::close)
                target = null
                host.onSwitchNeeded(SwitchReason.Crash)
            }
        }
    }

    private fun needed(said: String) {
        host.onSwitchNeeded(when (runCatching { JSONObject(said).optString("need") }.getOrNull()) {
            "password" -> SwitchReason.Password
            "media" -> SwitchReason.Media
            "graphics" -> SwitchReason.Graphics
            "check" -> SwitchReason.Check
            "blank" -> SwitchReason.Blank
            else -> return
        })
    }

    // Extensions

    /** Extensions see what the page loads. */
    private var holds = false

    private fun command(method: String, params: JSONObject) {
        if (method == "Fetch.enable") send("Network.enable")
        if (method.startsWith("Fetch.") && method.endsWith("able")) holds = method == "Fetch.enable"
        blood.send(method, params, (target ?: return).session) { _, _ -> }
    }

    override fun renewAddons() {
        if (target == null) return
        val age = ++scriptsAge
        scripts.forEach { send("Page.removeScriptToEvaluateOnNewDocument", "identifier" to it) }
        scripts.clear()
        val setup = addons.setup(private)
        for ((addon, world) in setup.worlds) if (bound.add(addon)) send("Runtime.addBinding", "name" to SEND + addon, "executionContextName" to world)
        for (script in setup.scripts) {
            val params = arrayListOf<Pair<String, Any>>("source" to script.source)
            script.world?.let { params += "worldName" to it }
            send("Page.addScriptToEvaluateOnNewDocument", *params.toTypedArray()) { made, _ ->
                val name = made?.optString("identifier") ?: return@send
                if (age == scriptsAge) scripts += name else send("Page.removeScriptToEvaluateOnNewDocument", "identifier" to name)
            }
        }
    }

    private fun followRules(url: String, always: Boolean = false) {
        val site = Address.host(url).orEmpty()
        if (site == rulesFor && !always) return
        rulesFor = site
        send("Network.setBlockedURLs", "urls" to addons.patterns(site, private))
    }

    override fun rulesChanged() {
        rulesFor?.let { followRules("https://$it/", true) }
    }

    /** A script of an extension said something: a number for the answer, a colon and a text. */
    private fun hear(addon: String, world: Int, said: String) {
        // The number becomes part of a script, and a page could try to imitate us.
        val number = said.substringBefore(':').toLongOrNull() ?: return
        addons.hear(addon, "content", tab, said.substringAfter(':'), world) { answer ->
            val script = "{const w=globalThis.__addonWaits,done=w?.all.get($number);w?.all.delete($number);done?.(${JSONObject.quote(answer)})}"
            // Styles of extensions don't show up as a change of the page.
            send("Runtime.evaluate", "expression" to script, "contextId" to world) { _, _ -> look() }
        }
    }

    override fun runAddon(addon: String, world: String?, script: String) {
        fun run(at: Int?) = send("Runtime.evaluate", *listOfNotNull("expression" to script, at?.let { "contextId" to it }).toTypedArray()) { _, _ -> look() }
        val known = worlds[world]
        if (world == null || known != null) return run(known)
        send("Page.createIsolatedWorld", "frameId" to (target?.id ?: return), "worldName" to world) { made, _ ->
            made?.optInt("executionContextId")?.takeIf { it != 0 }?.let { run(it) }
        }
    }

    /**
     * Reads what the page looks like now and draws it again. Changes come in bursts, so while one look is on its
     * way the next ones wait and become one.
     */
    private fun look(redraw: Boolean = true) {
        changed = changed || redraw
        if (looking) {
            lookAgain = true
            return
        }
        looking = true
        val seen = generation
        run(LOOK) { value ->
            main.postDelayed({
                looking = false
                if (lookAgain) {
                    lookAgain = false
                    if (visible) look(false)
                }
            }, LOOK_GAP)
            if (destroyed || seen != generation || value !is String) return@run
            if (changed) view.refresh()
            changed = false
            show(JSONObject(value))
        }
    }

    private fun show(page: JSONObject) {
        host.onTitle(page.getString("title"))
        view.pageColor = Color.rgb(page.getInt("r"), page.getInt("g"), page.getInt("b"))
        view.setPageSize(page.getDouble("w").toFloat().coerceAtMost(MAX_WIDTH), page.getDouble("h").toFloat())
        val y = page.getDouble("y").toFloat()
        val x = page.getDouble("x").toFloat()
        // The page scrolled itself, to an anchor for example.
        if (abs(y - pageY) > 2 || abs(x - pageX) > 2) view.scrollToCss(x, y)
        pageX = x
        pageY = y
        if (waitingScroll > 0 && page.getDouble("h") > waitingScroll) {
            view.scrollToCss(0f, waitingScroll)
            waitingScroll = 0f
            syncScroll()
        }
    }

    override fun wantTile(index: Int) {
        val seen = generation
        val top = index * FastView.TILE
        val height = minOf(FastView.TILE, view.pageHeight - top)
        val width = max(view.pageWidth, view.cssWidth)
        if (height <= 0 || width <= 0) return view.setTile(index, null)
        val clip = JSONObject().put("x", 0).put("y", top.toDouble()).put("width", ceil(width).toDouble())
            .put("height", ceil(height).toDouble()).put("scale", 1)
        send("Page.captureScreenshot", "format" to "webp", "quality" to 100, "captureBeyondViewport" to true, "clip" to clip) { r, _ ->
            val data = r?.optString("data").orEmpty()
            if (destroyed || data.isEmpty()) return@send view.setTile(index, null)
            decoder.execute {
                val bytes = Base64.decode(data, Base64.DEFAULT)
                val bitmap = runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size) }.getOrNull()
                main.post { if (destroyed || seen != generation) bitmap?.recycle() else view.setTile(index, bitmap) }
            }
        }
    }

    // Scrolling and touching

    private var syncing = false

    private val sync = Runnable { syncScroll() }

    /** Lets the page know where it is, so that pictures further down get loaded. */
    private fun syncScroll(done: () -> Unit = {}) {
        run("window.scrollTo(${view.cssX},${view.cssY});scrollX+','+scrollY") { at ->
            (at as? String)?.split(',')?.let {
                pageX = it[0].toFloatOrNull() ?: 0f
                pageY = it[1].toFloatOrNull() ?: 0f
            }
            done()
        }
    }

    override fun onScrolled(settled: Boolean) {
        if (settled) {
            main.removeCallbacks(sync)
            syncing = false
            if (abs(view.cssY - pageY) > 1 || abs(view.cssX - pageX) > 1) syncScroll()
        } else if (!syncing) {
            syncing = true
            main.postDelayed({ syncing = false; syncScroll() }, 200)
        }
    }

    override fun onDrag(x: Float, y: Float, dx: Float, dy: Float) =
        send("Input.dispatchMouseEvent", "type" to "mouseWheel", "x" to x, "y" to y, "deltaX" to dx, "deltaY" to dy)

    /** When someone last tapped on the page. */
    var tappedAt = Long.MIN_VALUE / 2
        private set

    override fun onTap(x: Float, y: Float) = syncScroll {
        tappedAt = SystemClock.elapsedRealtime()
        watch()
        val px = x - pageX
        val py = y - pageY
        send("Input.dispatchMouseEvent", "type" to "mouseMoved", "x" to px, "y" to py)
        for (type in listOf("mousePressed", "mouseReleased")) {
            send("Input.dispatchMouseEvent", "type" to type, "x" to px, "y" to py, "button" to "left", "clickCount" to 1)
        }
        run(FOCUSED) { value ->
            val field = (value as? String)?.takeIf { it.isNotEmpty() }?.let(::JSONObject)
            when (field?.optString("kind")) {
                "text" -> view.startEditing(field.optString("type"))
                "select" -> choose(field)
                else -> view.stopEditing()
            }
            look()
        }
    }

    /** The engine draws no list for `<select>`, so the phone shows one. */
    private fun choose(field: JSONObject) {
        val options = field.getJSONArray("options").let { a -> Array(a.length()) { a.getString(it) } }
        AlertDialog.Builder(activity).setSingleChoiceItems(options, field.getInt("selected")) { dialog, i ->
            dialog.dismiss()
            run("(()=>{const s=document.activeElement;s.selectedIndex=$i;for(const t of ['input','change'])s.dispatchEvent(new Event(t,{bubbles:true}))})()") { look() }
        }.setOnCancelListener { run("document.activeElement.blur()") }.show()
    }

    override fun onHold(x: Float, y: Float) = syncScroll {
        run("(()=>{const e=document.elementFromPoint(${x - pageX},${y - pageY});if(!e)return'';const a=e.closest('a[href]'),i=e.closest('img');" +
            "return JSON.stringify({link:a?a.href:'',image:i?i.currentSrc||i.src:''})})()") { value ->
            val hit = (value as? String)?.takeIf { it.isNotEmpty() }?.let(::JSONObject) ?: return@run
            val held = Held(hit.optString("link").ifEmpty { null }, hit.optString("image").ifEmpty { null })
            if (held.link != null || held.image != null) host.onHeld(held)
        }
    }

    override fun onType(text: String) = send("Input.insertText", "text" to text) { _, _ -> look() }

    override fun onKey(key: String, code: Int, text: String?) {
        val base = arrayOf<Pair<String, Any>>("key" to key, "code" to key, "windowsVirtualKeyCode" to code)
        if (text == null) send("Input.dispatchKeyEvent", "type" to "rawKeyDown", *base)
        else send("Input.dispatchKeyEvent", "type" to "keyDown", "text" to text, *base)
        send("Input.dispatchKeyEvent", "type" to "keyUp", *base) { _, _ -> look() }
    }

    private fun dialog(params: JSONObject) {
        val type = params.optString("type")
        val input = if (type == "prompt") EditText(activity).apply { setText(params.optString("defaultPrompt")) } else null
        dialogOpen = true
        fun answer(yes: Boolean) {
            dialogOpen = false
            if (pulseAt != null) pulseAt = SystemClock.uptimeMillis()
            send("Page.handleJavaScriptDialog", "accept" to yes, "promptText" to input?.text.toString())
        }
        AlertDialog.Builder(activity).setTitle(Address.display(params.optString("url"))).setMessage(params.optString("message")).setView(input)
            .setPositiveButton(android.R.string.ok) { _, _ -> answer(true) }
            .setOnCancelListener { answer(type == "alert") }
            .apply { if (type != "alert") setNegativeButton(android.R.string.cancel) { _, _ -> answer(false) } }.show()
    }

    // Moving between pages

    override fun load(url: String) {
        waitingUrl = url
        host.onProgress(10)
        if (target == null) return open()
        waitingUrl = null
        followRules(url)
        send("Page.navigate", "url" to url) { r, error ->
            val problem = r?.optString("errorText").orEmpty().ifEmpty { error.orEmpty() }
            if (destroyed || problem.isEmpty() || r?.optBoolean("isDownload") == true || problem == "net::ERR_ABORTED") return@send
            host.onProgress(100)
            host.onFailure(url, when {
                "NAME_NOT_RESOLVED" in problem || "PROXY" in problem || "TUNNEL" in problem -> Failure.NotFound
                "CERT" in problem || "SSL" in problem -> Failure.Insecure
                else -> Failure.Other
            }, problem.removePrefix("net::"))
        }
    }

    private fun readHistory() = send("Page.getNavigationHistory") { r, _ ->
        val entries = r?.optJSONArray("entries") ?: return@send
        // The empty page each tab starts with is not a place to go back to.
        val ids = (0 until entries.length()).map(entries::getJSONObject)
        val at = r.getInt("currentIndex")
        history = at to ids.map { it.getInt("id") }
        canGoBack = at > 0 && ids[at - 1].optString("url") != "about:blank"
        canGoForward = at < ids.lastIndex
        host.onNavigationChanged()
    }

    private fun move(by: Int) {
        val id = history.second.getOrNull(history.first + by) ?: return
        send("Page.navigateToHistoryEntry", "entryId" to id)
    }

    override fun back() = move(-1)
    override fun forward() = move(1)
    override fun reload() = send("Page.reload")
    override fun stop() = send("Page.stopLoading")

    // Find on this page

    override fun find(text: String) {
        if (text.isEmpty()) return showFound(JSONArray())
        run("($FIND)(${JSONObject.quote(text)})") { value -> showFound(JSONArray(value as? String ?: "[]")) }
    }

    private fun showFound(found: JSONArray) {
        view.marks = (0 until found.length()).map { i ->
            val r = found.getJSONArray(i)
            RectF(r.getDouble(0).toFloat(), r.getDouble(1).toFloat(), r.getDouble(2).toFloat(), r.getDouble(3).toFloat())
        }
        view.currentMark = view.marks.indexOfFirst { it.top >= view.cssY }.takeIf { it >= 0 } ?: if (view.marks.isEmpty()) -1 else 0
        toMark()
    }

    override fun findNext(forward: Boolean) {
        val n = view.marks.size
        if (n == 0) return
        view.currentMark = (view.currentMark + (if (forward) 1 else n - 1)) % n
        toMark()
    }

    private fun toMark() {
        host.onFound(view.currentMark + 1, view.marks.size)
        view.marks.getOrNull(view.currentMark)?.let {
            if (it.top < view.cssY || it.bottom > view.cssY + view.cssHeight) view.scrollToCss(0f, it.top - view.cssHeight / 3, true)
        }
        view.invalidate()
    }

    // Size, sleep and the end

    override fun onResized() {
        if (target == null || view.width == 0) return
        val density = activity.resources.displayMetrics.density
        // Bigger text means fewer, bigger CSS pixels, so the page is laid out again to fit.
        view.scale = density * settings().textPercent / 100f
        val width = if (desktop) DESKTOP_WIDTH else (view.width / view.scale).toInt()
        if (desktop) view.scale = view.width / DESKTOP_WIDTH.toFloat()
        send("Emulation.setDeviceMetricsOverride", "width" to width, "height" to max(1, (view.height / view.scale).toInt()),
            "deviceScaleFactor" to view.scale.toDouble(), "mobile" to !desktop) { _, _ -> look() }
    }

    override fun setDesktop(on: Boolean) {
        desktop = on
        sendAgent()
        onResized()
        reload()
    }

    private fun sendAgent() = send("Emulation.setUserAgentOverride",
        "userAgent" to "Mozilla/5.0 (${if (desktop) "X11; Linux x86_64" else "Linux; Android 10; K"}) AppleWebKit/537.36 " +
            "(KHTML, like Gecko) Chrome/151.0.0.0 ${if (desktop) "" else "Mobile "}Safari/537.36 blood-browser/0.1",
        "platform" to if (desktop) "Linux" else "Android")

    override fun save() = Bundle().apply {
        putFloat("scroll", view.cssY)
        putBoolean("desktop", desktop)
    }

    /** The engine keeps nothing for a page that is gone, so only the place on it comes back. */
    override fun restore(state: Bundle): Boolean {
        waitingScroll = state.getFloat("scroll")
        desktop = state.getBoolean("desktop")
        return false
    }

    override fun shown() {
        visible = true
        look()
    }

    override fun hidden() {
        visible = false
        view.stopEditing()
        // Pictures are the bulk of a page's memory here, and quick to draw again.
        val at = view.cssX to view.cssY
        view.clear()
        view.scrollToCss(at.first, at.second)
    }

    override fun applySettings() = onResized()

    override fun destroy() {
        addons.pageGone(tab)
        destroyed = true
        view.stopEditing()
        view.clear()
        (view.parent as? ViewGroup)?.removeView(view)
        target?.let(blood::close)
        target = null
    }

    private companion object {
        /** What the page calls to say that it changed. */
        const val TELL = "__bloodkiteChanged"

        /** What extensions hear of, and what else if they look at requests. */
        val TOLD = setOf("Page.frameAttached", "Page.frameNavigated", "Page.frameDetached", "Runtime.executionContextCreated",
            "Runtime.executionContextDestroyed", "Runtime.executionContextsCleared", "Fetch.requestPaused")
        val ENDS = setOf("Network.requestServedFromCache", "Network.responseReceived", "Network.loadingFinished", "Network.loadingFailed")

        /** What scripts of extensions call, with the extension after it: `BINDING` in `crates/extensions/src/devtools.rs`. */
        const val SEND = "addonSend-"

        /** What `needs.js` calls, and the world it has to itself. */
        const val NEEDS = "appTell"
        const val WORLD = "app"
        const val WATCHED_FOR = 20_000L

        /** Blood ends a script after about five seconds and leaves the page half done, so this is a good deal shorter. */
        const val PATIENCE = 3000L
        const val DESKTOP_WIDTH = 980
        const val MAX_WIDTH = 1600f
        const val LOOK_GAP = 120L
        const val START_TIMEOUT = 15_000L
        val decoder = Executors.newSingleThreadExecutor { Thread(it, "tiles").apply { isDaemon = true } }

        /**
         * Tiles are drawn once for the whole page, so a bar fixed to the screen would be drawn into the middle of
         * it. Bars stay at their place in the page instead and scroll away with it.
         */
        const val SETUP = """(()=>{const d=document,say=window.$TELL||(()=>{});delete window.$TELL;
            let waiting=false,again=false,moving=false,drawing=false;
            const tell=()=>{if(waiting){again=true;return}waiting=true;say('change');setTimeout(()=>{waiting=false;if(again){again=false;tell()}},100)};
            const move=()=>{tell();moving=d.getAnimations().some(a=>a.playState==='running');if(moving)setTimeout(move,250)};
            const change=()=>{tell();if(!drawing&&d.querySelector('canvas,img[src*=".gif"]')){drawing=true;setInterval(tell,500)}};
            const watch=n=>new MutationObserver(change).observe(n,{subtree:true,childList:true,attributes:true,characterData:true});
            watch(d);const attach=Element.prototype.attachShadow;
            Element.prototype.attachShadow=function attachShadow(o){const r=attach.call(this,o);watch(r);return r};
            for(const t of ['load','input','change','focusin','focusout','toggle'])addEventListener(t,change,true);
            for(const t of ['animationstart','transitionrun'])addEventListener(t,()=>{if(!moving)move()},true);
            addEventListener('scroll',()=>say('scroll'),true);
            if(top!==self)return;const fix=()=>{for(const e of document.querySelectorAll('body *')){
            const p=getComputedStyle(e).position;if(p==='fixed')e.style.setProperty('position','absolute','important');
            else if(p==='sticky')e.style.setProperty('position','relative','important')}};
            addEventListener('DOMContentLoaded',fix);addEventListener('load',fix)})()"""

        const val LOOK = """(()=>{const d=document,r=d.documentElement,b=d.body||r;
            const rgb=e=>{const m=getComputedStyle(e).backgroundColor.match(/[\d.]+/g)||[];return m.length>3&&+m[3]===0?null:m.slice(0,3).map(Number)};
            const c=rgb(b)||rgb(r)||[255,255,255];
            return JSON.stringify({title:d.title,x:scrollX,y:scrollY,
            w:Math.max(r.scrollWidth,innerWidth),h:Math.max(r.scrollHeight,innerHeight),r:c[0]|0,g:c[1]|0,b:c[2]|0})})()"""

        const val FOCUSED = """(()=>{const e=document.activeElement;if(!e)return'';
            if(e.tagName==='SELECT'&&!e.disabled)return JSON.stringify({kind:'select',selected:e.selectedIndex,options:[...e.options].map(o=>o.label||o.text)});
            if(e.isContentEditable||e.tagName==='TEXTAREA')return JSON.stringify({kind:'text',type:'textarea'});
            if(e.tagName==='INPUT'&&!/^(button|submit|reset|checkbox|radio|file|image|range|color|hidden)$/.test(e.type)&&!e.readOnly&&!e.disabled)
            return JSON.stringify({kind:'text',type:e.type});return''})()"""

        /** Every place the text is found, at most 500, as [left, top, right, bottom]. */
        const val FIND = """function(q){const out=[],n=q.toLowerCase(),w=document.createTreeWalker(document.body,4);let t;
            while((t=w.nextNode())&&out.length<500){const p=t.parentElement;if(!p||/^(SCRIPT|STYLE|NOSCRIPT)$/.test(p.tagName))continue;
            const s=t.data.toLowerCase();if(s.length!==t.data.length)continue;let i=-1;while((i=s.indexOf(n,i+1))>=0&&out.length<500){const g=document.createRange();
            g.setStart(t,i);g.setEnd(t,i+n.length);const b=g.getBoundingClientRect();
            if(b.width>0)out.push([b.left+scrollX,b.top+scrollY,b.right+scrollX,b.bottom+scrollY])}}return JSON.stringify(out)}"""
    }
}
