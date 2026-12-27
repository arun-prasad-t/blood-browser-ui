package com.bloodkite.browser

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.app.DownloadManager
import android.app.UiModeManager
import android.app.role.RoleManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Debug
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.Settings as PhoneSettings
import android.text.InputType
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.CookieManager
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebStorage
import android.webkit.WebView
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.webkit.ProfileStore
import com.bloodkite.browser.Tab.Notice
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Download
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.Theme
import com.bloodkite.browser.page.Failure
import com.bloodkite.browser.page.FastPage
import com.bloodkite.browser.page.FullPage
import com.bloodkite.browser.page.FullPageActivity
import com.bloodkite.browser.page.Held
import com.bloodkite.browser.page.Media
import com.bloodkite.browser.page.Page
import com.bloodkite.browser.page.PageHost
import com.bloodkite.browser.page.SwitchReason
import com.bloodkite.browser.ui.Kit
import com.bloodkite.browser.ui.OnText
import com.bloodkite.browser.ui.Palette
import com.bloodkite.browser.ui.Screens
import com.bloodkite.browser.ui.margins
import com.bloodkite.browser.ui.weight
import org.json.JSONArray
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** The browser's one window: a page, the address bar below it, and whatever screen is open on top. */
class MainActivity : Activity(), FullPageActivity {
    private val app get() = application as App
    val store get() = app.store
    val blood get() = app.blood
    val tabs by lazy { Tabs(store) }

    /** Downloads made in private tabs. They are listed until the app closes, and never saved. */
    val privateDownloads = ArrayList<Download>()

    private lateinit var kit: Kit
    private lateinit var screens: Screens
    private lateinit var root: FrameLayout
    private lateinit var content: FrameLayout
    private lateinit var notice: FrameLayout
    private lateinit var findBar: LinearLayout
    private lateinit var findCount: TextView
    private lateinit var findText: EditText
    private lateinit var bar: LinearLayout
    private lateinit var address: EditText
    private lateinit var progress: ProgressBar
    private lateinit var cover: FrameLayout
    private var fullScreen: View? = null
    private var hideFullScreen: () -> Unit = {}

    /** Whether the video there is wide, as soon as the page says so. */
    private var fullScreenWide: Boolean? = null
    private var rebuildLater = false

    /** The page that the media notification belongs to. */
    private var player: FullPage? = null

    /** Screens open on top, oldest first. Kept as recipes, so going back shows them up to date. */
    private val overlays = ArrayList<() -> View>()
    private var sheet = false
    private var typing = false

    /** [address] loses focus while the bar is filled again, which isn't the end of typing. */
    private var filling = false
    private var searches = emptyList<String>()

    private val main = Handler(Looper.getMainLooper())
    private val background = Executors.newFixedThreadPool(2) { Thread(it, "background").apply { isDaemon = true } }
    private val requests = AtomicInteger(100)
    private val permissionAnswers = HashMap<Int, (Boolean) -> Unit>()
    private var fileAnswer: ValueCallback<Array<Uri>>? = null

    /** Cookies of private tabs, one set for each engine, gone when the last private tab closes. */
    private var privateProfile: String? = null
    private var privateContext: String? = null

    override val activity: Activity get() = this

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        applyTheme()
        forgetOldPrivateProfiles()
        blood.onExit = ::bloodStopped
        blood.onBrowserEvent = com.bloodkite.browser.blood.Blood.Listener(::browserEvent)
        tabs.restore()
        build()
        show()
        if (state == null) handle(intent)
        main.postDelayed(object : Runnable {
            override fun run() {
                tabs.tidy()
                main.postDelayed(this, 30_000)
            }
        }, 30_000)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    private fun handle(intent: Intent) {
        if (intent.action == SHOW_PLAYING) {
            val tab = tabs.all.find { it.page != null && it.page === player } ?: return
            if (tab !== tabs.selected) open(tab)
            return
        }
        val text = when (intent.action) {
            Intent.ACTION_VIEW -> intent.dataString?.takeIf(Address::isWeb)
            Intent.ACTION_WEB_SEARCH -> intent.getStringExtra("query")
            Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)?.let { shared -> Regex("https?://\\S+").find(shared)?.value ?: shared }
            else -> null
        } ?: return
        closeAll()
        val url = Address.resolve(text, store.settings.search) ?: return
        if (!tabs.selected.isStart || tabs.selected.private) select(Tab(false).also(tabs::add))
        go(url)
    }

    // Look

    private fun palette(): Palette {
        if (tabs.selected.private) return Palette.Private
        val dark = when (store.settings.theme) {
            Theme.Dark -> true
            Theme.Light -> false
            Theme.System -> resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        }
        return if (dark) Palette.Dark else Palette.Light
    }

    private fun applyTheme() {
        if (Build.VERSION.SDK_INT < 31) return
        getSystemService(UiModeManager::class.java).setApplicationNightMode(when (store.settings.theme) {
            Theme.System -> UiModeManager.MODE_NIGHT_AUTO
            Theme.Light -> UiModeManager.MODE_NIGHT_NO
            Theme.Dark -> UiModeManager.MODE_NIGHT_YES
        })
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun build() {
        kit = Kit(this, palette())
        screens = Screens(this, kit)
        val colors = kit.colors
        content = FrameLayout(this).apply { setBackgroundColor(colors.surface) }
        notice = FrameLayout(this).apply { setBackgroundColor(colors.frame) }
        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            progressTintList = android.content.res.ColorStateList.valueOf(colors.accent)
            progressBackgroundTintList = android.content.res.ColorStateList.valueOf(colors.frame)
            layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, kit.dp(3))
            contentDescription = "Loading"
        }
        address = EditText(this).apply {
            background = null
            textSize = 16f
            typeface = Kit.font(context, 400)
            setTextColor(colors.text)
            setHintTextColor(colors.quiet)
            hint = if (tabs.selected.private) "Private search" else "Search or type"
            contentDescription = "Address bar"
            isSingleLine = true
            setSelectAllOnFocus(true)
            setPadding(0, 0, 0, 0)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            imeOptions = EditorInfo.IME_ACTION_GO or EditorInfo.IME_FLAG_NO_FULLSCREEN or
                if (tabs.selected.private) EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0
            setOnFocusChangeListener { _, focused -> if (!filling) post { if (focused) startTyping() else if (!hasFocus()) stopTyping() } }
            setOnEditorActionListener { _, action, event ->
                if (action == EditorInfo.IME_ACTION_GO || event?.action == KeyEvent.ACTION_DOWN) {
                    Address.resolve(text.toString(), store.settings.search)?.let(::go)
                }
                true
            }
            addTextChangedListener(OnText { if (typing) suggest(it) })
        }
        bar = kit.row()
        barShows = null
        fillBar()

        findCount = kit.text("", 14f, colors.quiet)
        findText = EditText(this).apply {
            hint = "Find on this page"
            background = null
            textSize = 16f
            typeface = Kit.font(context, 400)
            setTextColor(colors.text)
            setHintTextColor(colors.quiet)
            isSingleLine = true
            imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_FULLSCREEN
            addTextChangedListener(OnText { text -> tabs.selected.page?.find(text); if (text.isEmpty()) findCount.text = "" })
            setOnEditorActionListener { _, _, _ -> tabs.selected.page?.findNext(true); true }
        }
        findBar = kit.row(findText.weight(1f, kit.dp(48)), findCount,
            kit.iconButton(R.drawable.ic_chevron_down, "Previous match") { tabs.selected.page?.findNext(false) }.apply { rotation = 180f },
            kit.iconButton(R.drawable.ic_chevron_down, "Next match") { tabs.selected.page?.findNext(true) },
            kit.iconButton(R.drawable.ic_x, "Close search") { stopFind() }).apply {
            setBackgroundColor(colors.frame)
            setPadding(kit.dp(16), kit.dp(4), kit.dp(6), 0)
            visibility = View.GONE
        }
        cover = FrameLayout(this).apply { visibility = View.GONE }
        val column = kit.column(content.apply { layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f) }, notice.margins(), findBar, progress, bar)
        root = FrameLayout(this).apply {
            setBackgroundColor(colors.frame)
            // Takes the first focus, which would otherwise go to the address bar and open the keyboard.
            isFocusableInTouchMode = true
            defaultFocusHighlightEnabled = false
            addView(column, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(cover, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
        setContentView(root)
        fitToScreen(column)
    }

    /** Keeps everything clear of the status bar, the navigation bar and the keyboard. */
    private fun fitToScreen(column: View) {
        if (Build.VERSION.SDK_INT < 30) return
        window.setDecorFitsSystemWindows(false)
        val light = if (kit.colors.isDark) 0 else WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(light, WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS)
        root.setOnApplyWindowInsetsListener { _, insets ->
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            val bottom = maxOf(bars.bottom, insets.getInsets(WindowInsets.Type.ime()).bottom)
            for (view in listOf(column, cover)) view.setPadding(bars.left, bars.top, bars.right, bottom)
            WindowInsets.CONSUMED
        }
        root.requestApplyInsets()
    }

    private fun rebuild() {
        // New views would push a video off the whole screen, and turning the phone for one is when this is called.
        if (fullScreen != null) {
            rebuildLater = true
            return
        }
        typing = false
        content.removeAllViews()
        cover.removeAllViews()
        build()
        show()
        if (overlays.isNotEmpty()) refreshOverlay()
    }

    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        rebuild()
    }

    // The bar

    /** What the bar was last filled for. */
    private var barShows: List<Any>? = null

    private fun fillBar() {
        val tab = tabs.selected
        val colors = kit.colors
        val fast = !typing && !tab.isStart && engineOf(tab) == Engine.Fast
        val icon = when {
            typing || tab.isStart || !Address.isWeb(tab.url) || tab.failure != null -> R.drawable.ic_search
            tab.url.startsWith("https://") -> R.drawable.ic_lock
            else -> R.drawable.ic_triangle_alert
        }
        // A page that loads reports often. New buttons each time would lose the touch of someone pressing one.
        val shows = listOf(typing, fast, icon, tabs.shown.size)
        if (shows == barShows) return
        barShows = shows
        filling = true
        bar.removeAllViews()
        (address.parent as? ViewGroup)?.removeView(address)
        val lead = kit.icon(icon, 16).apply {
            (layoutParams as LinearLayout.LayoutParams).marginEnd = kit.dp(10)
            contentDescription = when (icon) {
                R.drawable.ic_lock -> "Secure connection"
                R.drawable.ic_triangle_alert -> "Not secure"
                else -> null
            }
        }
        val field = kit.row(lead, address.weight(1f, MATCH_PARENT),
            if (fast) kit.icon(R.drawable.ic_gauge, 16, colors.accent).apply { contentDescription = "Fast mode" } else null,
            if (typing) kit.iconButton(R.drawable.ic_x, "Clear", 18) { address.setText("") } else null).apply {
            setPadding(kit.dp(14), 0, if (typing) 0 else kit.dp(14), 0)
            background = kit.shape(colors.surface, 14, if (typing) colors.accent else 0, 2)
            setOnClickListener { address.requestFocus() }
        }
        bar.addView(field.weight(1f, kit.dp(48)).apply { (layoutParams as LinearLayout.LayoutParams).marginEnd = if (typing) kit.dp(4) else 0 })
        if (!typing) {
            val count = tabs.shown.size
            bar.addView(FrameLayout(this).apply {
                layoutParams = LinearLayout.LayoutParams(kit.dp(48), kit.dp(48))
                contentDescription = "$count tab${if (count == 1) "" else "s"} open"
                accessibilityDelegate = Kit.asButton
                background = kit.press(null, 10)
                addView(kit.text(if (count > 99) ":D" else "$count", 13f, weight = 700).apply {
                    gravity = Gravity.CENTER
                    includeFontPadding = false
                    minWidth = kit.dp(24)
                    background = kit.shape(0, 7, colors.text, 2)
                }, FrameLayout.LayoutParams(WRAP_CONTENT, kit.dp(24), Gravity.CENTER))
                setOnClickListener { openScreen { tabs() } }
            })
            bar.addView(kit.iconButton(R.drawable.ic_ellipsis_vertical, "Menu") { openSheet { screens.menu(tabs.selected) } })
        }
        bar.setPadding(kit.dp(12), kit.dp(5), kit.dp(6), kit.dp(8))
        filling = false
    }

    private fun showAddress() {
        // Filling the bar would close the keyboard under someone's fingers.
        if (!typing) {
            fillBar()
            address.setText(tabs.selected.let { if (it.isStart) "" else Address.display(it.url) })
        }
        val percent = tabs.selected.progress
        progress.progress = percent
        progress.visibility = if (percent < 100) View.VISIBLE else View.INVISIBLE
    }

    private fun startTyping() {
        if (typing) return
        stopFind()
        typing = true
        searches = emptyList()
        val url = tabs.selected.url
        fillBar()
        address.setText(url)
        address.requestFocus()
        address.selectAll()
        showContent()
        address.post { getSystemService(InputMethodManager::class.java).showSoftInput(address, 0) }
    }

    private fun stopTyping() {
        if (typing) endTyping()
    }

    private fun endTyping() {
        typing = false
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(address.windowToken, 0)
        address.clearFocus()
        showAddress()
        showContent()
    }

    private fun suggest(text: String) {
        showContent()
        if (!store.settings.searchSuggestions || tabs.selected.private || text.isBlank() || Address.isWeb(text)) {
            searches = emptyList()
            return
        }
        main.removeCallbacksAndMessages(SUGGEST)
        main.postAtTime({
            background.execute {
                val found = runCatching {
                    val c = URL("https://duckduckgo.com/ac/?type=list&q=${Uri.encode(text)}").openConnection() as HttpURLConnection
                    c.connectTimeout = 3000
                    c.readTimeout = 3000
                    val list = JSONArray(c.inputStream.bufferedReader().use { it.readText() }).getJSONArray(1)
                    List(minOf(3, list.length())) { list.getString(it) }
                }.getOrDefault(emptyList())
                main.post {
                    if (typing && address.text.toString() == text) {
                        searches = found
                        showContent()
                    }
                }
            }
        }, SUGGEST, android.os.SystemClock.uptimeMillis() + 180)
    }

    // What the middle of the screen shows

    fun show() {
        val wanted = if (tabs.selected.private) Palette.Private else if (kit.colors === Palette.Private) palette() else kit.colors
        if (wanted !== kit.colors) return rebuild()
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(!tabs.selected.private)
        showAddress()
        showContent()
        showNotice()
    }

    private fun showContent() {
        val tab = tabs.selected
        val text = address.text.toString()
        val failure = tab.failure
        val view = when {
            typing && text.isNotBlank() && text != tab.url -> screens.suggestions(text, if (tab.private) emptyList() else store.suggest(text, 5), searches,
                tabs.shown.filter { !it.isStart && it !== tab }.find { t -> "${t.title} ${t.url}".contains(text.trim(), true) })
            tab.isStart -> if (tab.private) screens.startPrivate() else screens.start()
            failure != null -> screens.failed(tab, failure)
            else -> tab.page?.view ?: return
        }
        // A page that is taken off the screen stops its video. One that plays is moved out of view instead.
        val playing = player?.takeIf { it.playing && it.view !== view }?.view
        val wanted = listOfNotNull(playing, view)
        playing?.translationX = AWAY
        view.translationX = 0f
        if (List(content.childCount, content::getChildAt) == wanted) return
        for (i in content.childCount - 1 downTo 0) if (content.getChildAt(i) !== playing) content.removeViewAt(i)
        for (v in wanted) if (v.parent !== content) {
            (v.parent as? ViewGroup)?.removeView(v)
            content.addView(v, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
    }

    private fun showNotice() {
        val tab = tabs.selected
        notice.removeAllViews()
        val kind = tab.notice ?: return
        val site = Address.display(tab.url)
        val signIn = " If you were signed in here, you may need to sign in again."
        val text = when (kind) {
            Notice.FullOnce -> "This tab is now in full mode.$signIn"
            Notice.FullAlways -> "$site will always open in full mode.$signIn"
            Notice.FullForPassword -> "This page asks for a password, so it opened in full mode. Fast mode is too new to trust with passwords."
            Notice.FullAfterCrash -> "Fast mode couldn’t show this page, so it opened in full mode."
            Notice.FastOnce -> "This tab is now in fast mode.$signIn"
            Notice.FastAlways -> "$site will always open in fast mode.$signIn"
            Notice.MediaInFast -> "Fast mode can’t play video. Full mode uses your phone’s own web engine. It plays video and needs more memory."
        }
        fun close() {
            tab.notice = null
            showNotice()
        }
        val always = kit.button("Always for this site") {
            val engine = if (kind == Notice.MediaInFast) Engine.Full else engineOf(tab)
            switchEngine(tab, engine, true)
        }
        val buttons = when (kind) {
            Notice.MediaInFast -> listOf(kit.button("Play in full mode", true) { switchEngine(tab, Engine.Full, false) }, always)
            Notice.FullOnce, Notice.FullAfterCrash -> listOf(always, kit.button("Back to fast mode") { switchEngine(tab, Engine.Fast, false) })
            Notice.FullAlways -> listOf(kit.button("Back to fast mode") { switchEngine(tab, Engine.Fast, false) })
            Notice.FastOnce -> listOf(always, kit.button("Back to full mode") { switchEngine(tab, Engine.Full, false) })
            Notice.FastAlways -> listOf(kit.button("Back to full mode") { switchEngine(tab, Engine.Full, false) })
            Notice.FullForPassword -> emptyList()
        }
        val card = kit.column(kit.row(kit.text(text, 15f).weight(1f), kit.iconButton(R.drawable.ic_x, "Close this message", 18) { close() }).apply { gravity = Gravity.TOP })
        if (buttons.isNotEmpty()) {
            card.addView(Wrap(this, kit.dp(10)).apply { buttons.forEach(::addView) }.margins(top = 12, right = 8))
        }
        card.setPadding(kit.dp(16), kit.dp(12), kit.dp(8), kit.dp(14))
        card.background = kit.shape(kit.colors.surface, 12, kit.colors.line)
        notice.addView(card, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { setMargins(kit.dp(8), kit.dp(8), kit.dp(8), kit.dp(4)) })
    }

    // Screens on top

    fun openScreen(build: Screens.() -> View) {
        sheet = false
        overlays += { screens.build() }
        refreshOverlay()
    }

    private fun openSheet(build: () -> View) {
        overlays.clear()
        overlays += build
        sheet = true
        refreshOverlay()
    }

    fun refreshOverlay() {
        val build = overlays.lastOrNull() ?: return closeAll()
        val old = cover.getChildAt(0)
        val at = findScroll(old)?.scrollY ?: 0
        cover.removeAllViews()
        val view = build()
        if (sheet) {
            cover.setBackgroundColor(0x80241A23.toInt())
            cover.setOnClickListener { closeOverlay() }
            view.setPadding(0, kit.dp(20), 0, kit.dp(16))
            view.background = android.graphics.drawable.GradientDrawable().apply {
                setColor(kit.colors.surface)
                val r = kit.dp(22).toFloat()
                cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
            }
            view.isClickable = true
            cover.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM))
        } else {
            cover.setBackgroundColor(kit.colors.surface)
            cover.setOnClickListener(null)
            cover.isClickable = true
            cover.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
        cover.visibility = View.VISIBLE
        // Screen readers and keyboards must not reach what is covered.
        root.getChildAt(0).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        if (old != null && at > 0) findScroll(view)?.let { s -> s.post { s.scrollTo(0, at) } }
    }

    private fun findScroll(view: View?): android.widget.ScrollView? = when (view) {
        is android.widget.ScrollView -> view
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { findScroll(view.getChildAt(it)) }
        else -> null
    }

    fun closeOverlay() {
        overlays.removeLastOrNull()
        if (overlays.isEmpty()) closeAll() else refreshOverlay()
    }

    private fun closeAll() {
        overlays.clear()
        sheet = false
        cover.removeAllViews()
        cover.visibility = View.GONE
        root.getChildAt(0).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(root.windowToken, 0)
    }

    @Deprecated("Android's own replacement needs API 33")
    @SuppressLint("GestureBackNavigation") // The manifest opts out of the new callback.
    override fun onBackPressed() {
        val tab = tabs.selected
        val opener = tab.opener
        when {
            fullScreen != null -> showFullScreen(null) {}
            overlays.isNotEmpty() -> closeOverlay()
            typing -> endTyping()
            findBar.visibility == View.VISIBLE -> stopFind()
            tab.failure != null && tab.page?.canGoBack != true -> {
                tab.failure = null
                home(tab)
            }
            tab.failure != null -> {
                tab.failure = null
                tab.page?.back()
                show()
            }
            tab.page?.canGoBack == true -> tab.page?.back()
            opener != null && opener in tabs.all -> closeTab(tab, false)
            !tab.isStart -> home(tab)
            tab.private && tabs.all.any { !it.private } -> showOtherKind()
            else -> moveTaskToBack(true)
        }
    }

    /** Back to the start page, in the same tab. */
    private fun home(tab: Tab) {
        tab.page?.destroy()
        tab.page = null
        tab.state = null
        tab.url = ""
        tab.title = ""
        tab.engine = null
        tab.notice = null
        tab.progress = 100
        tabs.save()
        show()
    }

    // Tabs

    fun engineOf(tab: Tab): Engine = if (!blood.supported) Engine.Full else tab.page?.engine ?: tab.engine ?: store.engineFor(tab.url)

    fun newTab(private: Boolean) {
        if (private && !FullPage.privateTabsSupported()) {
            // Without its own cookie jar a private tab would share the ordinary one, which is worse than none.
            AlertDialog.Builder(this).setTitle("Private tabs need an update")
                .setMessage("Update Android System WebView in the Play Store, then try again. This version can’t keep private cookies apart.")
                .setPositiveButton(android.R.string.ok, null).show()
            return
        }
        val tab = tabs.all.find { it.isStart && it.private == private } ?: Tab(private).also(tabs::add)
        select(tab)
        address.requestFocus()
    }

    override fun newWindow(): WebView? {
        val from = tabs.selected
        val tab = Tab(from.private).apply { opener = from; engine = Engine.Full }
        tabs.add(tab)
        val page = makePage(tab, Engine.Full) as? FullPage ?: return null
        tab.page = page
        tab.url = "about:blank"
        main.post { select(tab) }
        return page.view
    }

    override fun closeWindow(view: WebView) {
        tabs.all.find { it.page?.view === view }?.let { closeTab(it, false) }
    }

    fun open(tab: Tab) {
        closeAll()
        if (typing) endTyping()
        select(tab)
    }

    private fun select(tab: Tab) {
        val old = tabs.selected
        if (old !== tab) {
            showFullScreen(null) {}
            old.page?.hidden()
            if (old.isStart && old in tabs.all && old.private == tab.private) tabs.all.remove(old)
        }
        stopFind()
        tabs.select(tab)
        tab.page?.shown()
        if (tab.asleep) wake(tab)
        tabs.tidy()
        tabs.save()
        show()
    }

    private fun wake(tab: Tab) {
        val engine = engineOf(tab)
        // A private tab whose cookies are gone starts over with new ones. It must never get the ordinary ones.
        if (engine == Engine.Fast && tab.private && privateContext == null) return load(tab, tab.url)
        val page = makePage(tab, engine) ?: return
        tab.page = page
        val state = tab.state
        tab.state = null
        if (state == null || !page.restore(state)) page.load(tab.url)
    }

    fun sleep(tab: Tab) {
        tabs.sleep(tab)
        refreshOverlay()
    }

    fun sleepOthers() {
        tabs.sleepOthers()
        refreshOverlay()
    }

    fun closeTab(tab: Tab, fromList: Boolean) {
        val wasSelected = tab === tabs.selected
        val next = tabs.remove(tab)
        tab.page?.destroy()
        tab.page = null
        if (tab.private && tabs.all.none { it.private }) endPrivate()
        if (wasSelected) select(next) else {
            tabs.save()
            showAddress()
        }
        if (fromList) refreshOverlay()
    }

    fun showOtherKind() {
        val private = tabs.selected.private
        val stay = overlays.isNotEmpty()
        tabs.all.filter { it.private != private }.maxByOrNull { it.used }?.let(::select)
        if (stay) refreshOverlay()
    }

    private fun privateProfile() = privateProfile ?: "private-${System.currentTimeMillis()}".also {
        ProfileStore.getInstance().getOrCreateProfile(it)
        privateProfile = it
    }

    private fun endPrivate() {
        privateContext?.let(blood::dropContext)
        privateContext = null
        val name = privateProfile ?: return
        privateProfile = null
        ProfileStore.getInstance().getProfile(name)?.apply {
            cookieManager.removeAllCookies(null)
            cookieManager.flush()
            webStorage.deleteAllData()
            geolocationPermissions.clearAll()
        }
        // The files themselves can only be deleted before the profile is used again: at the next start.
    }

    private fun forgetOldPrivateProfiles() {
        if (!FullPage.privateTabsSupported()) return
        val profiles = ProfileStore.getInstance()
        profiles.allProfileNames.filter { it.startsWith("private-") }.forEach { runCatching { profiles.deleteProfile(it) } }
    }

    private fun makePage(tab: Tab, engine: Engine): Page? {
        val host = Host(tab)
        if (engine == Engine.Fast) return FastPage(host, this, blood, { store.settings }, if (tab.private) privateContext else null)
        return try {
            FullPage(host, this, { store.settings }, app.blocklist, if (tab.private) privateProfile() else null)
        } catch (e: RuntimeException) {
            android.util.Log.e("Browser", "WebView is missing", e)
            toast("Android System WebView is missing or being updated. Try again in a minute.")
            null
        }
    }

    // Opening addresses

    fun go(url: String) {
        if (typing) endTyping()
        closeAll()
        load(tabs.selected, url)
        show()
    }

    private fun load(tab: Tab, url: String) {
        if (Address.site(url) != Address.site(tab.url)) tab.engine = null
        tab.failure = null
        tab.notice = null
        val engine = if (!blood.supported) Engine.Full else tab.engine ?: store.engineFor(url)
        // Private fast tabs need cookies of their own before the page is made.
        if (engine == Engine.Fast && tab.private && privateContext == null) {
            tab.url = url
            blood.newContext { made ->
                if (made == null) switched(tab, Engine.Full, Notice.FullAfterCrash)
                else {
                    privateContext = made
                    if (tab in tabs.all && tab.url == url) load(tab, url)
                }
            }
            return
        }
        if (tab.page?.engine != engine) {
            tab.page?.destroy()
            tab.page = makePage(tab, engine)
            tab.state = null
        }
        tab.url = url
        tab.page?.load(url)
        tabs.save()
        if (tab === tabs.selected) show()
    }

    fun reload() {
        val tab = tabs.selected
        if (tab.failure != null || tab.page == null) load(tab, tab.failure?.url ?: tab.url) else tab.page?.reload()
    }

    /** Opens the tab's page in the other engine, for this tab or from now on for the whole site. */
    fun switchEngine(tab: Tab, engine: Engine, always: Boolean) {
        if (always) {
            tab.engine = null
            store.rememberEngine(tab.url, engine)
        } else {
            tab.engine = engine
            // "Back to ..." takes back an "Always" too. Playing one video doesn't.
            if (tab.notice != Notice.MediaInFast && store.siteChoice(tab.url).let { it != null && it != engine }) Address.site(tab.url)?.let(store::forgetEngine)
        }
        switched(tab, engine, when {
            engine == Engine.Fast -> if (always) Notice.FastAlways else Notice.FastOnce
            else -> if (always) Notice.FullAlways else Notice.FullOnce
        })
    }

    private fun switched(tab: Tab, engine: Engine, why: Notice) {
        val same = tab.page?.engine == engine
        if (!same) {
            tab.engine = tab.engine ?: engine
            load(tab, tab.url)
        }
        tab.notice = why
        if (tab === tabs.selected) show()
    }

    /** The engine's front process ended, for example because Android needed its memory. */
    private fun bloodStopped() {
        privateContext = null
        val lost = tabs.all.filter { it.page?.engine == Engine.Fast }
        lost.forEach(tabs::sleep)
        if (tabs.selected in lost) {
            val tab = tabs.selected
            // Try the engine once more. If it stops again at once, the page is likely the cause.
            val now = System.currentTimeMillis()
            if (now - lastBloodStop < 20_000) switched(tab, Engine.Full, Notice.FullAfterCrash) else {
                wake(tab)
                show()
            }
            lastBloodStop = now
        }
    }

    private var lastBloodStop = 0L

    private fun browserEvent(method: String, params: org.json.JSONObject) {
        when (method) {
            // A window that a fast page opened. It becomes a tab, and the engine's own window goes.
            "Target.targetInfoChanged" -> {
                val info = params.getJSONObject("targetInfo")
                val url = info.optString("url")
                if (!info.has("openerId") || info.optBoolean("attached") || !Address.isWeb(url)) return
                blood.send("Target.closeTarget", org.json.JSONObject().put("targetId", info.getString("targetId")))
                Host(tabs.selected).openTab(url)
            }
            "Browser.downloadWillBegin" -> Host(tabs.selected).onDownload(params.getString("url"), params.optString("suggestedFilename"), null, null)
        }
    }

    override fun onRendererGone() {
        // Called while a view is still on the stack, so the views are destroyed a moment later.
        main.post {
            showFullScreen(null) {}
            tabs.all.filter { it.page?.engine == Engine.Full }.forEach(tabs::sleep)
            if (tabs.selected.asleep) wake(tabs.selected)
            show()
        }
    }

    private inner class Host(private val tab: Tab) : PageHost {
        private val current get() = tab === tabs.selected

        override fun onAddress(url: String) {
            if (url == "about:blank" && tab.url.isNotEmpty()) return
            val moved = url != tab.url
            if (moved && Address.site(url) != Address.site(tab.url)) {
                tab.engine = null
                tab.notice = null
            }
            if (moved) tab.title = ""
            tab.url = url
            tab.failure = null
            if (!tab.private) {
                if (moved || lastVisit != url) store.visit(url, tab.title)
                lastVisit = url
                tabs.save()
            }
            // A link or redirect can lead to a site that has its own engine.
            val choice = store.siteChoice(url)
            if (tab.page?.engine == Engine.Fast && tab.engine == null && choice == Engine.Full) return load(tab, url)
            if (current) show()
        }

        private var lastVisit = ""

        override fun onTitle(title: String) {
            if (title == tab.title) return
            tab.title = title
            if (!tab.private) {
                store.setTitle(tab.url, title)
                tabs.save()
            }
        }

        override fun onProgress(percent: Int) {
            tab.progress = percent
            if (!current) return
            progress.progress = percent
            progress.visibility = if (percent < 100) View.VISIBLE else View.INVISIBLE
        }

        override fun onNavigationChanged() = Unit

        override fun onFailure(url: String, failure: Failure, detail: String) {
            tab.url = url
            tab.failure = Tab.Failed(url, failure, detail)
            if (current) show()
        }

        override fun onFound(current: Int, total: Int) {
            findCount.text = if (total == 0) "None" else "$current of $total"
        }

        override fun onHeld(held: Held) {
            val items = ArrayList<Pair<String, () -> Unit>>()
            held.link?.let { link ->
                if (Address.isWeb(link)) {
                    items += "Open in new tab" to { openTab(link, false) }
                    if (FullPage.privateTabsSupported()) items += "Open in private tab" to { select(Tab(true).also(tabs::add)); go(link) }
                    if (blood.supported) {
                        val other = if (engineOf(tab) == Engine.Fast) Engine.Full else Engine.Fast
                        items += "Open in ${other.name.lowercase()} mode" to {
                            select(Tab(tab.private).also { it.opener = tab; tabs.add(it) })
                            tabs.selected.url = link
                            tabs.selected.engine = other
                            load(tabs.selected, link)
                        }
                    }
                    items += "Share link" to { share(link) }
                }
                items += "Copy link" to { copy(link) }
            }
            held.image?.let { image ->
                if (Address.isWeb(image)) items += "Open image" to { openTab(image) }
                items += "Save image" to { onDownload(image, null, null, null) }
            }
            AlertDialog.Builder(this@MainActivity).setTitle((held.link ?: held.image)?.take(120))
                .setItems(items.map { it.first }.toTypedArray()) { _, i -> items[i].second() }.show()
        }

        override fun onSwitchNeeded(reason: SwitchReason) {
            when (reason) {
                SwitchReason.Media -> {
                    if (tab.notice == Notice.MediaInFast) return
                    tab.notice = Notice.MediaInFast
                    if (current) showNotice()
                }
                SwitchReason.Password -> {
                    tab.engine = Engine.Full
                    switched(tab, Engine.Full, Notice.FullForPassword)
                }
                SwitchReason.Crash -> {
                    tab.engine = Engine.Full
                    switched(tab, Engine.Full, Notice.FullAfterCrash)
                }
            }
        }

        override fun takesOver(url: String, byGesture: Boolean): Boolean {
            if (Address.isWeb(url)) {
                val toFast = blood.supported && tab.engine == null && store.siteChoice(url) == Engine.Fast && tab.page?.engine == Engine.Full
                if (toFast) main.post { load(tab, url) }
                return toFast
            }
            if (url.startsWith("about:") || url.startsWith("data:") || url.startsWith("blob:")) return false
            if (byGesture) openInApp(url)
            return true
        }

        override fun openTab(url: String) = openTab(url, true)

        private fun openTab(url: String, show: Boolean) {
            val made = Tab(tab.private).apply { opener = tab }
            tabs.add(made)
            if (show) {
                select(made)
                load(made, url)
            } else {
                // Opened later, when the person looks at it.
                made.url = url
                tabs.save()
                showAddress()
                toast("Opened in a new tab")
            }
        }

        override fun onDownload(url: String, name: String?, type: String?, agent: String?) = download(url, name, type, agent, tab)
    }

    /** Links like `mailto:` and `intent:` that belong to other apps. Asks first. */
    private fun openInApp(url: String) {
        val intent = runCatching {
            if (url.startsWith("intent:")) Intent.parseUri(url, Intent.URI_INTENT_SCHEME).apply {
                // A page may name an app, but must not reach into parts of it that aren't meant for links.
                addCategory(Intent.CATEGORY_BROWSABLE)
                component = null
                selector = null
                flags = Intent.FLAG_ACTIVITY_NEW_TASK
            } else Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE)
        }.getOrNull() ?: return
        val fallback = intent.getStringExtra("browser_fallback_url")?.takeIf(Address::isWeb)
        AlertDialog.Builder(this).setMessage("${Address.display(tabs.selected.url)} wants to open another app.")
            .setPositiveButton("Open") { _, _ ->
                try {
                    startActivity(intent)
                } catch (_: ActivityNotFoundException) {
                    if (fallback != null) go(fallback) else toast("No app on this phone can open that link.")
                } catch (_: SecurityException) {
                    toast("That app can’t be opened from a link.")
                }
            }
            .setNegativeButton("Stay here") { _, _ -> if (fallback != null) go(fallback) }.show()
    }

    // Menu actions

    fun toggleBookmark() {
        val tab = tabs.selected
        toast(if (store.toggleBookmark(tab.url, tab.title)) "Saved to bookmarks" else "Removed from bookmarks")
    }

    fun share(url: String) = startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, url), null))

    private fun copy(text: String) {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Link", text))
        if (Build.VERSION.SDK_INT < 33) toast("Copied")
    }

    fun toggleDesktop() {
        val tab = tabs.selected
        tab.desktop = !tab.desktop
        tab.page?.setDesktop(tab.desktop)
    }

    fun startFind() {
        findBar.visibility = View.VISIBLE
        findText.setText("")
        findText.requestFocus()
        findText.post { getSystemService(InputMethodManager::class.java).showSoftInput(findText, 0) }
    }

    private fun stopFind() {
        if (findBar.visibility != View.VISIBLE) return
        findBar.visibility = View.GONE
        tabs.selected.page?.find("")
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(findText.windowToken, 0)
        findText.clearFocus()
    }

    /** Memory of the app and of the Blood engine, in bytes. The answer comes later: reading it takes a while. */
    fun measure(done: (Long, Long) -> Unit) = background.execute {
        val app = Debug.getPss() * 1024
        val fast = if (blood.running) blood.memory() else 0
        main.post { done(app, fast) }
    }

    fun settingsChanged() {
        applyTheme()
        tabs.all.forEach { it.page?.applySettings() }
        tabs.tidy()
        if (palette() !== kit.colors) rebuild()
    }

    fun version(): String = packageManager.getPackageInfo(packageName, 0).versionName.orEmpty()

    fun isOnline() = getSystemService(ConnectivityManager::class.java).activeNetwork != null

    fun askDefaultBrowser() {
        if (Build.VERSION.SDK_INT >= 29) {
            val roles = getSystemService(RoleManager::class.java)
            if (roles.isRoleHeld(RoleManager.ROLE_BROWSER)) return toast("This is already your browser.")
            if (roles.isRoleAvailable(RoleManager.ROLE_BROWSER)) {
                @Suppress("DEPRECATION")
                return startActivityForResult(roles.createRequestRoleIntent(RoleManager.ROLE_BROWSER), ROLE)
            }
        }
        startActivity(Intent(PhoneSettings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS))
    }

    fun askClear() {
        val names = arrayOf("History", "Cookies and site data. Signs you out everywhere.", "Saved files. Sites load them again.")
        val chosen = booleanArrayOf(true, false, true)
        AlertDialog.Builder(this).setTitle("Clear browsing data").setMultiChoiceItems(names, chosen) { _, i, yes -> chosen[i] = yes }
            .setPositiveButton("Clear") { _, _ ->
                if (chosen[0]) store.clearHistory()
                if (chosen[1]) {
                    CookieManager.getInstance().removeAllCookies(null)
                    WebStorage.getInstance().deleteAllData()
                }
                if (chosen[2]) WebView(this).apply { clearCache(true); destroy() }
                // The engine keeps its cookies and files in memory. They go with it.
                if (chosen[1] || chosen[2]) blood.stop()
                toast("Cleared")
                refreshOverlay()
            }.setNegativeButton(android.R.string.cancel, null).show()
    }

    // Downloads

    class DownloadState(val status: Int, val done: Long, val total: Long)

    private val downloader get() = getSystemService(DownloadManager::class.java)

    private fun download(url: String, name: String?, type: String?, agent: String?, tab: Tab) {
        if (!Address.isWeb(url)) return toast("This kind of download isn’t supported yet.")
        val file = (name?.takeIf { it.isNotEmpty() } ?: URLUtil.guessFileName(url, null, type)).replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").take(120)
        AlertDialog.Builder(this).setTitle("Download $file?").setMessage("From ${Address.display(url)}")
            .setPositiveButton("Download") { _, _ -> storagePermission { startDownload(url, file, type, agent, tab.private, tab.page) } }
            .setNegativeButton(android.R.string.cancel, null).show()
    }

    private fun storagePermission(then: () -> Unit) {
        if (Build.VERSION.SDK_INT > 28) return then()
        ask(listOf(Manifest.permission.WRITE_EXTERNAL_STORAGE)) { yes -> if (yes) then() else toast("Without this permission nothing can be saved.") }
    }

    private fun startDownload(url: String, file: String, type: String?, agent: String?, private: Boolean, page: Page?) {
        val request = DownloadManager.Request(Uri.parse(url)).setTitle(file).setMimeType(type)
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
            .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, file)
        if (agent != null) request.addRequestHeader("User-Agent", agent)
        if (page?.engine == Engine.Full) {
            val cookies = if (private) ProfileStore.getInstance().getProfile(privateProfile.orEmpty())?.cookieManager else CookieManager.getInstance()
            cookies?.getCookie(url)?.let { request.addRequestHeader("Cookie", it) }
        }
        val id = try {
            downloader.enqueue(request)
        } catch (e: RuntimeException) {
            return toast("The download didn’t start: ${e.message}")
        }
        val made = Download(id, file, url, System.currentTimeMillis())
        if (private) privateDownloads.add(0, made) else store.addDownload(made)
        toast("Downloading $file")
    }

    fun downloadState(id: Long): DownloadState? = downloader.query(DownloadManager.Query().setFilterById(id))?.use { c ->
        if (!c.moveToFirst()) return null
        fun number(column: String) = c.getLong(c.getColumnIndexOrThrow(column))
        DownloadState(number(DownloadManager.COLUMN_STATUS).toInt(), number(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR), number(DownloadManager.COLUMN_TOTAL_SIZE_BYTES))
    }

    fun openDownload(id: Long) {
        val uri = downloader.getUriForDownloadedFile(id) ?: return toast("The file is gone.")
        try {
            startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, downloader.getMimeTypeForDownloadedFile(id)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        } catch (_: ActivityNotFoundException) {
            toast("No app on this phone can open that file.")
        }
    }

    /** Takes it off the list. A finished file stays in the Downloads folder. */
    fun forgetDownload(id: Long) {
        if (downloadState(id)?.status.let { it != null && it != DownloadManager.STATUS_SUCCESSFUL }) downloader.remove(id)
        store.removeDownload(id)
        privateDownloads.removeAll { it.id == id }
        refreshOverlay()
    }

    fun retryDownload(d: Download) {
        val private = d in privateDownloads
        forgetDownload(d.id)
        startDownload(d.url, d.name, null, null, private, null)
        refreshOverlay()
    }

    // What web pages ask the phone for

    override fun chooseFiles(params: WebChromeClient.FileChooserParams, done: ValueCallback<Array<Uri>>) {
        fileAnswer?.onReceiveValue(null)
        fileAnswer = done
        val intent = params.createIntent().apply { if (params.mode == WebChromeClient.FileChooserParams.MODE_OPEN_MULTIPLE) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true) }
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, FILES)
        } catch (_: ActivityNotFoundException) {
            fileAnswer = null
            done.onReceiveValue(null)
        }
    }

    @Deprecated("The replacement needs a library this app does without")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(request, result, data)
        if (request != FILES) return
        val several = data?.clipData?.let { clip -> Array(clip.itemCount) { clip.getItemAt(it).uri } }
        fileAnswer?.onReceiveValue(if (result == RESULT_OK) several ?: WebChromeClient.FileChooserParams.parseResult(result, data) else null)
        fileAnswer = null
    }

    override fun askPermission(site: String, resources: List<String>, done: (Boolean) -> Unit) {
        val what = LinkedHashMap<String, List<String>>()
        for (r in resources) when (r) {
            android.webkit.PermissionRequest.RESOURCE_VIDEO_CAPTURE -> what["camera"] = listOf(Manifest.permission.CAMERA)
            android.webkit.PermissionRequest.RESOURCE_AUDIO_CAPTURE -> what["microphone"] = listOf(Manifest.permission.RECORD_AUDIO)
            FullPage.LOCATION -> what["location"] = listOf(Manifest.permission.ACCESS_COARSE_LOCATION, Manifest.permission.ACCESS_FINE_LOCATION)
        }
        AlertDialog.Builder(this).setMessage("Let $site use your ${what.keys.joinToString(" and ")}?")
            .setPositiveButton("Allow") { _, _ -> ask(what.values.flatten(), done) }
            .setNegativeButton("Don’t allow") { _, _ -> done(false) }.setOnCancelListener { done(false) }.show()
    }

    private fun ask(permissions: List<String>, done: (Boolean) -> Unit) {
        if (permissions.all { checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) return done(true)
        val code = requests.incrementAndGet()
        permissionAnswers[code] = done
        requestPermissions(permissions.toTypedArray(), code)
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        // Rough location is enough: people may refuse the exact one.
        val granted = permissions.filterIndexed { i, _ -> results[i] == PackageManager.PERMISSION_GRANTED }
        permissionAnswers.remove(code)?.invoke(permissions.isNotEmpty() && permissions.all { it in granted || it == Manifest.permission.ACCESS_FINE_LOCATION })
    }

    override fun askLogin(site: String, done: (Pair<String, String>?) -> Unit) {
        val name = EditText(this).apply { hint = "Name"; isSingleLine = true }
        val word = EditText(this).apply { hint = "Password"; inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD }
        val fields = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(kit.dp(24), kit.dp(8), kit.dp(24), 0); addView(name); addView(word) }
        AlertDialog.Builder(this).setTitle("Sign in to $site").setView(fields)
            .setPositiveButton("Sign in") { _, _ -> done(name.text.toString() to word.text.toString()) }
            .setNegativeButton(android.R.string.cancel) { _, _ -> done(null) }.setOnCancelListener { done(null) }.show()
    }

    override fun showFullScreen(view: View?, onHide: () -> Unit) {
        val old = fullScreen
        if (old == null && view == null) return
        val hideOld = hideFullScreen
        // Before the page hears of it, because it answers by asking for the same again.
        fullScreen = view
        hideFullScreen = onHide
        if (old != null) {
            root.removeView(old)
            hideOld()
        }
        if (view != null) {
            // Typing and open menus would cover it.
            if (typing) endTyping()
            root.addView(view.apply { setBackgroundColor(android.graphics.Color.BLACK) }, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        } else fullScreenWide = null
        turnForVideo()
        hideBars(view != null)
        window.decorView.keepScreenOn = view != null
        if (view == null && rebuildLater) {
            rebuildLater = false
            rebuild()
        }
    }

    override fun onFullScreenShape(wide: Boolean) {
        fullScreenWide = wide
        turnForVideo()
    }

    /** A wide video turns the screen on its side, even when the phone is set to stay upright. */
    private fun turnForVideo() {
        requestedOrientation = if (fullScreen != null && fullScreenWide == true) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }

    private var barsBefore = 0

    @Suppress("DEPRECATION")
    private fun hideBars(hidden: Boolean) {
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = if (hidden) WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES else WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_DEFAULT
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.apply {
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                if (hidden) hide(WindowInsets.Type.systemBars()) else show(WindowInsets.Type.systemBars())
            }
            return
        }
        // Remembered the first time, because the theme decides whether the bars have dark icons.
        if (hidden && window.decorView.systemUiVisibility and View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY == 0) barsBefore = window.decorView.systemUiVisibility
        window.decorView.systemUiVisibility = if (hidden) View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION else barsBefore
    }

    override fun onMedia(page: FullPage, media: Media?) {
        if (media == null) {
            if (page === player) {
                player = null
                MediaService.end()
            }
            return
        }
        // A tab that pauses says nothing about the one that plays.
        if (page !== player && !media.playing) return
        player = page
        val tab = tabs.all.find { it.page === page }
        val shown = when {
            // The lock screen shows this to anyone.
            tab?.private == true -> media.copy(title = "Private tab", artist = "", art = "")
            else -> media.copy(title = media.title.ifBlank { tab?.title.orEmpty() }.ifBlank { "Playing" }, artist = media.artist.ifBlank { Address.display(tab?.url.orEmpty()) })
        }
        MediaService.show(this, shown, page::control)
    }

    // Coming and going

    override fun onStart() {
        super.onStart()
        tabs.selected.page?.shown()
        if (tabs.selected.asleep) {
            wake(tabs.selected)
            show()
        }
    }

    override fun onStop() {
        super.onStop()
        tabs.selected.page?.hidden()
        if (store.settings.sleepOnLeave) tabs.sleepOthers()
        tabs.save()
        CookieManager.getInstance().flush()
        store.flush()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        @Suppress("DEPRECATION")
        if (level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL || level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND) tabs.sleepOthers()
    }

    override fun onDestroy() {
        main.removeCallbacksAndMessages(null)
        tabs.all.forEach { it.page?.destroy() }
        if (tabs.all.any { it.private }) endPrivate()
        blood.stop()
        super.onDestroy()
    }

    private fun toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    /** Lays buttons out in a row, and starts a new row when they don't fit. */
    private class Wrap(context: Context, private val gap: Int) : ViewGroup(context) {
        override fun onMeasure(w: Int, h: Int) {
            val width = MeasureSpec.getSize(w)
            val height = place(width) { child, _, _ -> child.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.AT_MOST), MeasureSpec.UNSPECIFIED) }
            setMeasuredDimension(width, height)
        }

        override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
            place(r - l) { child, x, y -> child.layout(x, y, x + child.measuredWidth, y + child.measuredHeight) }
        }

        private fun place(width: Int, put: (View, Int, Int) -> Unit): Int {
            var x = 0
            var y = 0
            var line = 0
            for (i in 0 until childCount) {
                val child = getChildAt(i)
                if (child.measuredWidth == 0) put(child, 0, 0)
                if (x > 0 && x + child.measuredWidth > width) {
                    x = 0
                    y += line + gap
                    line = 0
                }
                put(child, x, y)
                x += child.measuredWidth + gap
                line = maxOf(line, child.measuredHeight)
            }
            return y + line
        }
    }

    companion object {
        /** Shows the tab that plays. The media notification sends this. */
        const val SHOW_PLAYING = "com.bloodkite.browser.SHOW_PLAYING"
        private const val AWAY = 100_000f
        private const val FILES = 1
        private const val ROLE = 2
        private val SUGGEST = Any()
    }
}
