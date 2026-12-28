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
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.drawable.Icon
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Debug
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.print.PrintManager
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
import android.view.accessibility.AccessibilityManager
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
import com.bloodkite.browser.addons.Addon
import com.bloodkite.browser.addons.Addons
import com.bloodkite.browser.addons.Collection
import com.bloodkite.browser.addons.Offer
import com.bloodkite.browser.blood.Cookies
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Download
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.Https
import com.bloodkite.browser.core.SwitchReason
import com.bloodkite.browser.core.Theme
import com.bloodkite.browser.page.Failure
import com.bloodkite.browser.page.FastPage
import com.bloodkite.browser.page.FullPage
import com.bloodkite.browser.page.FullPageActivity
import com.bloodkite.browser.page.Held
import com.bloodkite.browser.page.Media
import com.bloodkite.browser.page.Page
import com.bloodkite.browser.page.PageHost
import com.bloodkite.browser.reader.Article
import com.bloodkite.browser.reader.Reader
import com.bloodkite.browser.ui.Kit
import com.bloodkite.browser.ui.OnText
import com.bloodkite.browser.ui.Palette
import com.bloodkite.browser.ui.Screens
import com.bloodkite.browser.ui.SwipeRow
import com.bloodkite.browser.ui.margins
import com.bloodkite.browser.ui.weight
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

/** The browser's one window: a page, the address bar below it, and whatever screen is open on top. */
class MainActivity : Activity(), FullPageActivity, Reader.Host, Addons.App, Collection.Window {
    private val app get() = application as App
    val store get() = app.store
    val blood get() = app.blood
    val addons get() = app.addons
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

    /** The article on the screen, if there is one. */
    private var reader: Reader? = null

    /** The pop-up of an extension that is open. */
    private var popup: Popup? = null

    /** The message of [offer] on the screen, if there is one. */
    private var undo: View? = null

    /** Sites someone chose to open without https although HTTPS-only mode is on. Asked again after a restart. */
    private val httpAllowed = HashSet<String>()

    override val activity: Activity get() = this

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        applyTheme()
        forgetOldPrivateProfiles()
        blood.onExit = ::bloodStopped
        blood.onBrowserEvent = com.bloodkite.browser.blood.Blood.Listener(::browserEvent)
        tabs.restore()
        build()
        addons.app = this
        show()
        addons.collection.window = this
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
        if (intent.getBooleanExtra(FROM_HOME, false)) tabs.all.find { !it.private && it.url == url }?.let { return open(it) }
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
        bar = SwipeRow(this) { next -> tabs.beside(next)?.let(::select) }.apply {
            gravity = Gravity.CENTER_VERTICAL
            enabled = { !typing }
        }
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
        val readable = !typing && !tab.isStart && tab.readable && tab.failure == null
        val shows = listOf(typing, fast, icon, tabs.shown.size, readable)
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
            if (readable) kit.iconButton(R.drawable.ic_book_open, "Reader view", 18) { openReader() } else null,
            if (typing) kit.iconButton(R.drawable.ic_x, "Clear", 18) { address.setText("") } else null).apply {
            setPadding(kit.dp(14), 0, if (typing || readable) 0 else kit.dp(14), 0)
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
            bar.addView(kit.iconButton(R.drawable.ic_ellipsis_vertical, "Menu") { openSheet { menu(tabs.selected) } })
        }
        bar.setPadding(kit.dp(12), kit.dp(5), kit.dp(6), kit.dp(8))
        filling = false
    }

    private fun showAddress() {
        // Filling the bar would close the keyboard under someone's fingers.
        if (!typing) {
            fillBar()
            address.setText(tabs.selected.let { if (it.isStart) "" else siteOf(it) })
        }
        val percent = tabs.selected.progress
        progress.progress = percent
        progress.visibility = if (percent < 100) View.VISIBLE else View.INVISIBLE
    }

    /** What the address bar calls the page of a tab. */
    private fun siteOf(tab: Tab): String {
        val addon = if (Addons.isOwn(tab.url)) addons.owner(tab.url) else null
        return addons.list().find { it.uuid == addon }?.name ?: Address.display(tab.url)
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
        }, SUGGEST, SystemClock.uptimeMillis() + 180)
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
            Notice.FastOnce -> "This tab is now in fast mode.$signIn"
            Notice.FastAlways -> "$site will always open in fast mode.$signIn"
        }
        fun close() {
            tab.notice = null
            showNotice()
        }
        val always = kit.button("Always for this site") {
            switchEngine(tab, engineOf(tab), true)
        }
        val buttons = when (kind) {
            Notice.FullOnce -> listOf(always, kit.button("Back to fast mode") { switchEngine(tab, Engine.Fast, false) })
            Notice.FullAlways -> listOf(kit.button("Back to fast mode") { switchEngine(tab, Engine.Fast, false) })
            Notice.FastOnce -> listOf(always, kit.button("Back to full mode") { switchEngine(tab, Engine.Full, false) })
            Notice.FastAlways -> listOf(kit.button("Back to full mode") { switchEngine(tab, Engine.Full, false) })
        }
        val card = kit.column(kit.row(kit.text(text, 15f).weight(1f), kit.iconButton(R.drawable.ic_x, "Close this message", 18) { close() }).apply { gravity = Gravity.TOP })
        card.addView(Wrap(this, kit.dp(10)).apply { buttons.forEach(::addView) }.margins(top = 12, right = 8))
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

    fun openSheet(build: Screens.() -> View) {
        overlays.clear()
        overlays += { screens.build() }
        sheet = true
        refreshOverlay()
    }

    fun refreshOverlay() {
        val build = overlays.lastOrNull() ?: return closeAll()
        if (popup?.screen !== build) closePopup()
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
        reader = null
        overlays.clear()
        closePopup()
        sheet = false
        cover.removeAllViews()
        cover.visibility = View.GONE
        root.getChildAt(0).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        hideKeyboard()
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

    /** Fast pages are pictures, which a screen reader can't read, so people who use one start in full mode. */
    private fun engineFor(url: String): Engine =
        if (store.siteChoice(url) == null && getSystemService(AccessibilityManager::class.java).isTouchExplorationEnabled) Engine.Full else store.engineFor(url)

    fun engineOf(tab: Tab): Engine = if (!blood.supported || Addons.isOwn(tab.url)) Engine.Full else tab.page?.engine ?: tab.engine ?: engineFor(tab.url)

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

    override fun newWindow(small: Boolean): WebView? {
        val from = tabs.selected
        val tab = Tab(from.private).apply {
            opener = from
            engine = Engine.Full
            // Sign-in windows talk to the page that opened them, which only works in the same engine.
            signingIn = small || from.signingIn || store.asksPassword(from.url)
        }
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
            hideUndo()
            showFullScreen(null) {}
            old.page?.hidden()
            if (old.isStart && old in tabs.all && old.private == tab.private) tabs.all.remove(old)
        }
        stopFind()
        tabs.select(tab)
        addons.tabsChanged()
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
        val next = tabs.close(tab)
        tab.page?.destroy()
        tab.page = null
        addons.tabsChanged()
        if (tab.private && tabs.all.none { it.private }) endPrivate()
        if (wasSelected) select(next) else {
            tabs.save()
            showAddress()
        }
        if (fromList) {
            refreshOverlay()
            if (tabs.closed.firstOrNull()?.first === tab) offerUndo(tab)
        }
    }

    private fun offerUndo(tab: Tab) = offer("Closed ${tab.title.ifEmpty { Address.display(tab.url) }}", "Undo", 1) {
        tabs.reopen(tab)
        showAddress()
        if (overlays.isNotEmpty()) refreshOverlay()
    }

    /** A small message that leaves by itself, with a button if there is something to do about it. */
    private fun offer(text: String, action: String?, lines: Int, act: () -> Unit) {
        hideUndo()
        val colors = kit.colors
        val made = kit.row(kit.text(text, 15f, colors.surface, lines = lines).weight(1f),
            if (action == null) null else kit.text(action, 15f, colors.surface, 700).apply {
                gravity = Gravity.CENTER
                minWidth = kit.dp(64)
                setPadding(kit.dp(12), 0, kit.dp(12), 0)
                background = kit.press(null, 10)
                accessibilityDelegate = Kit.asButton
                setOnClickListener {
                    hideUndo()
                    act()
                }
            }).apply {
            minimumHeight = kit.dp(48)
            setPadding(kit.dp(16), if (lines > 1) kit.dp(8) else 0, kit.dp(4), if (lines > 1) kit.dp(8) else 0)
            background = kit.shape(colors.text, 12)
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        made.getChildAt(1)?.minimumHeight = kit.dp(48)
        undo = made
        // Above the bar at the bottom of the list of tabs, and above the address bar.
        root.addView(made, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM).apply {
            setMargins(kit.dp(12), 0, kit.dp(12), root.getChildAt(0).paddingBottom + kit.dp(76))
        })
        main.postAtTime(::hideUndo, UNDO, SystemClock.uptimeMillis() + 6000)
    }

    private fun hideUndo() {
        main.removeCallbacksAndMessages(UNDO)
        undo?.let { (it.parent as? ViewGroup)?.removeView(it) }
        undo = null
    }

    /** Opens a tab from the list of those closed lately. */
    fun reopen(tab: Tab) {
        hideUndo()
        tabs.reopen(tab)
        open(tab)
    }

    fun forgetClosed() {
        hideUndo()
        tabs.forgetClosed()
        refreshOverlay()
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

    private fun makePage(tab: Tab, engine: Engine, url: String = tab.url): Page? {
        val host = Host(tab)
        if (engine == Engine.Fast) return FastPage(host, this, blood, { store.settings }, if (tab.private) privateContext else null, addons, tab.id, tab.private)
        return try {
            FullPage(host, this, { store.settings }, addons, tab.id, addons.owner(url), if (tab.private) privateProfile() else null)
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
        tabs.selected.upgrade = null
        tabs.selected.signingIn = false
        load(tabs.selected, url)
        show()
    }

    /**
     * In HTTPS-only mode, opens the https address instead of [url] and returns true. A site that then leads back to
     * http has no https to offer, so the person is asked.
     */
    private fun secured(tab: Tab, url: String): Boolean {
        if (!store.settings.httpsOnly || Address.site(url) in httpAllowed) return false
        val secure = Https.upgrade(url) ?: return false
        val last = tab.upgrade
        if (last?.to == secure && SystemClock.elapsedRealtime() - last.at < 30_000) {
            tab.page?.stop()
            noHttps(tab, url)
        } else {
            val now = Tab.Upgrade(url, secure)
            tab.upgrade = now
            load(tab, secure)
            // Some servers leave a secure connection hanging, and the engine would wait half a minute or more.
            main.postDelayed({
                if (tab.upgrade === now && !now.answered && tab.failure == null && tab.url == secure && isOnline()) {
                    tab.page?.stop()
                    noHttps(tab, url)
                }
            }, 10_000)
        }
        return true
    }

    private fun noHttps(tab: Tab, url: String) {
        tab.url = url
        tab.progress = 100
        tab.failure = Tab.Failed(url, Failure.NoHttps, "")
        if (tab === tabs.selected) show()
    }

    fun openWithoutHttps(url: String) {
        Address.site(url)?.let(httpAllowed::add)
        go(url)
    }

    private fun load(tab: Tab, url: String) {
        if (secured(tab, url)) return
        if (Address.site(url) != Address.site(tab.url)) tab.engine = null
        tab.failure = null
        tab.notice = null
        val own = addons.owner(url)
        val engine = if (!blood.supported || own != null) Engine.Full else tab.engine ?: engineFor(url)
        // Private fast tabs need cookies of their own before the page is made.
        if (engine == Engine.Fast && tab.private && privateContext == null) {
            tab.url = url
            blood.newContext { made ->
                if (made == null) moveToFull(tab, SwitchReason.Crash)
                else {
                    privateContext = made
                    if (tab in tabs.all && tab.url == url) load(tab, url)
                }
            }
            return
        }
        // Pages of an extension have its rights, so they never share a view with others.
        if (tab.page?.engine != engine || (tab.page as? FullPage)?.addon != own) {
            tab.page?.destroy()
            tab.page = makePage(tab, engine, url)
            tab.state = null
        }
        tab.url = url
        (tab.page as? FullPage)?.playsAtOnce = tab.playsAtOnce
        tab.playsAtOnce = false
        tab.page?.load(url)
        tabs.save()
        if (tab === tabs.selected) show()
    }

    fun reload() {
        val tab = tabs.selected
        tab.upgrade = null
        if (tab.failure != null || tab.page == null) load(tab, tab.failure?.url ?: tab.url) else tab.page?.reload()
    }

    /** Opens the tab's page in the other engine, for this tab or from now on for the whole site. */
    fun switchEngine(tab: Tab, engine: Engine, always: Boolean) {
        // Also after "Always": someone who asks for fast mode here wants it although the page has a video.
        tab.engine = engine
        if (engine == Engine.Fast) tab.signingIn = false
        if (always) store.rememberEngine(tab.url, engine) else {
            // "Back to ..." takes back an "Always" too, and what was learned.
            if (engineFor(tab.url) != engine) Address.site(tab.url)?.let(store::forgetEngine)
        }
        switched(tab, engine, when {
            engine == Engine.Fast -> if (always) Notice.FastAlways else Notice.FastOnce
            else -> if (always) Notice.FullAlways else Notice.FullOnce
        })
    }

    private fun switched(tab: Tab, engine: Engine, why: Notice?) {
        fun show() {
            tab.notice = why
            if (tab === tabs.selected) this.show()
        }
        val old = tab.page
        if (old?.engine == engine) return show()
        tab.engine = tab.engine ?: engine
        val url = tab.url
        fun move() {
            load(tab, url)
            show()
        }
        if (engine == Engine.Full && old != null) carryCookies(tab) { if (tab in tabs.all && tab.page === old && tab.url == url) move() } else move()
    }

    /**
     * Gives full mode the cookies of a fast page, so that a basket or a session outlives the switch. Never the other
     * way: what full mode knows must not reach the unaudited engine. A site that full mode already knows keeps its
     * own cookies, which may hold a sign-in.
     */
    private fun carryCookies(tab: Tab, done: () -> Unit) {
        var waiting = true
        fun finish() {
            if (!waiting) return
            waiting = false
            done()
        }
        val url = tab.url
        val host = Address.host(url)
        val params = JSONObject().apply { if (tab.private) privateContext?.let { put("browserContextId", it) } }
        if (host == null || tab.private && privateContext == null) return finish()
        blood.send("Storage.getCookies", params) { found, _ ->
            val jar = if (tab.private) ProfileStore.getInstance().getOrCreateProfile(privateProfile()).cookieManager else CookieManager.getInstance()
            if (waiting && found != null && jar.getCookie(url).isNullOrEmpty()) for (cookie in Cookies.of(found, host)) jar.setCookie(url, cookie)
            finish()
        }
        // The answer comes from the engine's front process, so it takes no time even if the page hangs.
        main.postDelayed(::finish, 500)
    }

    /** A page that can't stay in fast mode moves by itself, and a small message says so. */
    private fun moveToFull(tab: Tab, reason: SwitchReason) {
        if (!tab.private) store.learn(tab.url, reason)
        tab.engine = Engine.Full
        tab.movedAt = SystemClock.elapsedRealtime()
        if (reason == SwitchReason.Password) tab.signingIn = true
        tab.playsAtOnce = reason == SwitchReason.Media && tab.movedAt - ((tab.page as? FastPage)?.tappedAt ?: 0) < 20_000
        switched(tab, Engine.Full, null)
        if (tab !== tabs.selected) return
        // Going back would only lead here again when it is about a password.
        offer(reason.told, if (reason == SwitchReason.Password) null else "Undo", 3) { switchEngine(tab, Engine.Fast, false) }
    }

    /** Whether a tab in full mode stays there on its way to another site, which would open in fast mode by itself. */
    private fun staysFull(tab: Tab, url: String): Boolean {
        if (tab.signingIn || store.asksPassword(tab.url)) {
            tab.signingIn = true
            // Back from another site's sign-in page, so here the person has an account as well.
            if (Address.site(url) in tab.sites && !tab.private) store.learn(url, SwitchReason.Password)
            return true
        }
        // The page moved here a moment ago and full mode was sent on to another address of the site.
        return SystemClock.elapsedRealtime() - tab.movedAt < 10_000
    }

    /** The engine's front process ended, for example because Android needed its memory. */
    private fun bloodStopped(asked: Boolean) {
        if (isDestroyed) return
        privateContext = null
        val lost = tabs.all.filter { it.page?.engine == Engine.Fast }
        lost.forEach(tabs::sleep)
        if (tabs.selected in lost) {
            val tab = tabs.selected
            // Try the engine once more. If it stops again at once, the page is likely the cause.
            val now = System.currentTimeMillis()
            if (!asked && now - lastBloodStop < 20_000) moveToFull(tab, SwitchReason.Crash) else {
                wake(tab)
                show()
            }
            if (!asked) lastBloodStop = now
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
            addons.tabsChanged()
            // Addresses that didn't pass through takesOver: sent forms, and everything in fast mode.
            if (secured(tab, url)) return
            val moved = url != tab.url
            if (moved) tab.readable = false
            if (moved && Address.site(url) != Address.site(tab.url)) {
                tab.engine = null
                tab.notice = null
            }
            if (moved) tab.title = ""
            Address.site(url)?.let(tab.sites::add)
            tab.url = url
            tab.failure = null
            if (!tab.private) {
                if ((moved || lastVisit != url) && !Addons.isOwn(url)) store.visit(url, tab.title)
                lastVisit = url
                tabs.save()
            }
            // A link or redirect can lead to a site that opens in full mode.
            if (tab.page?.engine == Engine.Fast && tab.engine == null && Address.isWeb(url) && engineFor(url) == Engine.Full) return load(tab, url)
            if (current) show()
        }

        private var lastVisit = ""

        override fun onTitle(title: String) {
            if (title == tab.title) return
            tab.title = title
            addons.tabsChanged()
            if (!tab.private && !Addons.isOwn(tab.url)) {
                store.setTitle(tab.url, title)
                tabs.save()
            }
        }

        override fun onProgress(percent: Int) {
            if ((percent < 100) != (tab.progress < 100)) addons.tabsChanged()
            tab.progress = percent
            if (percent == 100) checkReadable()
            if (!current) return
            progress.progress = percent
            progress.visibility = if (percent < 100) View.VISIBLE else View.INVISIBLE
        }

        override fun onNavigationChanged() {
            tab.upgrade?.let { if (it.to == tab.url) it.answered = true }
            checkReadable()
        }

        /** Asks a moment later, since many pages write their text only when they have loaded. */
        private fun checkReadable() {
            main.removeCallbacks(check)
            main.postDelayed(check, 700)
        }

        private val check = Runnable {
            val url = tab.url
            tab.page?.ask(Article.LOOKS_READABLE) { answer ->
                if (tab.url != url || tab.readable == (answer == "yes")) return@ask
                tab.readable = answer == "yes"
                if (current) showAddress()
            }
        }

        override fun onFailure(url: String, failure: Failure, detail: String) {
            tab.upgrade?.let { if (it.to == url && isOnline() && (failure == Failure.Insecure || failure == Failure.Other)) return noHttps(tab, it.from) }
            // Full mode reaches some sites that Blood can't, and says better what is wrong with the others. An extension
            // that stopped the page would do so there as well.
            if (tab.page?.engine == Engine.Fast && tab.engine == null && isOnline() && "BLOCKED_BY_CLIENT" !in detail &&
                (failure == Failure.Insecure || failure == Failure.Other)) {
                tab.url = url
                return moveToFull(tab, SwitchReason.Failed)
            }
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
            // It may already be on its way.
            if (tab.page?.engine != Engine.Fast || tab.engine == Engine.Full) return
            // Someone asked for fast mode here in spite of the reason. Passwords don't go through it all the same.
            if (tab.engine == Engine.Fast && reason != SwitchReason.Crash && reason != SwitchReason.Password) return
            moveToFull(tab, reason)
        }

        override fun takesOver(url: String, byGesture: Boolean): Boolean {
            val from = (tab.page as? FullPage)?.addon
            if (Addons.isOwn(url)) {
                // Only an extension leads to its own pages.
                return from == null || addons.owner(url) != from
            }
            if (from != null) {
                if (Address.isWeb(url)) main.post { if (tab in tabs.all) load(tab, url) }
                return true
            }
            if (Address.isWeb(url)) {
                if (store.settings.httpsOnly && Https.upgrade(url) != null && Address.site(url) !in httpAllowed) {
                    main.post { if (tab in tabs.all) secured(tab, url) }
                    return true
                }
                val toFast = blood.supported && tab.page?.engine == Engine.Full && Address.site(url) != Address.site(tab.url) &&
                    engineFor(url) == Engine.Fast && !staysFull(tab, url)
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

    // Reader

    fun openReader() {
        val tab = tabs.selected
        val url = tab.url
        tab.page?.ask(Reader.script(this)) { found ->
            if (tab !== tabs.selected || tab.url != url) return@ask
            val article = Article.parse(found) ?: return@ask toast("There’s no article on this page.")
            val made = Reader(this, article, store, addons, if (tab.private) privateProfile() else null, this)
            closeAll()
            reader = made
            openScreen { made.view(kit) }
        }
    }

    override fun closeReader() = closeOverlay()

    override fun openFromReader(url: String) = go(url)

    // Extensions

    /** [screen] is the sheet that shows it. */
    private class Popup(val addon: String, val view: WebView, val screen: () -> View) {
        var width = 0
        var height = 0
    }

    private fun openPopup(addon: String, url: String) {
        closeAll()
        val name = addons.list().find { it.uuid == addon }?.name.orEmpty()
        val view = runCatching { addons.view(this, addon, "popup") { link -> if (Address.isWeb(link)) { closeAll(); openTab(link, false) } } }.getOrElse { return toast("$name can’t open here.") }
        val screen = {
            (view.parent as? ViewGroup)?.removeView(view)
            screens.popup(name, view)
        }
        popup = Popup(addon, view, screen)
        overlays += screen
        sheet = true
        refreshOverlay()
        view.loadUrl(url)
    }

    private fun closePopup() {
        val open = popup ?: return
        popup = null
        (open.view.parent as? ViewGroup)?.removeView(open.view)
        addons.popupGone(open.addon)
        // It may be the one that asks for this.
        main.post { open.view.destroy() }
    }

    /** In CSS pixels, which are as big as dp here. From the second time on it only grows, since a page can shrink with its window. */
    private fun sizePopup(width: Int, height: Int) {
        val open = popup ?: return
        open.width = maxOf(open.width, width)
        open.height = maxOf(open.height, height)
        val room = resources.displayMetrics
        open.view.layoutParams = open.view.layoutParams?.apply {
            this.width = kit.dp(open.width.coerceAtLeast(200)).coerceAtMost(room.widthPixels - kit.dp(16))
            this.height = kit.dp(open.height.coerceAtLeast(60)).coerceAtMost(room.heightPixels * 7 / 10)
        } ?: return
    }

    fun pressAddon(addon: Addon) = addons.press(addon)

    fun openOptions(url: String) {
        closeAll()
        openTab(url, false)
    }

    fun openGuide() = openOptions(GUIDE)

    fun chooseAddon() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(intent, ADDON)
        } catch (_: ActivityNotFoundException) {
            toast("No app on this phone can choose a file.")
        }
    }

    /** Reads an extension and asks about it. */
    private fun offerAddon(from: Uri) = background.execute {
        val file = File(cacheDir, "addon.zip")
        val read = runCatching { (contentResolver.openInputStream(from) ?: throw IOException("The file is gone")).use { i -> file.outputStream().use(i::copyTo) } }
        main.post {
            val offer = read.mapCatching { addons.offer(file) }
            file.delete()
            offer.onSuccess(::askAddon).onFailure { notAdded(it.message.orEmpty()) }
        }
    }

    override fun notAdded(why: String) {
        AlertDialog.Builder(this).setTitle("This can’t be added").setMessage(why).setPositiveButton(android.R.string.ok, null).show()
    }

    override fun collectionChanged() {
        if (overlays.isNotEmpty()) refreshOverlay()
    }

    fun hideKeyboard() {
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(root.windowToken, 0)
    }

    override fun askAddon(offer: Offer) {
        val text = listOfNotNull(
            if (offer.can.isEmpty()) "It asks for no special rights." else "It can:\n" + offer.can.joinToString("\n") { "•  $it" },
            if (offer.missing.isEmpty()) null else "Parts of it won’t work, because this browser doesn’t let extensions ${offer.missing.joinToString(", ")} yet.",
            when {
                offer.updates -> null
                offer.collection -> "It comes from Mozilla’s collection. We didn’t make it and haven’t checked it. Only add it if you trust its maker."
                else -> "We didn’t make it and haven’t checked it. Only add it if you trust where you got it."
            },
        ).joinToString("\n\n")
        fun decide(yes: Boolean) {
            runCatching { addons.decide(offer, yes) }.onFailure { toast("It wasn’t added: ${it.message}") }
                .onSuccess { if (yes) toast("Added. Open pages get it when they reload.") }
            if (overlays.isNotEmpty()) refreshOverlay()
        }
        AlertDialog.Builder(this).setTitle(if (offer.updates) "Update ${offer.name} to ${offer.release}?" else "Add ${offer.name}?").setMessage(text)
            .setPositiveButton(if (offer.updates) "Update" else "Add") { _, _ -> decide(true) }
            .setNegativeButton(android.R.string.cancel) { _, _ -> decide(false) }.setOnCancelListener { decide(false) }.show()
    }

    private fun about(tab: Tab) = JSONObject().put("id", tab.id).put("url", tab.url).put("title", tab.title).put("active", tab === tabs.selected)
        .put("private", tab.private).put("loading", tab.progress < 100).put("asleep", tab.asleep).put("zoom", 1)

    override fun addonTabs() = JSONArray(tabs.all.map(::about))

    private fun openTab(url: String, private: Boolean): Tab {
        val tab = Tab(private).apply { opener = tabs.selected.takeIf { it.private == private } }
        tabs.add(tab)
        select(tab)
        if (url.isNotEmpty()) load(tab, url)
        return tab
    }

    override fun act(action: JSONObject) {
        val tab = if (action.has("tab")) tabs.all.find { it.id == action.getLong("tab") } ?: return else tabs.selected
        val addon = action.optString("addon")
        val url = action.optString("url")
        when (action.getString("do")) {
            "run" -> tab.page?.runAddon(addon, if (action.isNull("world")) null else action.getString("world"), action.getString("script"))
            "scriptsChanged" -> tabs.all.forEach { it.page?.renewAddons() }
            "rulesChanged" -> tabs.all.forEach { it.page?.rulesChanged() }
            "openPopup" -> openPopup(addon, url)
            "closePopup" -> if (popup?.addon == addon) closeOverlay()
            "popupSize" -> if (popup?.addon == addon) sizePopup(action.getInt("width"), action.getInt("height"))
            "openTab" -> {
                // Its own pages keep nothing private, and couldn't be seen by it there.
                val private = tabs.selected.private && !Addons.isOwn(url)
                val from = tabs.selected
                if (url.isNotEmpty() && !Address.isWeb(url)) return
                closeAll()
                val made = openTab(url, private)
                if (!action.getBoolean("active")) select(from)
                if (!action.isNull("reply")) addons.call("opened", "reply" to action.getLong("reply"), "tab" to about(made))
            }
            "loadTab" -> if (Address.isWeb(url)) load(tab, url)
            "selectTab" -> open(tab)
            "closeTab" -> closeTab(tab, false)
            "reloadTab" -> if (tab === tabs.selected) reload() else tab.page?.reload()
            "stepTab" -> if (action.getInt("by") < 0) tab.page?.back() else tab.page?.forward()
            "sleepTab" -> if (tab !== tabs.selected) tabs.sleep(tab)
            "askPermission" -> {
                fun answer(yes: Boolean) = addons.call("permit", "addon" to addon, "reply" to action.getLong("reply"), "permissions" to action.getJSONArray("permissions"), "yes" to yes)
                val lines = action.getJSONArray("lines").let { l -> (0 until l.length()).joinToString("\n") { "•  ${l.getString(it)}" } }
                AlertDialog.Builder(this).setTitle("${action.getString("name")} asks for more").setMessage(lines)
                    .setPositiveButton("Allow") { _, _ -> answer(true) }
                    .setNegativeButton("Don’t allow") { _, _ -> answer(false) }.setOnCancelListener { answer(false) }.show()
            }
            "notify" -> toast(listOf(action.getString("title"), action.getString("message")).filter { it.isNotEmpty() }.joinToString(": "))
        }
    }

    // Other things to do with a page

    val canPin get() = getSystemService(ShortcutManager::class.java).isRequestPinShortcutSupported

    fun addToHome() {
        val tab = tabs.selected
        val site = Address.display(tab.url)
        val open = Intent(Intent.ACTION_VIEW, Uri.parse(tab.url), this, MainActivity::class.java).putExtra(FROM_HOME, true)
        val shortcut = ShortcutInfo.Builder(this, tab.url).setShortLabel(tab.title.ifEmpty { site })
            .setIcon(Icon.createWithAdaptiveBitmap(homeIcon(site, (tab.page as? FullPage)?.view?.favicon))).setIntent(open).build()
        if (!getSystemService(ShortcutManager::class.java).requestPinShortcut(shortcut, null)) toast("Your home screen doesn’t take shortcuts.")
    }

    /** The site's own icon if it is big enough to look sharp, else its first letter. The phone cuts the edge into its own shape. */
    private fun homeIcon(site: String, own: Bitmap?): Bitmap {
        val size = kit.dp(108)
        val made = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(made)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        val middle = size / 2f
        if (own != null && own.width >= 48) {
            canvas.drawColor(android.graphics.Color.WHITE)
            val half = kit.dp(24).toFloat()
            canvas.drawBitmap(own, null, android.graphics.RectF(middle - half, middle - half, middle + half, middle + half), paint)
        } else {
            canvas.drawColor(Palette.Light.accent)
            paint.color = Palette.Light.onAccent
            paint.typeface = Kit.font(this, 700)
            paint.textSize = kit.dp(40).toFloat()
            paint.textAlign = Paint.Align.CENTER
            canvas.drawText(site.firstOrNull { it.isLetterOrDigit() }?.uppercase() ?: "•", middle, middle - (paint.ascent() + paint.descent()) / 2, paint)
        }
        return made
    }

    /** Android's own print screen, which can also save a PDF. */
    fun print() {
        val tab = tabs.selected
        val page = tab.page as? FullPage ?: return
        val name = tab.title.ifEmpty { Address.display(tab.url) }
        getSystemService(PrintManager::class.java).print(name, page.view.createPrintDocumentAdapter(name), null)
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
                clear(chosen[0], chosen[1], chosen[2])
                toast("Cleared")
                refreshOverlay()
            }.setNegativeButton(android.R.string.cancel, null).show()
    }

    /** [done] comes when the cookies are gone too, which takes a moment. */
    private fun clear(history: Boolean, cookies: Boolean, files: Boolean, done: () -> Unit = {}) {
        if (history) {
            store.clearHistory()
            tabs.forgetClosed()
        }
        if (files) WebView(this).apply { clearCache(true); destroy() }
        // The engine keeps its files in memory. They go with it.
        if (cookies) blood.forget() else if (files) blood.stop()
        if (cookies) {
            WebStorage.getInstance().deleteAllData()
            CookieManager.getInstance().removeAllCookies { done() }
        } else done()
    }

    /** Closes every tab, forgets what was browsed, and leaves. */
    fun quit() {
        closeAll()
        hideUndo()
        tabs.all.forEach {
            it.page?.destroy()
            it.page = null
        }
        if (tabs.all.any { it.private }) endPrivate()
        privateDownloads.clear()
        tabs.clear()
        show()
        clear(history = true, cookies = true, files = true) { finishAndRemoveTask() }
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
        if (request == ADDON) data?.data?.takeIf { result == RESULT_OK }?.let(::offerAddon)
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
        reader?.pause()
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
        closePopup()
        addons.app = null
        addons.collection.window = null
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
        private const val ADDON = 3
        private const val FROM_HOME = "home"
        private const val GUIDE = "https://github.com/arun-prasad-t/blood-browser-ui/blob/HEAD/docs/extensions.md"
        private val SUGGEST = Any()
        private val UNDO = Any()
    }
}
