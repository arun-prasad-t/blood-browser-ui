package com.bloodkite.browser.ui

import android.app.AlertDialog
import android.app.DownloadManager
import android.content.res.ColorStateList
import android.graphics.BitmapFactory
import android.graphics.Typeface
import android.text.SpannableString
import android.text.Spanned
import android.text.format.DateUtils
import android.text.format.Formatter
import android.text.style.StyleSpan
import android.util.Base64
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Switch
import com.bloodkite.browser.MainActivity
import com.bloodkite.browser.R
import com.bloodkite.browser.Tab
import com.bloodkite.browser.addons.Addon
import com.bloodkite.browser.addons.Channel
import com.bloodkite.browser.addons.Collection
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.SwitchReason
import com.bloodkite.browser.core.SearchEngine
import com.bloodkite.browser.core.Settings
import com.bloodkite.browser.core.Suggestion
import com.bloodkite.browser.core.Theme
import com.bloodkite.browser.page.Failure

/** Builds every screen that isn't a web page. Each is made when it opens and thrown away when it closes. */
class Screens(private val on: MainActivity, private val kit: Kit) {
    private val colors get() = kit.colors
    private val store get() = on.store

    private fun ago(time: Long): CharSequence =
        if (time <= 0) "" else DateUtils.getRelativeTimeSpanString(time, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS)

    private fun name(tab: Tab) = tab.title.ifEmpty { Address.display(tab.url) }

    private fun mark(url: String, title: String) = (Address.site(url) ?: title)

    // Start page

    fun start(): View {
        val page = LinearLayout(on).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.BOTTOM
            setPadding(kit.dp(20), kit.dp(20), kit.dp(20), kit.dp(20))
        }
        val asleep = on.tabs.all.filter { !it.private && it.asleep }.sortedByDescending { it.usedAt }.take(3)
        if (asleep.isNotEmpty()) {
            page.addView(kit.heading("Pick up where you left off").margins(bottom = 10))
            asleep.forEach { tab ->
                page.addView(kit.line())
                page.addView(kit.item(kit.letter(mark(tab.url, tab.title), true), name(tab), "Asleep since ${ago(tab.usedAt)}") { on.open(tab) })
            }
            page.addView(kit.space(32))
        }
        if (store.bookmarks.isNotEmpty()) {
            page.addView(kit.heading("Bookmarks").margins(bottom = 14))
            store.bookmarks.take(6).chunked(3).forEach { three ->
                val row = kit.row().apply { gravity = Gravity.TOP }
                for (i in 0 until 3) {
                    val saved = three.getOrNull(i)
                    val card = if (saved == null) View(on) else kit.column(kit.letter(mark(saved.url, saved.title), size = 36),
                        kit.text(saved.title, 15f, lines = 2).margins(top = 10)).apply {
                        setPadding(kit.dp(14), kit.dp(14), kit.dp(14), kit.dp(14))
                        background = kit.press(kit.shape(colors.frame, 12), 12)
                        setOnClickListener { on.go(saved.url) }
                    }
                    row.addView(card.weight(1f, if (saved == null) 1 else ViewGroup.LayoutParams.MATCH_PARENT).apply {
                        if (i > 0) (layoutParams as LinearLayout.LayoutParams).marginStart = kit.dp(12)
                    })
                }
                page.addView(row.margins(bottom = 12))
            }
            page.addView(kit.space(20))
        }
        page.addView(kit.text("Where to?", 34f, weight = 600).apply { isAccessibilityHeading = true })
        return scroll(page, fillHeight = true)
    }

    fun startPrivate(): View = scroll(kit.column(
        kit.icon(R.drawable.ic_hat_glasses, 48, colors.accent),
        kit.text("This tab forgets everything when you close it", 32f, weight = 600).apply { isAccessibilityHeading = true }.margins(top = 20, bottom = 28),
        fact(R.drawable.ic_check, "History and cookies from private tabs are deleted when you close the last one."),
        fact(R.drawable.ic_check, "Private tabs never appear in suggestions. What you type isn’t sent anywhere until you press Go."),
        fact(R.drawable.ic_triangle_alert, "Your employer, school or internet provider can still see the sites you visit. Files you download stay on your phone."),
    ).apply { setPadding(kit.dp(20), kit.dp(40), kit.dp(20), kit.dp(20)) })

    private fun fact(icon: Int, text: String) = kit.row(
        kit.icon(icon, 18, colors.accent).apply { (layoutParams as LinearLayout.LayoutParams).setMargins(0, kit.dp(3), kit.dp(12), 0) },
        kit.text(text).weight(1f)).apply { gravity = Gravity.TOP }.margins(bottom = 14)

    // A page that didn't open

    fun failed(tab: Tab, failure: Tab.Failed): View {
        val site = Address.display(failure.url)
        val host = Address.site(failure.url).orEmpty()
        val near = if (failure.failure == Failure.NotFound && !tab.private) {
            Address.nearMiss(host, store.history().mapNotNull { Address.site(it.url) }.distinct())
        } else null
        val online = on.isOnline()
        val (title, body) = when {
            !online -> "You’re offline" to "Connect to Wi-Fi or mobile data, then try again."
            failure.failure == Failure.NotFound -> "No site at $site" to
                if (near != null) "You’ve been to a site with nearly the same address. Did you mean this one?" else "Check the address for a typing mistake."
            failure.failure == Failure.NoHttps -> "$site didn’t open securely" to
                "HTTPS-only mode is on, and this site didn’t answer over https. Without it, others on the same network can see and change what you read and type on this site."
            failure.failure == Failure.Insecure -> "$site can’t prove who it is" to
                "${failure.detail} Someone could be pretending to be this site, so it wasn’t opened."
            else -> "$site didn’t open" to "The site may be down or too busy. ${failure.detail}"
        }
        val list = kit.column(kit.text(title, 32f, weight = 600).apply { isAccessibilityHeading = true }, kit.text(body, 17f).margins(top = 24, bottom = 24))
        if (near != null && online) {
            list.addView(kit.line())
            list.addView(kit.item(kit.letter(near), near, null, kit.text("Open", weight = 600), 68) { on.go("https://$near/") })
            list.addView(kit.line())
            list.addView(kit.space(24))
        }
        list.addView(kit.row(kit.button("Try again", true, R.drawable.ic_rotate_cw) { on.go(failure.url) },
            if (failure.failure == Failure.NotFound && online) {
                kit.button("Search for it") { on.go(store.settings.search.searchUrl(host)) }.apply { layoutParams = wrap().apply { marginStart = kit.dp(10) } }
            } else if (failure.failure == Failure.NoHttps && online) {
                kit.button("Open it anyway") { on.openWithoutHttps(failure.url) }.apply { layoutParams = wrap().apply { marginStart = kit.dp(10) } }
            } else null))
        if (failure.failure == Failure.NotFound && online) list.addView(kit.text("You’re online. Only this address failed.", 15f, colors.quiet).margins(top = 24))
        return scroll(list.apply { setPadding(kit.dp(20), kit.dp(56), kit.dp(20), kit.dp(20)) })
    }

    private fun wrap() = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)

    // Suggestions, best at the bottom, next to the thumb

    fun suggestions(typed: String, found: List<Suggestion>, searches: List<String>, openTab: Tab?): View {
        val list = LinearLayout(on).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.BOTTOM
            setPadding(kit.dp(8), kit.dp(8), kit.dp(8), kit.dp(8))
        }
        fun add(icon: Int, title: String, detail: String, best: Boolean = false, end: View? = null, click: () -> Unit) {
            val item = kit.item(kit.icon(icon, 18, if (best) colors.accent else colors.quiet), bold(title, typed), detail, end, click = click)
            item.setPadding(kit.dp(14), 0, kit.dp(14), 0)
            if (best) item.background = kit.press(kit.shape(colors.selected, 10), 10)
            list.addView(item.fill())
        }
        searches.asReversed().forEach { add(R.drawable.ic_search, it, "Search with ${store.settings.search.label}") { on.go(store.settings.search.searchUrl(it)) } }
        found.filter { it.url != openTab?.url }.asReversed().forEach {
            add(if (it.bookmarked) R.drawable.ic_bookmark else R.drawable.ic_history, it.title.ifEmpty { Address.display(it.url) }, short(it.url)) { on.go(it.url) }
        }
        if (openTab != null) {
            add(R.drawable.ic_layers, name(openTab), short(openTab.url), true, kit.text("Switch to tab", 14f)) { on.open(openTab) }
        }
        return scroll(list, fillHeight = true).apply { post { fullScroll(View.FOCUS_DOWN) } }
    }

    private fun short(url: String) = url.substringAfter("://").removePrefix("www.").removeSuffix("/")

    private fun bold(text: String, part: String): CharSequence {
        val at = if (part.isBlank()) -1 else text.indexOf(part.trim(), ignoreCase = true)
        if (at < 0) return text
        return SpannableString(text).apply { setSpan(StyleSpan(Typeface.BOLD), at, at + part.trim().length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
    }

    // Menu

    fun menu(tab: Tab): View {
        val url = tab.url
        val web = Address.isWeb(url)
        val saved = web && store.isBookmarked(url)
        val sheet = kit.column()
        val top = kit.row().apply { setPadding(kit.dp(16), 0, kit.dp(8), kit.dp(12)) }
        fun tool(icon: Int, label: String, works: Boolean, on: Boolean = false, click: () -> Unit) {
            top.addView(kit.column(kit.icon(icon, 20, if (on) colors.accent else colors.text), kit.text(label, 14f, lines = 1).apply { layoutParams = wrap() }.margins(top = 6)).apply {
                gravity = Gravity.CENTER
                background = kit.press(kit.shape(if (on) colors.selected else colors.frame, 12), 12)
                accessibilityDelegate = Kit.asButton
                contentDescription = label
                isEnabled = works
                alpha = if (works) 1f else 0.4f
                if (works) setOnClickListener { this@Screens.on.closeOverlay(); click() }
            }.weight(1f, kit.dp(68)).apply { (layoutParams as LinearLayout.LayoutParams).marginEnd = kit.dp(8) })
        }
        tool(R.drawable.ic_chevron_right, "Forward", tab.page?.canGoForward == true) { tab.page?.forward() }
        if (tab.progress < 100) tool(R.drawable.ic_x, "Stop", true) { tab.page?.stop() } else tool(R.drawable.ic_rotate_cw, "Reload", web) { on.reload() }
        tool(R.drawable.ic_bookmark, if (saved) "Saved" else "Save", web, saved) { on.toggleBookmark() }
        tool(R.drawable.ic_share_2, "Share", web) { on.share(url) }
        sheet.addView(top)

        fun entry(icon: Int, label: String, end: View? = null, click: () -> Unit) = sheet.entry(icon, label, end, click)
        entry(R.drawable.ic_plus, "New tab") { on.newTab(false) }
        entry(R.drawable.ic_hat_glasses, "New private tab") { on.newTab(true) }
        entry(R.drawable.ic_bookmark, "Bookmarks") { on.openScreen { bookmarks() } }
        entry(R.drawable.ic_history, "History") { on.openScreen { history("") } }
        entry(R.drawable.ic_download, "Downloads") { on.openScreen { downloads() } }
        // Those with something to press come first. Without any, the list of all is more use.
        entry(R.drawable.ic_puzzle, "Extensions", kit.icon(R.drawable.ic_chevron_right)) {
            if (useful(tab).isEmpty()) on.openScreen { addons() } else on.openSheet { addonMenu(tab) }
        }
        if (web) {
            entry(R.drawable.ic_search, "Find on this page") { on.startFind() }
            if (on.blood.supported) {
                if (on.engineOf(tab) == Engine.Fast) entry(R.drawable.ic_circle_play, "Switch to full mode") { on.switchEngine(tab, Engine.Full, false) }
                else entry(R.drawable.ic_gauge, "Switch to fast mode") { on.switchEngine(tab, Engine.Fast, false) }
            }
            entry(R.drawable.ic_layers, "More for this page", kit.icon(R.drawable.ic_chevron_right)) { on.openSheet { pageMenu(tab) } }
        }
        entry(R.drawable.ic_settings, "Settings") { on.openScreen { settings() } }
        if (store.settings.clearOnQuit) entry(R.drawable.ic_power, "Quit") { on.quit() }
        val awake = on.tabs.all.count { it.page != null }
        val asleep = on.tabs.all.count { it.asleep }
        val memory = kit.text("", 15f, weight = 600)
        on.measure { full, fast -> memory.text = memoryLine(full, fast) }
        sheet.addView(kit.line().apply { (layoutParams as LinearLayout.LayoutParams).setMargins(kit.dp(16), kit.dp(10), kit.dp(16), 0) })
        sheet.addView(kit.row(kit.text("$awake awake, $asleep asleep", 15f, colors.quiet).weight(1f), memory).apply { setPadding(kit.dp(20), kit.dp(14), kit.dp(20), 0) })
        return scroll(sheet)
    }

    private fun LinearLayout.entry(icon: Int, label: String, end: View? = null, click: () -> Unit) {
        val item = kit.item(kit.icon(icon), label, end = end, height = 52) { on.closeOverlay(); click() }
        item.setPadding(kit.dp(20), 0, kit.dp(20), 0)
        addView(item)
    }

    /** What is needed less often, so that the menu itself stays short. */
    fun pageMenu(tab: Tab): View = scroll(kit.column().apply {
        entry(R.drawable.ic_book_open, "Reader view") { on.openReader() }
        entry(R.drawable.ic_globe, "Desktop site", if (tab.desktop) kit.icon(R.drawable.ic_check, color = colors.accent) else null) { on.toggleDesktop() }
        // A shortcut would tell what a private tab was for.
        if (!tab.private && on.canPin) entry(R.drawable.ic_house_plus, "Add to home screen") { on.addToHome() }
        // Fast mode can't print.
        if (tab.page?.engine == Engine.Full) entry(R.drawable.ic_printer, "Print or save as PDF") { on.print() }
    })

    private fun memoryLine(app: Long, blood: Long): String =
        if (blood > 0) "App ${size(app)}, fast tabs ${size(blood)}" else "App ${size(app)}"

    private fun size(bytes: Long) = "${(bytes + 500_000) / 1_000_000} MB"

    // Tabs

    fun tabs(): View {
        val all = on.tabs.shown
        val awake = all.filter { !it.asleep }.sortedByDescending { it.used }
        val asleep = all.filter { it.asleep }.sortedByDescending { it.usedAt }
        val private = on.tabs.selected.private
        val list = kit.column().apply { setPadding(kit.dp(16), kit.dp(12), kit.dp(16), kit.dp(16)) }
        list.addView(kit.text(if (private) "Private tabs" else "Your tabs", 28f, weight = 600).apply { isAccessibilityHeading = true })
        val memory = kit.text("Measuring memory…", 15f, colors.quiet)
        list.addView(memory.margins(top = 4, bottom = 18))
        on.measure { app, blood -> memory.text = "${memoryLine(app, blood)}. Android doesn’t say how much full tabs use." }
        awake.forEach { tab ->
            val now = tab === on.tabs.selected
            val color = if (now) colors.onAccent else colors.text
            val words = kit.column(
                kit.text(if (tab.isStart) "New tab" else name(tab), 16f, color, 600, 2),
                kit.text(listOfNotNull(if (tab.isStart) null else Address.display(tab.url),
                    if (tab.isStart || !on.blood.supported) null else if (on.engineOf(tab) == Engine.Fast) "Fast" else "Full").joinToString(" · ").ifEmpty { "Start page" }, 14f, color, lines = 1))
            list.addView(kit.row(words.weight(1f),
                if (now || tab.isStart) null else kit.iconButton(R.drawable.ic_moon, "Put ${name(tab)} to sleep", 20, color) { on.sleep(tab) },
                kit.iconButton(R.drawable.ic_x, "Close ${if (tab.isStart) "new tab" else name(tab)}", 20, color) { on.closeTab(tab, true) }).apply {
                minimumHeight = kit.dp(if (now) 88 else 68)
                setPadding(kit.dp(16), kit.dp(8), kit.dp(6), kit.dp(8))
                background = kit.press(kit.shape(if (now) colors.accent else colors.selected, 14), 14)
                setOnClickListener { on.open(tab) }
            }.margins(bottom = 6))
        }
        if (asleep.isNotEmpty()) {
            list.addView(kit.heading("Asleep, using almost no memory").margins(top = 14, bottom = 6))
            asleep.forEach { tab ->
                list.addView(kit.line())
                list.addView(kit.item(kit.letter(mark(tab.url, tab.title), true), name(tab), "Since ${ago(tab.usedAt)}",
                    kit.iconButton(R.drawable.ic_x, "Close ${name(tab)}", 20, colors.quiet) { on.closeTab(tab, true) }, 58) { on.open(tab) })
            }
        }
        val others = on.tabs.all.count { it.private != private }
        if (others > 0) {
            list.addView(kit.space(16))
            list.addView(kit.button(if (private) "Show $others ordinary tab${if (others == 1) "" else "s"}" else "Show $others private tab${if (others == 1) "" else "s"}",
                icon = if (private) R.drawable.ic_layers else R.drawable.ic_hat_glasses) { on.showOtherKind() }.fill())
        }
        if (!private && on.tabs.closed.isNotEmpty()) {
            list.addView(kit.space(if (others > 0) 10 else 16))
            list.addView(kit.button("Recently closed", icon = R.drawable.ic_undo_2) { on.openScreen { closed() } }.fill())
        }
        val bar = kit.row(
            kit.button(if (private) "New private tab" else "New tab", true, R.drawable.ic_plus) { on.closeOverlay(); on.newTab(private) }.weight(1f),
            kit.button("Sleep others", icon = R.drawable.ic_moon) { on.sleepOthers() }.weight(1f).apply { (layoutParams as LinearLayout.LayoutParams).marginStart = kit.dp(10) },
        ).apply {
            setPadding(kit.dp(16), kit.dp(8), kit.dp(16), kit.dp(8))
            setBackgroundColor(colors.frame)
        }
        return kit.column(scroll(list).apply { layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f) }, bar)
    }

    // Lists

    private fun screen(title: String, content: View, end: View? = null) = kit.column(
        kit.row(kit.iconButton(R.drawable.ic_arrow_left, "Back") { on.closeOverlay() },
            kit.text(title, 22f, weight = 600, lines = 1).apply { isAccessibilityHeading = true }.weight(1f), end).apply {
            minimumHeight = kit.dp(56)
            setPadding(kit.dp(8), 0, kit.dp(8), 0)
        },
        content.apply { layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f) })

    private fun body() = kit.column().apply { setPadding(kit.dp(20), 0, kit.dp(20), kit.dp(20)) }

    private fun empty(text: String) = kit.text(text, 17f, colors.quiet).apply { setPadding(0, kit.dp(32), 0, 0) }

    fun closed(): View {
        val list = body()
        if (on.tabs.closed.isEmpty()) list.addView(empty("Tabs you close will be listed here."))
        on.tabs.closed.forEach { (tab, _) ->
            list.addView(kit.line())
            list.addView(kit.item(kit.letter(mark(tab.url, tab.title), true), name(tab), "${Address.display(tab.url)}, closed ${ago(tab.usedAt)}", height = 60) { on.reopen(tab) })
        }
        return screen("Recently closed", scroll(list), if (on.tabs.closed.isEmpty()) null else kit.button("Clear") { on.forgetClosed() })
    }

    fun bookmarks(): View {
        val list = body()
        if (store.bookmarks.isEmpty()) list.addView(empty("Nothing here yet. Open a page, then press Save in the menu."))
        store.bookmarks.asReversed().toList().forEach { b ->
            list.addView(kit.line())
            list.addView(kit.item(kit.letter(mark(b.url, b.title)), b.title, short(b.url),
                kit.iconButton(R.drawable.ic_x, "Remove ${b.title}", 20, colors.quiet) { store.toggleBookmark(b.url, b.title); on.refreshOverlay() }, 60) { on.closeOverlay(); on.go(b.url) })
        }
        return screen("Bookmarks", scroll(list))
    }

    fun history(filter: String): View {
        val list = body()
        fun fillIn(text: String) {
            list.removeAllViews()
            val visits = if (text.isBlank()) store.history() else {
                val words = text.lowercase().split(' ')
                store.history().filter { v -> words.all { it in "${v.url} ${v.title}".lowercase() } }
            }
            if (visits.isEmpty()) list.addView(empty(if (text.isBlank()) "Pages you visit will be listed here." else "Nothing in your history matches."))
            var day = ""
            // Each line is a view, so only the newest are listed. Searching reaches the rest.
            visits.take(150).forEach { v ->
                val on = DateUtils.formatDateTime(on, v.at, DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_SHOW_DATE)
                if (on != day) {
                    day = on
                    list.addView(kit.heading(if (DateUtils.isToday(v.at)) "Today" else on).margins(top = 20, bottom = 8))
                }
                list.addView(kit.line())
                list.addView(kit.item(kit.letter(mark(v.url, v.title)), v.title.ifEmpty { short(v.url) }, short(v.url),
                    kit.iconButton(R.drawable.ic_x, "Remove ${v.title}", 20, colors.quiet) { store.removeVisit(v.url); fillIn(text) }, 60) { this.on.closeOverlay(); this.on.go(v.url) })
            }
        }
        val search = field("Search history", filter) { fillIn(it) }
        fillIn(filter)
        return screen("History", kit.column(search.margins(20, 4, 20, 4), scroll(list).apply { layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f) }),
            kit.button("Clear") { on.askClear() })
    }

    private fun field(hint: String, value: String, change: (String) -> Unit) = EditText(on).apply {
        setText(value)
        this.hint = hint
        isSingleLine = true
        textSize = 16f
        typeface = Kit.font(on, 400)
        setTextColor(colors.text)
        setHintTextColor(colors.quiet)
        background = kit.shape(colors.frame, 14)
        setPadding(kit.dp(14), 0, kit.dp(14), 0)
        minimumHeight = kit.dp(48)
        addTextChangedListener(OnText { change(it) })
    }

    fun downloads(): View {
        val list = body()
        val shown = on.privateDownloads + store.downloads
        if (shown.isEmpty()) list.addView(empty("Files you download will be listed here."))
        shown.forEach { d ->
            val state = on.downloadState(d.id)
            val detail = when {
                state == null -> "No longer on this phone"
                state.status == DownloadManager.STATUS_SUCCESSFUL -> "${Formatter.formatShortFileSize(on, state.done)} · ${ago(d.at)}"
                state.status == DownloadManager.STATUS_FAILED -> "Didn’t finish. Press to try again."
                state.total > 0 -> "${Formatter.formatShortFileSize(on, state.done)} of ${Formatter.formatShortFileSize(on, state.total)}"
                else -> "Waiting to start"
            }
            list.addView(kit.line())
            list.addView(kit.item(kit.icon(R.drawable.ic_download), d.name, detail,
                kit.iconButton(R.drawable.ic_x, "Remove ${d.name} from this list", 20, colors.quiet) { on.forgetDownload(d.id) }, 60) {
                if (state?.status == DownloadManager.STATUS_SUCCESSFUL) on.openDownload(d.id) else if (state == null || state.status == DownloadManager.STATUS_FAILED) on.retryDownload(d)
            })
        }
        if (shown.any { on.downloadState(it.id)?.status in listOf(DownloadManager.STATUS_RUNNING, DownloadManager.STATUS_PENDING) }) {
            list.postDelayed({ if (list.isAttachedToWindow) on.refreshOverlay() }, 1000)
        }
        return screen("Downloads", scroll(list))
    }

    // Extensions

    private fun useful(tab: Tab) = on.addons.list().filter { it.enabled && (it.private || !tab.private) && (it.button || it.menu.isNotEmpty()) }

    /** Its own icon, or a common one if it is of a kind that Android can't draw. */
    private fun icon(addon: Addon, size: Int): View {
        val known = when (addon.id) {
            "ad-blocker@bloodkite" -> R.drawable.addon_ad_blocker
            "dark-pages@bloodkite" -> R.drawable.addon_dark_pages
            "cookie-notices@bloodkite" -> R.drawable.addon_cookie_notices
            "clean-links@bloodkite" -> R.drawable.addon_clean_links
            "video-speed@bloodkite" -> R.drawable.addon_video_speed
            else -> 0
        }
        val picture = ImageView(on).apply {
            layoutParams = LinearLayout.LayoutParams(kit.dp(size), kit.dp(size))
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        if (known != 0) return picture.apply { setImageResource(known) }
        val bitmap = addon.icon?.let { icon ->
            runCatching {
                if (icon.startsWith("data:")) Base64.decode(icon.substringAfter(','), Base64.DEFAULT).let { BitmapFactory.decodeByteArray(it, 0, it.size) }
                else BitmapFactory.decodeFile("${addon.root}/${icon.trimStart('/')}")
            }.getOrNull()
        } ?: return kit.icon(R.drawable.ic_puzzle, size)
        return picture.apply { setImageBitmap(bitmap) }
    }

    /** What the extensions that run here offer for this page. */
    fun addonMenu(tab: Tab): View = scroll(kit.column().apply {
        useful(tab).forEach { addon ->
            val item = kit.item(icon(addon, 28), addon.name, end = if (addon.badge.isEmpty()) null else kit.text(addon.badge, 14f, colors.accent, 700).apply { layoutParams = wrap() },
                height = 56, click = if (addon.button) ({ on.closeOverlay(); on.pressAddon(addon) }) else null)
            addView(item.apply { setPadding(kit.dp(20), 0, kit.dp(20), 0) })
            addon.menu.filter { it.enabled }.forEach { choice ->
                addView(kit.item(null, choice.title, height = 48) { on.closeOverlay(); on.addons.pressMenu(addon, choice) }.apply { setPadding(kit.dp(62), 0, kit.dp(20), 0) })
            }
        }
        entry(R.drawable.ic_puzzle, "All extensions", kit.icon(R.drawable.ic_chevron_right)) { on.openScreen { addons() } }
    })

    /** The pop-up of an extension, under its name. */
    fun popup(name: String, page: View): View {
        val size = page.layoutParams ?: ViewGroup.LayoutParams(kit.dp(320), kit.dp(200))
        // Most pages have a padding of 16, which puts their text under the name.
        page.layoutParams = LinearLayout.LayoutParams(size.width, size.height).apply { marginStart = kit.dp(4) }
        return kit.column(kit.row(kit.heading(name).weight(1f), kit.iconButton(R.drawable.ic_x, "Close", 20) { on.closeOverlay() })
            .apply { setPadding(kit.dp(20), 0, kit.dp(8), kit.dp(8)) }.fill(), page)
    }

    fun addons(): View {
        val list = body()
        val (ours, others) = on.addons.list().partition { it.ours }
        fun row(addon: Addon) {
            val switch = Switch(on).apply {
                isChecked = addon.enabled
                contentDescription = "Use ${addon.name}"
                thumbTintList = ColorStateList.valueOf(if (addon.enabled) colors.accent else colors.quiet)
                setOnCheckedChangeListener { _, now -> on.addons.enable(addon, now); on.refreshOverlay() }
            }
            list.addView(kit.line())
            list.addView(kit.item(icon(addon, 36), addon.name, if (addon.enabled) addon.description else "Off. ${addon.description}", switch, 76) { on.openScreen { addon(addon.uuid) } })
        }
        val old = when {
            !on.addons.works -> "Extensions can’t run on this phone."
            !Channel.works -> "Update Android System WebView in the Play Store. With the version on this phone, extensions can only block things from loading."
            !Channel.worlds -> "Update Android System WebView in the Play Store. With the version on this phone, extensions can’t change pages in full mode, only block things from loading."
            else -> null
        }
        list.addView(kit.text("Extensions change how pages look and work. Open pages follow when you reload them.", 15f, colors.quiet).margins(top = 4))
        if (old != null) list.addView(kit.text(old, 15f, weight = 600).margins(top = 12))
        list.addView(kit.heading("Made by us").margins(top = 24, bottom = 8))
        ours.forEach(::row)
        list.addView(kit.heading("Made by others").margins(top = 24, bottom = 8))
        others.forEach(::row)
        if (others.isEmpty()) list.addView(kit.text("None yet. Any developer can make one, in the same format as for Firefox and Chrome.", 15f, colors.quiet))
        list.addView(kit.button("Find in Mozilla’s collection", main = true, icon = R.drawable.ic_search) { on.openScreen { collection() } }.margins(top = 16))
        list.addView(kit.button("Add from a file", icon = R.drawable.ic_plus) { on.chooseAddon() }.margins(top = 10))
        list.addView(kit.button("How to make one") { on.closeOverlay(); on.openGuide() }.margins(top = 10))
        return screen("Extensions", scroll(list))
    }

    /** Mozilla's collection: the ones we tried, or what a search found. */
    fun collection(): View {
        val list = body()
        val from = on.addons.collection
        list.addView(kit.text("Thousands of extensions made for Firefox, straight from addons.mozilla.org. Some work here only in part. You’ll see what is missing before you add one.",
            15f, colors.quiet).margins(top = 4, bottom = 16))
        fun search() {
            on.hideKeyboard()
            from.search()
        }
        list.addView(kit.row(field("Search the collection", from.text) { from.text = it }.apply {
            imeOptions = EditorInfo.IME_ACTION_SEARCH
            setOnEditorActionListener { _, _, _ -> search(); true }
        }.weight(1f), kit.iconButton(R.drawable.ic_search, "Search") { search() }).fill())
        val found = from.found
        if (found != null) list.addView(kit.button("Back to the short list") { from.back() }.margins(top = 10))
        fun show(entries: List<Collection.Entry>) = entries.forEach { e ->
            val end = when {
                on.addons.list().any { it.id == e.id } -> kit.text("Added", 15f, colors.quiet)
                from.isComing(e) -> kit.text("Loading", 15f, colors.quiet)
                else -> kit.button("Add") { from.get(e) }.apply { contentDescription = "Add ${e.name}" }
            }.apply { layoutParams = wrap() }
            val more = listOfNotNull(if (e.entry == null) null else "%,d users".format(e.users) + if (e.missing.isEmpty()) "" else ". Works in part", e.summary.ifEmpty { null })
            list.addView(kit.line())
            list.addView(kit.item(null, e.name, more.joinToString("\n"), end, 72, e.page?.let { page -> { on.openOptions(page) } }))
        }
        when {
            from.busy -> list.addView(kit.text("Searching", 15f, colors.quiet).margins(top = 24))
            found == null -> {
                list.addView(kit.text("We tried these, and they do their work.", 15f, weight = 600).margins(top = 24, bottom = 8))
                show(from.tried)
            }
            else -> found.onSuccess {
                if (it.isEmpty()) list.addView(kit.text("Nothing found.", 15f, colors.quiet).margins(top = 24))
                else list.addView(kit.space(16))
                show(it)
            }.onFailure { list.addView(kit.text(it.message ?: "Mozilla’s collection can’t be reached.", 15f).margins(top = 24)) }
        }
        return screen("Mozilla’s collection", scroll(list))
    }

    /** One extension, with everything that can be changed about it. */
    fun addon(uuid: String): View {
        val addon = on.addons.list().find { it.uuid == uuid } ?: return addons()
        val list = body()
        list.addView(kit.text(addon.description, 16f).margins(top = 8, bottom = 16))
        fun toggle(title: String, detail: String, value: Boolean, set: (Boolean) -> Unit) {
            val switch = Switch(on).apply {
                isChecked = value
                contentDescription = title
                thumbTintList = ColorStateList.valueOf(if (value) colors.accent else colors.quiet)
                setOnCheckedChangeListener { _, now -> set(now); on.refreshOverlay() }
            }
            list.addView(kit.line())
            list.addView(kit.item(null, title, detail, switch, 72) { switch.toggle() })
        }
        toggle("Use it", if (addon.enabled) "On" else "Off", addon.enabled) { on.addons.enable(addon, it) }
        toggle("Use it in private tabs too", if (addon.ours) "It keeps no notes on the pages you visit." else "It could keep notes on the pages you visit.", addon.private) { on.addons.allowPrivate(addon, it) }
        if (addon.enabled && addon.options != null) {
            list.addView(kit.line())
            list.addView(kit.item(null, "Options", end = kit.icon(R.drawable.ic_chevron_right)) { on.openOptions(addon.options) })
        }
        list.addView(kit.line())
        if (!addon.ours) {
            if (addon.can.isNotEmpty()) list.addView(kit.text("It can:\n" + addon.can.joinToString("\n") { "•  $it" }, 15f, colors.quiet).margins(top = 16))
            list.addView(kit.text("Version ${addon.release}. We didn’t make it and haven’t checked it.", 15f, colors.quiet).margins(top = 16, bottom = 16))
            list.addView(kit.button("Remove") { on.addons.remove(addon); on.closeOverlay() })
        }
        return screen(addon.name, scroll(list))
    }

    // Settings

    fun settings(): View {
        val list = body()
        val s = store.settings
        fun change(with: Settings.() -> Settings) {
            store.settings = store.settings.with()
            on.settingsChanged()
        }
        fun section(title: String) = list.addView(kit.heading(title).margins(top = 24, bottom = 8))
        fun row(title: String, detail: String, end: View? = null, click: (() -> Unit)?) {
            list.addView(kit.line())
            list.addView(kit.item(null, title, detail, end, 72, click))
        }
        fun toggle(title: String, detail: String, value: Boolean, set: (Boolean) -> Unit) {
            val switch = Switch(on).apply {
                isChecked = value
                contentDescription = title
                thumbTintList = ColorStateList.valueOf(if (value) colors.accent else colors.quiet)
                setOnCheckedChangeListener { _, now ->
                    thumbTintList = ColorStateList.valueOf(if (now) colors.accent else colors.quiet)
                    set(now)
                }
            }
            row(title, detail, switch) { switch.toggle() }
        }
        fun <T> choice(title: String, now: T, options: List<T>, label: (T) -> String, detail: String? = null, set: (T) -> Unit) =
            row(title, listOfNotNull(label(now), detail).joinToString(". "), kit.icon(R.drawable.ic_chevron_right)) {
                AlertDialog.Builder(on).setTitle(title).setSingleChoiceItems(options.map(label).toTypedArray(), options.indexOf(now)) { d, i ->
                    d.dismiss()
                    set(options[i])
                    on.refreshOverlay()
                }.show()
            }

        section("Browsing")
        choice("Search with", s.search, SearchEngine.entries, { it.label }) { change { copy(search = it) } }
        toggle("Suggest searches while typing", "Sends what you type to DuckDuckGo. Never in private tabs.", s.searchSuggestions) { change { copy(searchSuggestions = it) } }
        on.addons.adBlocker()?.let { ads ->
            toggle("Block ads and trackers", "One of our extensions. You can turn it off for single sites there.", ads.enabled) { on.addons.enable(ads, it) }
        }
        choice("Theme", s.theme, Theme.entries, { it.label }) { change { copy(theme = it) } }
        list.addView(kit.line())
        val percent = kit.text("${s.textPercent}%", 16f)
        list.addView(kit.row(kit.text("Text size on pages").weight(1f), percent).apply { setPadding(0, kit.dp(14), 0, 0) })
        list.addView(SeekBar(on).apply {
            max = 12
            progress = (s.textPercent - 80) / 10
            contentDescription = "Text size on pages"
            minimumHeight = kit.dp(48)
            progressTintList = ColorStateList.valueOf(colors.accent)
            thumbTintList = ColorStateList.valueOf(colors.accent)
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(bar: SeekBar, value: Int, byUser: Boolean) { percent.text = "${80 + value * 10}%" }
                override fun onStartTrackingTouch(bar: SeekBar) = Unit
                override fun onStopTrackingTouch(bar: SeekBar) = change { copy(textPercent = 80 + bar.progress * 10) }
            })
        }.fill())
        row("Make this your browser", "Open links from other apps here.", kit.icon(R.drawable.ic_external_link)) { on.askDefaultBrowser() }

        section("Fast mode")
        if (on.blood.supported) {
            toggle("Open sites in fast mode", "Uses the light Blood engine. A page that asks for a password, plays video or is too demanding moves to full mode by itself. Blood is early: some pages look wrong, and its security hasn’t been checked by outsiders.",
                s.defaultEngine == Engine.Fast) { change { copy(defaultEngine = if (it) Engine.Fast else Engine.Full) } }
            val chosen = store.sites().mapValues { if (it.value == Engine.Fast) "Always in fast mode" else "Always in full mode" }
            val learned = store.learned().mapValues {
                if (it.value == SwitchReason.Password) "In full mode, because you may be signed in there" else "In full mode for now, because fast mode couldn’t handle it"
            }
            (chosen + learned).forEach { (site, mode) ->
                row(site, mode,
                    kit.iconButton(R.drawable.ic_x, "Forget the choice for $site", 20, colors.quiet) { store.forgetEngine(site); on.refreshOverlay() }, null)
            }
        } else {
            row("Not available on this phone", "The Blood engine needs a 64-bit Arm processor. Everything opens in full mode.", null, null)
        }

        section("Memory and speed")
        choice("Tabs kept awake", s.awakeTabs, listOf(1, 2, 3, 4, 6, 8, 12), { if (it == 1) "Only the one you’re reading" else "$it" },
            "Past this, the tab you used longest ago goes to sleep") { change { copy(awakeTabs = it) } }
        choice("Put unused tabs to sleep", s.sleepAfterMinutes, listOf(1, 5, 10, 30, 60, 0), { if (it == 0) "Never" else "After $it minute${if (it == 1) "" else "s"}" }) { change { copy(sleepAfterMinutes = it) } }
        toggle("Sleep every tab when I leave the app", "Only the tab you were reading stays awake.", s.sleepOnLeave) { change { copy(sleepOnLeave = it) } }
        toggle("Load images on Wi-Fi only", "In full mode. On mobile data, pages show no images.", s.imagesOnWifiOnly) { change { copy(imagesOnWifiOnly = it) } }

        section("Privacy")
        toggle("HTTPS-only mode", "Opens the secure version of every site, and asks first if a site has none.", s.httpsOnly) { change { copy(httpsOnly = it) } }
        toggle("Forget everything when I quit", "Adds Quit to the menu. It closes your tabs, clears history, cookies and saved files, and signs you out. Bookmarks and downloads stay.",
            s.clearOnQuit) { change { copy(clearOnQuit = it) } }
        toggle("Keep history", "Used for suggestions. It never leaves this phone.", s.keepHistory) { change { copy(keepHistory = it) } }
        row("Clear browsing data", "History, cookies, saved files, or all of them.", kit.icon(R.drawable.ic_chevron_right)) { on.askClear() }

        section("About")
        row("Bloodkite ${on.version()}", "An early test build. Uses the Blood Browser engine by Context.dev (MIT), Readability by Mozilla (Apache 2.0), Lucide icons (ISC) and the Atkinson Hyperlegible Next typeface (OFL).",
            kit.icon(R.drawable.ic_chevron_right)) { on.openScreen { licences() } }
        return screen("Settings", scroll(list))
    }

    fun licences(): View = screen("Licences", scroll(body().apply {
        addView(kit.text(on.assets.open("licences.txt").bufferedReader().readText(), 14f).apply { setTextIsSelectable(true) })
    }))

    private fun scroll(content: View, fillHeight: Boolean = false) = ScrollView(on).apply {
        isFillViewport = fillHeight
        addView(content, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
    }
}

class OnText(private val change: (String) -> Unit) : android.text.TextWatcher {
    override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) = Unit
    override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) = Unit
    override fun afterTextChanged(s: android.text.Editable) = change(s.toString())
}
