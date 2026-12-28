package com.bloodkite.browser

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.media.session.MediaController
import android.media.session.MediaSession
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import androidx.webkit.WebViewFeature
import com.bloodkite.browser.addons.Channel
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.page.FastView
import com.bloodkite.browser.page.FullPage
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import java.io.File
import java.net.HttpURLConnection
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.URL
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlin.concurrent.thread

/** Uses the app the way a person does, on pages this test serves itself. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class BrowserTest {
    private val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val app get() = context.applicationContext as App

    /** Query strings of the pages asked for, by path. Pages report what happened to them this way. */
    private val asked = ConcurrentHashMap<String, String>()

    /** Everything asked for, as it came. Requests sent right after each other can arrive in another order. */
    private val requests = CopyOnWriteArrayList<String>()

    /** Paths that the Blood engine asked for. */
    private val fromBlood = CopyOnWriteArrayList<String>()

    private val pages = mapOf(
        "/one" to """<title>Page one</title><h1>First page</h1><p>needle in a haystack, another needle</p><a href="/two">Go to two</a>""",
        "/two" to "<title>Page two</title><h1>Second page</h1>",
        "/nap" to "<title>Nap page</title><h1>Good morning</h1>",
        "/kept" to "<title>Kept page</title><h1>Still here</h1>",
        "/ads" to "<title>Page with ads</title><h1>News</h1><script>addEventListener('load',()=>fetch('/loaded'))</script><script src='http://ADS/ad.js'></script>",
        "/addon" to "<title>Extension page</title><h1>Plain page</h1><script>document.documentElement.dataset.sees=typeof window.browser+' '+typeof window.bloodkiteChannel</script>",
        "/bright" to """<title>Bright page</title><style>body{background:#fff;color:#000}</style><h1>News</h1><script src="https://www.google-analytics.com/analytics.js"></script>
            <script>setInterval(()=>fetch('/seen?'+[getComputedStyle(document.body).color,typeof ga,typeof gaplugins].join('|')),1000)</script>""",
        "/stop" to "open", "/from" to "open", "/file" to "open", "/to" to "moved",
        "/files" to "<title>Files page</title><a href='/notes.bin' style='font-size:40px'>Get notes</a>",
        "/form" to """<title>Form page</title><style>input,button,a{font-size:24px;display:block;margin:16px 0;width:90%}</style><h1>Form</h1>
            <input id=i placeholder=Name oninput="fetch('/typed?'+encodeURIComponent(this.value))">
            <button onclick="this.textContent='Pressed';fetch('/pressed?yes');setTimeout(()=>fetch('/height?'+this.offsetHeight),500)">Press</button><a href="/two">Go to two</a>${"<p>line of text</p>".repeat(80)}<h2>The end</h2>""",
        "/password" to "<title>Sign in page</title><h1>Sign in</h1><input type=password>",
        "/video" to "<title>Video page</title><h1>Film</h1><video controls width=300 height=200 src=/none.mp4></video>",
        "/basket" to "<title>Basket</title><h1>Basket</h1><video controls width=300 height=200 src=/none.mp4></video><script>document.title='Basket '+(/basket=1/.test(document.cookie)?'kept':'lost')</script>",
        "/pick" to "<title>Pick page</title><style>a{display:block;height:100vh}</style><a href=/watch>Watch</a>",
        "/watch" to """<title>Watch page</title><h1>Film</h1><div id=d></div><script>
            document.getElementById('d').attachShadow({mode:'open'}).innerHTML='<div><video controls autoplay playsinline width=300 height=200 src=/red.webm></video></div>';
            const v=document.getElementById('d').shadowRoot.querySelector('video');
            if(!/blood/.test(navigator.userAgent))setInterval(()=>fetch('/state?'+[v.paused?'paused':'playing','page',v.currentTime.toFixed(1)]),300)</script>""",
        "/robot" to "<title>Robot page</title><h1>Are you a robot?</h1>",
        "/blank" to "<title>Blank page</title><div></div>",
        "/busy" to "<title>Busy page</title><h1>Busy</h1><script>if(/blood/.test(navigator.userAgent))setTimeout(()=>{for(;;);},500)</script>",
        "/away" to "<title>Away page</title><h1>Another site</h1>",
        "/article" to "<title>Kites at dusk</title><nav><a href=/one>Home</a></nav><article><h1>Kites at dusk</h1>${(1..9).joinToString("") {
            "<p>Paragraph $it goes on for long enough to look like the real text of an article, with commas, clauses, and more words than a menu would ever hold in one single place on a page.</p>" }}<p><a href=/two>Go to two</a></p></article>",
        "/film" to """<title>Film page</title><style>body{margin:0;height:100vh;background:#fff}video{width:100%}video:fullscreen{width:100%;height:100%}</style>
            <video id=v src=/red.webm playsinline></video><script>
            onclick=()=>{if(!document.fullscreenElement){v.play();v.requestFullscreen()}};
            setInterval(()=>fetch('/state?'+[v.paused?'paused':'playing',document.fullscreenElement?'full':'page',v.currentTime.toFixed(1),innerWidth,innerHeight]),300)</script>""",
        "/cookie" to "<h1 id=h></h1><script>h.textContent=document.title='Cookie '+(document.cookie||'none');document.cookie='seen=yes;max-age=9999'</script>",
    )

    private val server = ServerSocket(0)
    /** This phone by another address than [base]'s, one that the engines don't treat as local. */
    private val otherAddress: String by lazy {
        fun address() = NetworkInterface.getNetworkInterfaces().toList().flatMap { it.inetAddresses.toList() }
            .firstOrNull { it is Inet4Address && !it.isLoopbackAddress }?.hostAddress
        // An emulator that has just started isn't on its network yet.
        until("The phone is on a network", 60) { address() != null }
        address()!!
    }
    private val base get() = "http://127.0.0.1:${server.localPort}"

    @Before fun start() {
        thread(isDaemon = true) {
            while (!server.isClosed) {
                val s = runCatching { server.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    runCatching {
                        s.use {
                            val reader = s.getInputStream().bufferedReader()
                            val target = reader.readLine().split(' ')[1]
                            val path = target.substringBefore('?')
                            var blood = false
                            while (true) {
                                val line = reader.readLine()
                                if (line.isEmpty()) break
                                if (line.startsWith("user-agent:", true) && "blood" in line) blood = true
                            }
                            if (blood) fromBlood += path
                            asked[path] = Uri.decode(target.substringAfter('?', ""))
                            requests += Uri.decode(target)
                            val body = pages[path]?.let { if ("ADS" in it) it.replace("ADS", "$otherAddress:${server.localPort}") else it }?.let { "<!doctype html><meta name=viewport content='width=device-width'>$it" }.orEmpty().toByteArray()
                            if (path == "/red.webm") {
                                val film = InstrumentationRegistry.getInstrumentation().context.assets.open("red.webm").use { it.readBytes() }
                                s.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Type: video/webm\r\nContent-Length: ${film.size}\r\nConnection: close\r\n\r\n".toByteArray() + film)
                                return@use
                            }
                            if (path == "/notes.bin") {
                                s.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=notes.bin\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".toByteArray())
                                return@use
                            }
                            s.getOutputStream().write("HTTP/1.1 ${if (blood && path == "/robot") "403 Forbidden" else if (path in pages) "200 OK" else "404 Not Found"}\r\n${if (blood && path == "/basket") "Set-Cookie: basket=1; Path=/\r\n" else ""}Content-Type: text/html\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray() + body)
                        }
                    }
                }
            }
        }
        // Most tests look at what a web view shows. Those of fast mode ask for it.
        app.store.settings = app.store.settings.copy(defaultEngine = Engine.Full)
        device.wakeUp()
        device.executeShellCommand("wm dismiss-keyguard")
        // Android explains the whole screen once, on top of it.
        device.executeShellCommand("settings put secure immersive_mode_confirmations confirmed")
    }

    @After fun stop() {
        server.close()
        app.store.forgetEngine("127.0.0.1")
    }

    private fun open(path: String) {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(base + path)).setClass(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    private fun find(what: BySelector, seconds: Long = 15): UiObject2 {
        val found = device.wait(Until.findObject(what), seconds * 1000)
        if (found == null) explain("missing-${++missing}", "$what")
        assertNotNull("Not on the screen: $what", found)
        return found
    }

    /** The web view on top. Call it on the app's own thread. */
    private fun top(): WebView? {
        fun webViews(view: View): List<WebView> = when (view) {
            is WebView -> listOf(view)
            is ViewGroup -> (0 until view.childCount).flatMap { webViews(view.getChildAt(it)) }
            else -> emptyList()
        }
        val screen = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED).firstOrNull() ?: return null
        return webViews(screen.window.decorView).lastOrNull { it.isShown && it.getGlobalVisibleRect(Rect()) }
    }

    /** Waits for a page by its title. The app is asked, because newer web views don't tell theirs to tests. */
    private fun page(title: String) = page(title.toPattern(java.util.regex.Pattern.LITERAL))
    private fun page(title: java.util.regex.Pattern) = until("The page $title is open") {
        device.hasObject(By.clazz("android.webkit.WebView")) && onMain { title.matcher(top()?.title.orEmpty()).matches() }
    }

    /** Taps the switch in the ad blocker's pop-up once it shows the site. What it says isn't always told to tests either. */
    private fun tapInPopup() {
        var at = ""
        until("The pop-up shows the site") {
            val answer = CompletableFuture<String>()
            onMain {
                top()?.evaluateJavascript("(()=>{const b=document.getElementById('on');if(!b||!document.getElementById('site').textContent)return'';const r=b.getBoundingClientRect();return(r.x+r.width/2)+' '+(r.y+r.height/2)})()") { answer.complete(it) } ?: answer.complete("")
            }
            at = answer.get(10, TimeUnit.SECONDS).trim('"')
            ' ' in at
        }
        picture("addon-popup")
        Thread.sleep(500) // Its switch works a moment after it is drawn.
        val (x, y) = at.split(' ').map { it.toFloat() * context.resources.displayMetrics.density }
        val corner = IntArray(2).also { onMain { top()!!.getLocationOnScreen(it) } }
        device.click((corner[0] + x).toInt(), (corner[1] + y).toInt())
    }

    private fun menu(entry: String) {
        find(By.desc("Menu")).click()
        // An emulator that has just started can take over half a second for a tap, which makes it a long press.
        if (device.wait(Until.hasObject(By.text(entry)), 5000) != true) {
            android.util.Log.w("Browser", "The menu didn't open, pressing it again")
            find(By.desc("Menu")).click()
        }
        find(By.text(entry)).click()
    }

    private fun until(what: String, seconds: Int = 20, test: () -> Boolean) {
        repeat(seconds * 5) { if (test()) return else Thread.sleep(200) }
        explain("timeout", what)
        assertTrue(what, false)
    }

    /** Shows in the log what was on the screen when something wasn't. */
    private fun explain(name: String, wanted: String) {
        picture(name)
        val screen = java.io.ByteArrayOutputStream().also(device::dumpWindowHierarchy).toString()
        val words = Regex("(?:text|content-desc|class)=\"([^\"]+)\"").findAll(screen).map { it.groupValues[1].removePrefix("android.") }
        android.util.Log.e("Browser", "$wanted. Asked for: $requests")
        words.joinToString(" | ").chunked(900).forEach { android.util.Log.e("Browser", it) }
    }

    private fun picture(name: String) {
        device.waitForIdle(1000)
        ParcelFileDescriptor.AutoCloseInputStream(InstrumentationRegistry.getInstrumentation().uiAutomation
            .executeShellCommand("screencap -p /data/local/tmp/shots/$name.png")).use { it.readBytes() }
    }

    private companion object {
        var missing = 0
    }

    /** Asks the fast page on the screen, on the app's own thread. */
    private fun fast(ask: (FastView) -> Boolean): Boolean {
        var answer = false
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            fun look(view: View): FastView? = view as? FastView ?: (view as? ViewGroup)?.let { g -> (0 until g.childCount).firstNotNullOfOrNull { look(g.getChildAt(it)) } }
            answer = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED)
                .firstNotNullOfOrNull { look(it.window.decorView) }?.let(ask) ?: false
        }
        return answer
    }

    @Test fun a_fullModeOpensPagesAndGoesBack() {
        open("/one")
        page("Page one")
        picture("full-page")
        find(By.text("Go to two")).click()
        page("Page two")
        device.pressBack()
        page("Page one")
    }

    @Test fun b_findCountsMatches() {
        open("/one")
        page("Page one")
        menu("Find on this page")
        // The menu, on its way out, has an entry with the same words.
        find(By.clazz("android.widget.EditText").text("Find on this page")).text = "needle"
        find(By.text("1 of 2"))
        picture("find")
        find(By.desc("Next match")).click()
        find(By.text("2 of 2"))
        find(By.desc("Close search")).click()
    }

    @Test fun c_bookmarksAndHistoryListThePage() {
        open("/two")
        page("Page two")
        menu("Save")
        menu("Bookmarks")
        find(By.text("Page two"))
        picture("bookmarks")
        find(By.desc("Back")).click()
        menu("History")
        find(By.text("Page two"))
        picture("history")
        find(By.desc("Back")).click()
        picture("menu-closed")
        find(By.desc("Menu")).click()
        find(By.text("New private tab"))
        picture("menu")
        device.pressBack()
    }

    @Test fun d_typingSearchesHistory() {
        open("/one")
        page("Page one")
        find(By.desc("Address bar")).click()
        find(By.desc("Address bar")).text = "page"
        find(By.text("Page two"))
        picture("suggestions")
        device.pressBack()
        device.pressBack()
    }

    @Test fun e_tabsSleepAndWake() {
        open("/nap")
        page("Nap page")
        open("/two")
        page("Page two")
        find(By.desc(java.util.regex.Pattern.compile("\\d+ tabs? open"))).click()
        find(By.text("Sleep others")).click()
        find(By.text("Asleep, using almost no memory"))
        picture("tabs")
        find(By.text("Nap page")).click()
        page("Nap page")
    }

    @Test fun f_privateTabsKeepNothing() {
        assumeTrue("This WebView is too old for private tabs", FullPage.privateTabsSupported())
        open("/cookie")
        page("Cookie none")
        // Until then the menu has Stop in its place.
        until("The page finished loading") { onMain { top()?.progress == 100 } }
        menu("Reload")
        page("Cookie seen=yes")
        val before = app.store.history().size
        menu("New private tab")
        find(By.text("This tab forgets everything when you close it"))
        device.pressBack()
        picture("private")
        find(By.desc("Address bar")).click()
        find(By.desc("Address bar")).text = "$base/cookie"
        // The key goes to the keyboard's connection, which takes a moment to open.
        Thread.sleep(1500)
        device.pressEnter()
        // Neither the ordinary cookie nor a history entry.
        page("Cookie none")
        picture("private-page")
        assertEquals(before, app.store.history().size)
        find(By.desc("1 tab open")).click()
        find(By.desc("Close Cookie none")).click()
        find(By.desc(java.util.regex.Pattern.compile("Your tabs|New tab")), 5)
    }

    @Test fun g_unknownSitesSaySo() {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://no-such-site.invalid/")).setClass(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        find(By.text("No site at no-such-site.invalid"), 30)
        picture("not-found")
    }

    @Test fun h_settingsOpen() {
        open("/one")
        page("Page one")
        menu("Settings")
        find(By.text("Search with"))
        picture("settings")
        find(By.desc("Back")).click()
    }

    /** Fast pages are pictures, so what happened is read from what the page asks this server for. */
    @Test fun i_fastModeDrawsTapsTypesAndScrolls() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        open("/form")
        page("Form page")
        asked.clear()
        val started = SystemClock.elapsedRealtime()
        fun note(what: String) = android.util.Log.i("Browser", "$what after ${SystemClock.elapsedRealtime() - started} ms")
        menu("Switch to fast mode")
        val page = find(By.desc("Page in fast mode"))
        until("The engine loaded the page") { asked.containsKey("/form") }
        note("Loaded")
        until("It was drawn", 60) { fast { it.pictureBytes > 0 } }
        note("Drawn")
        picture("fast-page")
        val box = page.visibleBounds
        val dp = context.resources.displayMetrics.density
        // The button is the second control under the heading.
        device.click(box.left + (100 * dp).toInt(), box.top + (146 * dp).toInt())
        until("The button was pressed") { asked["/pressed"] == "yes" }
        device.click(box.left + (100 * dp).toInt(), box.top + (98 * dp).toInt())
        until("The text box was chosen") { fast { it.editing } }
        note("Chosen")
        device.executeShellCommand("input text hello")
        until("The text arrived") { "/typed?hello" in requests }
        note("Typed, $requests,")
        until("The button kept its size, 34 px") { asked["/height"] == "34" }
        Thread.sleep(1000)
        picture("fast-typed")
        device.pressBack()
        Thread.sleep(500)
        device.swipe(box.centerX(), box.top + box.height() * 3 / 4, box.centerX(), box.top + box.height() / 4, 10)
        Thread.sleep(2000)
        picture("fast-scrolled")
    }

    /** Waits until the page of [path] is open in full mode, which it got to by itself. */
    private fun movedToFull(path: String, title: String, message: String) {
        asked.clear()
        fromBlood.clear()
        app.store.forgetEngine("127.0.0.1")
        open(path)
        find(By.text(message), 40)
        assertTrue("Fast mode had the page first", path in fromBlood)
        picture("moved-${path.drop(1)}")
        page(title)
    }

    @Test fun j_demandingPagesMoveToFullModeByThemselves() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        app.store.settings = app.store.settings.copy(defaultEngine = Engine.Fast)
        // Full mode doesn't know this site yet, so the cookie of the fast page comes along.
        onMain { android.webkit.CookieManager.getInstance().removeAllCookies(null) }
        open("/two")
        until("Pages open in fast mode") { fast { it.pictureBytes > 0 } }
        movedToFull("/basket", "Basket kept", "Switched to full mode to play video and sound")
        movedToFull("/password", "Sign in page", "Switched to full mode to keep your sign-in safe")
        assertEquals("The site is remembered after a sign-in page", Engine.Full, app.store.engineFor(base))
        movedToFull("/robot", "Robot page", "Switched to full mode because this site turns fast mode away")
        movedToFull("/blank", "Blank page", "Switched to full mode because fast mode couldn’t show this page")
        movedToFull("/busy", "Busy page", "Switched to full mode because this page is demanding")
        // Later tests look at the cookies of the same site, and each move brings those of fast mode along.
        onMain {
            app.blood.forget()
            android.webkit.CookieManager.getInstance().removeAllCookies(null)
        }
    }

    @Test fun jb_aTappedVideoPlaysInFullModeWithoutAnotherTap() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        app.store.settings = app.store.settings.copy(defaultEngine = Engine.Fast)
        asked.clear()
        app.store.forgetEngine("127.0.0.1")
        open("/pick")
        until("The page is drawn in fast mode") { "/pick" in fromBlood && fast { it.pictureBytes > 0 } }
        Thread.sleep(1500)
        device.click(device.displayWidth / 2, device.displayHeight / 2)
        page("Watch page")
        assertTrue("Fast mode had the page first", "/watch" in fromBlood)
        until("The film plays by itself") { film().first == "playing" && film().third > 0.5f }
        app.store.forgetEngine("127.0.0.1")
        // A film's own address needs no page around it, and fast mode would only download it.
        fromBlood.clear()
        open("/red.webm")
        until("The film opens in full mode") { device.hasObject(By.clazz("android.webkit.WebView")) && "/red.webm" in requests }
        assertTrue("/red.webm" !in fromBlood)
        picture("film-alone")
    }

    @Test fun ja_linksToOtherSitesGoBackToFastMode() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        app.store.settings = app.store.settings.copy(defaultEngine = Engine.Fast)
        val other = "http://$otherAddress:${server.localPort}/away"
        for ((path, fastAfter) in listOf("/video" to true, "/password" to false)) {
            app.store.forgetEngine("127.0.0.1")
            app.store.forgetEngine(otherAddress)
            open(path)
            until("$path moved to full mode", 40) { device.hasObject(By.clazz("android.webkit.WebView")) }
            page(if (fastAfter) "Video page" else "Sign in page")
            // Right after the switch it would pass for a redirect of the same site.
            Thread.sleep(10_500)
            fromBlood.clear()
            onMain { top()!!.evaluateJavascript("location.href='$other'", null) }
            if (fastAfter) until("The next site opens in fast mode") { "/away" in fromBlood && fast { it.pictureBytes > 0 } }
            else {
                page("Away page")
                assertTrue("The tab stays in full mode while someone signs in", "/away" !in fromBlood)
            }
        }
        app.store.forgetEngine(otherAddress)
    }

    private fun <T> onMain(run: () -> T): T {
        var result: Result<T>? = null
        InstrumentationRegistry.getInstrumentation().runOnMainSync { result = runCatching(run) }
        return result!!.getOrThrow()
    }

    /** Nothing on the real list is on this phone, so the ad blocker gets one more rule, the way its pop-up would add it. */
    private fun adsAreBlocked(engine: Engine) {
        val ads = onMain { app.addons.adBlocker()!! }
        fun rules(change: String) {
            var answer = ""
            onMain { app.addons.hear(ads.uuid, "popup", null, """{"e":"test","m":"declarativeNetRequest.updateDynamicRules","a":[$change]}""", null) { answer = it } }
            assertEquals("""{"v":null}""", answer)
        }
        rules("""{"addRules":[{"id":99,"action":{"type":"block"},"condition":{"urlFilter":"||$otherAddress:"}}]}""")
        app.store.rememberEngine(base, engine)
        try {
            for (block in listOf(false, true)) {
                onMain { app.addons.enable(ads, block) }
                asked.clear()
                open("/ads?$block")
                until("The page loaded") { asked.containsKey("/loaded") }
                assertEquals("The ad was asked for", !block, asked.containsKey("/ad.js"))
            }
        } finally {
            rules("""{"removeRuleIds":[99]}""")
        }
    }

    @Test fun k_adsAreBlockedInFullMode() = adsAreBlocked(Engine.Full)

    @Test fun l_adsAreBlockedInFastMode() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        adsAreBlocked(Engine.Fast)
    }

    @Test fun m_downloadsAreSavedAndListed() {
        open("/files")
        page("Files page")
        Thread.sleep(1000)
        val dp = context.resources.displayMetrics.density
        val box = find(By.clazz("android.webkit.WebView")).visibleBounds
        device.click(box.left + (60 * dp).toInt(), box.top + (30 * dp).toInt())
        find(By.text("Download notes.bin?"))
        find(By.text(java.util.regex.Pattern.compile("(?i)download"))).click()
        until("The file was asked for") { asked.containsKey("/notes.bin") }
        menu("Downloads")
        find(By.text(java.util.regex.Pattern.compile("5(\\.00)? B · .*")))
        picture("downloads")
        find(By.desc("Back")).click()
    }

    private val tabsButton = By.desc(java.util.regex.Pattern.compile("\\d+ tabs? open"))

    private fun readerOpens(name: String) {
        find(By.desc("Reader view"), 30).click()
        find(By.desc("Bigger text"), 30).click()
        page("Kites at dusk")
        picture(name)
        assertEquals(110, app.store.settings.readerPercent)
        find(By.desc("Smaller text")).click()
    }

    @Test fun n_readerShowsTheArticle() {
        open("/article")
        page("Kites at dusk")
        readerOpens("reader")
        // Not every test phone has a voice. Without one the app must say so and carry on.
        find(By.desc("Read aloud")).click()
        if (context.packageManager.queryIntentServices(Intent("android.intent.action.TTS_SERVICE"), 0).isNotEmpty()) find(By.desc("Pause"))
        Thread.sleep(3000)
        picture("reader-aloud")
        // Turning the phone builds the screen again.
        device.setOrientationLeft()
        find(By.desc("Read aloud"))
        picture("reader-turned")
        device.setOrientationNatural()
        find(By.desc("Read aloud"))
        device.pressBack()
        find(By.desc("Menu"))
        open("/two")
        page("Page two")
        assertTrue("The reader is offered for a page without an article", !device.wait(Until.hasObject(By.desc("Reader view")), 2500))
    }

    @Test fun o_readerWorksInFastMode() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        app.store.rememberEngine(base, Engine.Fast)
        open("/article")
        readerOpens("reader-fast")
        device.pressBack()
    }

    @Test fun p_closedTabsComeBack() {
        open("/kept")
        page("Kept page")
        open("/two")
        page("Page two")
        find(tabsButton).click()
        find(By.desc("Close Kept page")).click()
        find(By.text("Undo"))
        picture("undo")
        find(By.text("Undo")).click()
        find(By.desc("Close Kept page")).click()
        assertTrue("The tab is still listed", device.wait(Until.gone(By.desc("Close Kept page")), 5000))
        // The list can be longer than the screen after the other tests.
        repeat(6) { if (!device.hasObject(By.text("Recently closed"))) device.swipe(device.displayWidth / 2, device.displayHeight * 6 / 10, device.displayWidth / 2, device.displayHeight / 5, 20) }
        // A press on a list that still moves only stops it.
        Thread.sleep(1000)
        find(By.text("Recently closed")).click()
        find(By.text("Kept page"))
        picture("closed")
        find(By.text("Kept page")).click()
        page("Kept page")
    }

    @Test fun q_swipingTheBarChangesTabs() {
        open("/one")
        page("Page one")
        open("/two")
        page("Page two")
        val bar = find(By.desc("Address bar")).visibleBounds
        device.swipe(bar.left, bar.centerY(), bar.right, bar.centerY(), 15)
        page("Page one")
        device.swipe(bar.right, bar.centerY(), bar.left, bar.centerY(), 15)
        page("Page two")
    }

    @Test fun r_httpsOnlyAsksBeforeOpeningAnInsecureSite() {
        // emulator-test.sh teaches the web view this name. The server here waits for the rest of a line that never
        // comes, as some real ones do, so this also tests that the app doesn't wait for long.
        app.store.settings = app.store.settings.copy(httpsOnly = true)
        try {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("http://insecure.test:${server.localPort}/one")).setClass(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            find(By.text(java.util.regex.Pattern.compile(".* didn’t open securely")), 25)
            picture("https-only")
            assertTrue("The page was asked for without https", "/one" !in requests)
            find(By.text("Open it anyway")).click()
            page("Page one")
        } finally {
            app.store.settings = app.store.settings.copy(httpsOnly = false)
        }
    }

    @Test fun s_moreForThisPage() {
        open("/two")
        page("Page two")
        menu("More for this page")
        find(By.text("Print or save as PDF"))
        picture("page-menu")
        device.pressBack()
    }

    @Test fun sa_extensionsAreListedAndTheirPopupsWork() {
        assumeTrue("This WebView is too old for pop-ups", Channel.works)
        open("/one")
        page("Page one")
        menu("Extensions")
        find(By.text("Ad blocker")).click()
        val ads = { app.addons.blocks("https://doubleclick.net/ad.js", "127.0.0.1", false) }
        assertTrue("Ads are blocked before", ads())
        tapInPopup()
        until("Ads are allowed here") { !ads() }
        page("Page one")
        menu("Extensions")
        find(By.text("Ad blocker")).click()
        tapInPopup()
        until("Ads are blocked again") { ads() }
        menu("Extensions")
        find(By.text("All extensions")).click()
        find(By.text("Made by us"))
        picture("addons")
        find(By.text("Dark pages")).click()
        find(By.text("Use it in private tabs too"))
        picture("addon")
        device.pressBack()
        device.pressBack()
    }

    /** One that a developer could have made: its script on the page asks its background page, and says on the page what it heard. */
    private fun addonRuns(engine: Engine) {
        val file = File(context.cacheDir, "test.zip")
        ZipOutputStream(file.outputStream()).use { zip ->
            mapOf(
                "manifest.json" to """{"manifest_version":3,"name":"Test extension","version":"1.0","browser_specific_settings":{"gecko":{"id":"test@example.com"}},
                    "permissions":["webRequest","webRequestBlocking"],"host_permissions":["http://127.0.0.1/*"],"web_accessible_resources":[{"resources":["page.css"],"matches":["<all_urls>"]}],
                    "background":{"scripts":["back.js"]},"content_scripts":[{"matches":["http://127.0.0.1/*"],"js":["page.js"],"css":["page.css"]}]}""",
                "back.js" to "browser.runtime.onMessage.addListener(async (text, sender) => text + ' ' + new URL(sender.tab.url).pathname);" +
                    """browser.webRequest.onBeforeRequest.addListener(({url})=>({cancel:url.endsWith('/stop'),redirectUrl:url.endsWith('/from')?url.replace('from','to'):
                    url.endsWith('/file')?browser.runtime.getURL('page.css'):undefined}),{urls:['http://127.0.0.1/*']},['blocking']);""",
                "page.css" to "h1{color:rgb(1,2,3)}",
                "page.js" to """(async()=>{const said=await browser.runtime.sendMessage('heard');const h=document.querySelector('h1');
                    h.textContent='Changed page';const get=async p=>{try{const r=await fetch(p);return r.ok?(await r.text()).slice(-5):'none'}catch{return'none'}};
                    fetch('/result?'+[said,getComputedStyle(h).color,document.documentElement.dataset.sees,await get('/stop'),await get('/from'),await get('/file')].join('|'))})()""",
            ).forEach { (name, text) -> zip.putNextEntry(ZipEntry(name)); zip.write(text.toByteArray()) }
        }
        val before = app.addons
        onMain { before.decide(before.offer(file), true) }
        app.store.rememberEngine(base, engine)
        try {
            asked.clear()
            open("/addon")
            until("The extension changed the page", 40) { asked.containsKey("/result") }
            assertEquals("heard /addon|rgb(1, 2, 3)|undefined undefined|none|moved|2,3)}", asked["/result"]!!.trim())
            Thread.sleep(1000)
            picture("addon-${engine.name.lowercase()}")
        } finally {
            onMain { before.list().find { it.id == "test@example.com" }?.let(before::remove) }
        }
    }

    @Test fun sb_extensionsRunInFullMode() {
        assumeTrue("This WebView is too old for scripts of extensions", Channel.worlds)
        addonRuns(Engine.Full)
    }

    @Test fun sc_extensionsRunInFastMode() {
        assumeTrue("No Blood engine for this processor", app.blood.supported)
        assumeTrue("This WebView is too old for background pages", Channel.works)
        addonRuns(Engine.Fast)
    }

    /** Turned on all together, on a page with nothing for them to do but the dark colours. */
    @Test fun sd_ourExtensionsRunTogether() {
        assumeTrue("Nothing here can run scripts of extensions", app.blood.supported || Channel.worlds)
        val ours = onMain { app.addons.list().filter { it.ours && !it.enabled } }
        onMain { ours.forEach { app.addons.enable(it, true) } }
        try {
            for (engine in listOfNotNull(Engine.Full.takeIf { Channel.worlds }, Engine.Fast.takeIf { app.blood.supported })) {
                app.store.rememberEngine(base, engine)
                asked.clear()
                open("/two?utm_source=test")
                until("The page was asked for") { asked.containsKey("/two") }
                until("The tracking code went away") { onMain { app.store.history().firstOrNull()?.url } == "$base/two" }
                Thread.sleep(2000)
                picture("ours-${engine.name.lowercase()}")
            }
        } finally {
            onMain { ours.forEach { app.addons.enable(it, false) } }
        }
    }

    /** Two of Mozilla's collection, added the way a person does it: one that changes pages and one that watches what they load. */
    @Test fun se_extensionsOfMozillasCollectionWork() {
        assumeTrue("This WebView is too old for scripts of extensions", Channel.worlds)
        val there = runCatching { (URL("https://addons.mozilla.org/api/v5/addons/search/?q=dark").openConnection() as HttpURLConnection).responseCode }.getOrDefault(0)
        assumeTrue("Mozilla's collection can't be reached from here", there == 200)
        open("/one")
        page("Page one")
        menu("Extensions")
        find(By.text("All extensions")).click()
        until("The button is on the screen") { device.hasObject(By.desc("Find in Mozilla’s collection")) || run { device.swipe(300, 1000, 300, 400, 20); false } }
        find(By.desc("Find in Mozilla’s collection")).click()
        find(By.desc("Add uBlock Origin"))
        picture("collection")
        val names = listOf("uBlock Origin", "Dark Reader")
        try {
            for (name in names) {
                find(By.desc("Add $name")).click()
                find(By.text("Add $name?"), 60)
                picture("collection-question")
                find(By.clazz("android.widget.Button").text("Add".toPattern(java.util.regex.Pattern.CASE_INSENSITIVE))).click()
                until("$name was added") { onMain { app.addons.list().any { it.name == name && it.collection } } }
                // Some open a page to say hello, which hides the list.
                Thread.sleep(3000)
                if (!device.hasObject(By.text("Mozilla’s collection")) && name != names.last()) {
                    menu("Extensions")
                    find(By.text("All extensions")).click()
                    until("The button is on the screen") { device.hasObject(By.desc("Find in Mozilla’s collection")) || run { device.swipe(300, 1000, 300, 400, 20); false } }
                    find(By.desc("Find in Mozilla’s collection")).click()
                }
            }
            // It would block the same things.
            onMain { app.addons.enable(app.addons.adBlocker()!!, false) }
            for (engine in listOfNotNull(Engine.Full, Engine.Fast.takeIf { app.blood.supported })) {
                app.store.rememberEngine(base, engine)
                asked.clear()
                open("/bright")
                until("The page is dark and has no tracker with ${engine.name}, but ${asked["/seen"]}", 60) {
                    asked["/seen"].let { it != null && !it.startsWith("rgb(0, 0, 0)") && it.endsWith("|function|undefined") }
                }
                picture("collection-${engine.name.lowercase()}")
            }
        } finally {
            android.util.Log.i("Browser", "The bright page said ${asked["/seen"]}")
            onMain {
                app.addons.list().filter { it.name in names }.forEach(app.addons::remove)
                app.addons.enable(app.addons.adBlocker()!!, true)
            }
        }
    }

    @Test fun t_quitForgetsEverything() {
        app.store.settings = app.store.settings.copy(clearOnQuit = true)
        try {
            open("/cookie")
            page("Cookie seen=yes|Cookie none".toPattern())
            menu("Quit")
            until("The app closed") { !device.hasObject(By.desc("Menu")) }
            assertTrue(app.store.history().isEmpty())
            open("/cookie")
            page("Cookie none")
            find(By.desc("1 tab open"))
        } finally {
            app.store.settings = app.store.settings.copy(clearOnQuit = false)
        }
    }

    /** What the film page last said: playing or paused, full or page, and the seconds played. */
    private fun film() = asked["/state"].orEmpty().split(',').let { Triple(it[0], it.getOrElse(1) { "" }, it.getOrNull(2)?.toFloatOrNull() ?: 0f) }

    /** The film is all red, so it shows if the middle of the screen does. */
    private fun red(): Boolean {
        val screen = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot().copy(Bitmap.Config.ARGB_8888, false)
        val c = screen.getPixel(screen.width / 2, screen.height / 2)
        return Color.red(c) > 200 && Color.green(c) < 60 && Color.blue(c) < 60
    }

    private fun filmGoesOn(where: String, fullScreen: Boolean) {
        val place = if (fullScreen) "full" else "page"
        until("$where: the film is on the ${if (fullScreen) "whole screen" else "page"}") { film().second == place }
        val from = film().third
        until("$where: the film plays") { film().first == "playing" && film().third > from + 1 }
        if (fullScreen) until("$where: the film shows") { red() }
        android.util.Log.i("Browser", "$where: ${asked["/state"]}")
    }

    @Test fun n_videoPlaysOnTheWholeScreen() {
        open("/film")
        page("Film page")
        Thread.sleep(1000)
        try {
            device.click(device.displayWidth / 2, device.displayHeight / 2)
            filmGoesOn("Started", true)
            picture("film-full")
            // A wide film turns the screen by itself. Then the phone is turned the other way.
            if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) until("The screen turned") { device.displayWidth > device.displayHeight }
            device.setOrientationLeft()
            Thread.sleep(2000)
            picture("film-turned")
            filmGoesOn("Turned", true)
            device.pressBack()
            filmGoesOn("Left", false)
            device.setOrientationNatural()
            Thread.sleep(2000)
            filmGoesOn("Turned back", false)
            picture("film-page")
        } finally {
            device.setOrientationNatural()
            device.unfreezeRotation()
        }
    }

    private val notices get() = context.getSystemService(NotificationManager::class.java)

    /** The media notification, or null. */
    private fun notice() = notices.activeNotifications.firstOrNull { it.notification.channelId == MediaService.CHANNEL }?.notification

    private fun press(button: String) {
        until("The notification has a $button button") { notice()?.actions?.any { it.title == button } == true }
        notice()!!.actions.first { it.title == button }.actionIntent.send()
    }

    @Test fun o_mediaNotificationControlsThePage() {
        assumeTrue("This WebView is too old to tell what it plays", WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT))
        open("/film")
        page("Film page")
        Thread.sleep(1000)
        device.click(device.displayWidth / 2, device.displayHeight / 2)
        filmGoesOn("Started", true)
        device.pressBack()
        filmGoesOn("Left the whole screen", false)
        assertEquals("Film page", notice()?.extras?.getString(Notification.EXTRA_TITLE))
        press("Pause")
        until("It paused") { film().first == "paused" }
        press("Play")
        filmGoesOn("Pressed play", false)

        device.pressHome()
        Thread.sleep(3000)
        filmGoesOn("Out of sight", false)
        device.openNotification()
        Thread.sleep(2000)
        picture("media-notification")
        find(By.text("Film page"))
        device.pressBack()

        // The way Android's own controls and headphones do it.
        @Suppress("DEPRECATION")
        val session = notice()!!.extras.getParcelable<MediaSession.Token>(Notification.EXTRA_MEDIA_SESSION)!!
        val controls = MediaController(context, session).transportControls
        controls.pause()
        until("It paused out of sight") { film().first == "paused" }
        controls.play()
        filmGoesOn("Played again out of sight", false)

        open("/two")
        page("Page two")
        filmGoesOn("Behind another tab", false)
        notice()!!.contentIntent.send()
        page("Film page")
        open("/one")
        page("Page one")
        press("Pause")
        until("It paused behind another tab") { film().first == "paused" }
        notice()!!.deleteIntent.send()
        until("The notification is gone") { notice() == null }
    }
}
