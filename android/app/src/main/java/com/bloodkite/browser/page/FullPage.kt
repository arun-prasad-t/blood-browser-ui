package com.bloodkite.browser.page

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.net.http.SslError
import android.os.Bundle
import android.os.Message
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.HttpAuthHandler
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.bloodkite.browser.addons.Addons
import com.bloodkite.browser.addons.Channel
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.Settings
import org.json.JSONObject
import org.json.JSONTokener

/** Things only the activity can do for a full page. */
interface FullPageActivity {
    val activity: Activity
    fun chooseFiles(params: WebChromeClient.FileChooserParams, done: ValueCallback<Array<Uri>>)
    fun askPermission(site: String, resources: List<String>, done: (Boolean) -> Unit)
    fun askLogin(site: String, done: (Pair<String, String>?) -> Unit)
    fun showFullScreen(view: View?, onHide: () -> Unit)

    /** The video on the whole screen is wider than it is high, or not. */
    fun onFullScreenShape(wide: Boolean)

    /** What [page] plays or has paused, or null when that is over. */
    fun onMedia(page: FullPage, media: Media?)

    /** A tab for a window the page opens, or null to refuse it. */
    fun newWindow(small: Boolean): WebView?
    fun closeWindow(view: WebView)

    /** The process that draws every full page is gone. */
    fun onRendererGone()
}

fun Context.isMetered(): Boolean {
    val manager = getSystemService(ConnectivityManager::class.java)
    return manager.getNetworkCapabilities(manager.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) != true
}

/** A page in Android's own web engine. */
@SuppressLint("SetJavaScriptEnabled", "ViewConstructor")
class FullPage(
    private val host: PageHost,
    private val on: FullPageActivity,
    private val settings: () -> Settings,
    private val addons: Addons,
    private val tab: Long,
    /** The extension whose own pages this shows, which get its rights. Web pages must not open in here. */
    val addon: String?,
    /** Name of the profile that holds a private tab's cookies and storage, or null for the ordinary one. */
    private val profile: String?,
) : Page {
    override val engine = Engine.Full
    override val view = Window(on.activity)

    /** What plays here, and the frame that plays it. */
    private var media: Media? = null
    private var player: JavaScriptReplyProxy? = null
    override val playing get() = media?.playing == true
    private val phoneAgent: String
    private var desktop = false
    private var failed = false

    /**
     * The next page may play sound by itself, because it is there for a tap in fast mode. Set it before the page is
     * loaded: `onPageStarted` comes too late for the page's own first try.
     */
    var playsAtOnce = false
        set(value) {
            field = value
            if (value) view.settings.mediaPlaybackRequiresUserGesture = false
        }

    /** The address this view is on its way to. */
    private var pending = ""
        set(value) {
            field = value
            pageUrl = value
            pageHost = Address.host(value).orEmpty()
        }

    /** [pending] and its host, for the threads that load things. */
    @Volatile private var pageUrl = ""
    @Volatile private var pageHost = ""

    /** The site the view is on. */
    private var site: String? = null

    private val channel = Channel(view) { from, text, respond -> addons.hear(from, "content", tab, text, null, respond) }

    init {
        // Before anything else touches the view: a profile can't change once it is used.
        if (profile != null) WebViewCompat.setProfile(view, profile)
        view.layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = true
            displayZoomControls = false
            allowFileAccess = false
            allowContentAccess = false
            setSupportMultipleWindows(true)
            javaScriptCanOpenWindowsAutomatically = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            // Many sites refuse to sign people in when they see an app's web view, which this isn't used as.
            userAgentString = userAgentString.replace("; wv)", ")").replace(Regex(" Version/\\S+"), "")
            phoneAgent = userAgentString
        }
        cookies().setAcceptThirdPartyCookies(view, false)
        // Pages out of sight are the first to go when memory runs short.
        view.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_BOUND, true)
        view.webViewClient = Client()
        view.webChromeClient = Chrome()
        view.setDownloadListener { url, agent, disposition, type, _ ->
            host.onDownload(url, android.webkit.URLUtil.guessFileName(url, disposition, type), type, agent)
        }
        view.setFindListener { current, total, done -> if (done) host.onFound(if (total == 0) 0 else current + 1, total) }
        view.setOnLongClickListener {
            val hit = view.hitTestResult
            when (hit.type) {
                WebView.HitTestResult.SRC_ANCHOR_TYPE -> held(hit.extra, null)
                WebView.HitTestResult.IMAGE_TYPE -> held(null, hit.extra)
                WebView.HitTestResult.SRC_IMAGE_ANCHOR_TYPE -> {
                    // The result only knows the picture. The link comes in a message.
                    view.requestFocusNodeHref(Message.obtain(android.os.Handler(android.os.Looper.getMainLooper()) { m ->
                        held(m.data.getString("url"), m.data.getString("src") ?: hit.extra)
                        true
                    }))
                    true
                }
                else -> false
            }
        }
        // Like in Chrome, a page may play sound by itself once someone has touched it.
        @SuppressLint("ClickableViewAccessibility") // Only watches.
        view.setOnTouchListener { _, event ->
            if (event.actionMasked == MotionEvent.ACTION_UP && view.settings.mediaPlaybackRequiresUserGesture) view.settings.mediaPlaybackRequiresUserGesture = false
            false
        }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) && WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            WebViewCompat.addWebMessageListener(view, Media.CHANNEL, setOf("*")) { _, message, _, _, from ->
                runCatching { JSONObject(message.data.orEmpty()) }.getOrNull()?.let { heard(it, from) }
            }
            WebViewCompat.addDocumentStartJavaScript(view, Media.SCRIPT, setOf("*"))
        }
        applySettings()
        if (addon == null) renewAddons() else if (Channel.works) Channel.own(view, addon) { text, respond -> addons.hear(addon, "page", tab, text, null, respond) }
    }

    override fun runAddon(addon: String, world: String?, script: String) {
        if (this.addon == null) channel.run(addon, world, script)
    }

    override fun renewAddons() {
        if (addon == null) channel.use(addons.setup(profile != null))
    }

    // Each request asks for the rules as they are.
    override fun rulesChanged() = Unit

    private fun heard(said: JSONObject, from: JavaScriptReplyProxy) {
        if (said.has("full")) return on.onFullScreenShape(said.optString("full") == "wide")
        if (said.has("none")) {
            if (from == player) silent()
            return
        }
        val now = Media.of(said)
        // One frame at a time. The one that plays last takes over.
        if (player != null && from != player && !now.playing) return
        player = from
        media = if (view.settings.blockNetworkImage) now.copy(art = "") else now
        on.onMedia(this, media)
    }

    private fun silent() {
        player = null
        if (media == null) return
        media = null
        on.onMedia(this, null)
    }

    /** Passes on what someone pressed in the notification: play, pause, next, previous, back, forward or seek:SECONDS. */
    fun control(what: String) {
        // Someone who starts it from the notification wants to hear it, though the page is out of sight.
        if (what != "pause") view.wake()
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) player?.postMessage(what)
    }

    private fun held(link: String?, image: String?): Boolean {
        if (link == null && image == null) return false
        host.onHeld(Held(link, image))
        return true
    }

    private fun cookies(): CookieManager =
        if (profile != null) WebViewCompat.getProfile(view).cookieManager else CookieManager.getInstance()

    override val canGoBack get() = view.canGoBack()
    override val canGoForward get() = view.canGoForward()

    override fun load(url: String) {
        pending = url
        view.loadUrl(url)
    }
    override fun reload() = view.reload()
    override fun stop() = view.stopLoading()
    override fun back() = view.goBack()
    override fun forward() = view.goForward()

    override fun find(text: String) {
        if (text.isEmpty()) view.clearMatches() else view.findAllAsync(text)
    }

    override fun findNext(forward: Boolean) = view.findNext(forward)

    override fun setDesktop(on: Boolean) {
        desktop = on
        view.settings.userAgentString =
            if (on) phoneAgent.replace(Regex("\\(Linux; Android[^)]*\\)"), "(X11; Linux x86_64)").replace(" Mobile", "") else phoneAgent
        view.reload()
    }

    override fun ask(script: String, answer: (String?) -> Unit) =
        view.evaluateJavascript(script) { value -> answer(runCatching { JSONTokener(value).nextValue() as? String }.getOrNull()) }

    override fun save(): Bundle? = Bundle().takeIf { view.saveState(it) != null }?.apply { putBoolean("desktop", desktop) }

    override fun restore(state: Bundle): Boolean {
        if (state.getBoolean("desktop")) {
            desktop = true
            view.settings.userAgentString = phoneAgent.replace(Regex("\\(Linux; Android[^)]*\\)"), "(X11; Linux x86_64)").replace(" Mobile", "")
        }
        return view.restoreState(state) != null
    }

    override fun shown() = view.onResume()
    override fun hidden() {
        if (!playing) view.onPause()
    }

    override fun applySettings() {
        val s = settings()
        view.settings.textZoom = s.textPercent
        view.settings.blockNetworkImage = s.imagesOnWifiOnly && on.activity.isMetered()
        if (WebViewFeature.isFeatureSupported(WebViewFeature.ALGORITHMIC_DARKENING)) {
            // Sites with a dark design of their own use it. Others stay as they were drawn.
            WebSettingsCompat.setAlgorithmicDarkeningAllowed(view.settings, false)
        }
    }

    override fun destroy() {
        addons.pageGone(tab)
        (view.parent as? ViewGroup)?.removeView(view)
        silent()
        view.stopLoading()
        view.destroy()
    }

    /** Tells the page that nobody sees it only when it plays nothing. Pages stop their videos when they hear that. */
    inner class Window(context: Context) : WebView(context) {
        override fun onWindowVisibilityChanged(visibility: Int) {
            if (visibility == View.VISIBLE || !playing) super.onWindowVisibilityChanged(visibility)
        }

        fun wake() {
            onResume()
            super.onWindowVisibilityChanged(View.VISIBLE)
        }
    }

    private inner class Client : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
            request.isForMainFrame && request.url.toString().let {
                pending = it
                host.takesOver(it, request.hasGesture() || request.isRedirect)
            }

        /** Runs on other threads, for every request. */
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            addons.serve(request.url, addon, "page")?.let { return it }
            if (!request.isForMainFrame && addons.blocks(request.url.toString(), pageHost, profile != null)) return Addons.blocked()
            if (addon != null) return null
            return addons.judge(tab, profile != null, pageUrl, request) { view.loadUrl(it) }
        }

        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
            silent()
            if (Address.site(url) != site) view.settings.mediaPlaybackRequiresUserGesture = !playsAtOnce
            playsAtOnce = false
            site = Address.site(url)
            failed = false
            pending = url
            host.onAddress(url)
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) {
            if (!failed) host.onAddress(url)
            host.onNavigationChanged()
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (!request.isForMainFrame) return
            val failure = when (error.errorCode) {
                ERROR_HOST_LOOKUP -> Failure.NotFound
                ERROR_FAILED_SSL_HANDSHAKE -> Failure.Insecure
                else -> Failure.Other
            }
            failed = true
            host.onFailure(request.url.toString(), failure, error.description.toString())
        }

        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            handler.cancel()
            // A picture or script on another host must not take the whole page down.
            if (Address.host(error.url) != Address.host(pending)) return
            failed = true
            host.onFailure(error.url, Failure.Insecure, when (error.primaryError) {
                SslError.SSL_EXPIRED, SslError.SSL_NOTYETVALID, SslError.SSL_DATE_INVALID -> "Its certificate is out of date."
                SslError.SSL_IDMISMATCH -> "Its certificate belongs to another site."
                else -> "Nobody this phone trusts has signed its certificate."
            })
        }

        override fun onReceivedHttpAuthRequest(view: WebView, handler: HttpAuthHandler, authHost: String, realm: String) {
            on.askLogin(authHost) { login -> if (login == null) handler.cancel() else handler.proceed(login.first, login.second) }
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            on.onRendererGone()
            return true
        }
    }

    private inner class Chrome : WebChromeClient() {
        override fun onProgressChanged(view: WebView, newProgress: Int) = host.onProgress(newProgress)
        override fun onReceivedTitle(view: WebView, title: String) {
            if (!failed) host.onTitle(title)
        }

        override fun onShowCustomView(view: View, callback: CustomViewCallback) = on.showFullScreen(view, callback::onCustomViewHidden)
        override fun onHideCustomView() = on.showFullScreen(null) {}

        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean {
            if (!isUserGesture) return false
            (resultMsg.obj as WebView.WebViewTransport).webView = on.newWindow(isDialog) ?: return false
            resultMsg.sendToTarget()
            return true
        }

        override fun onCloseWindow(window: WebView) = on.closeWindow(window)

        override fun onShowFileChooser(view: WebView, done: ValueCallback<Array<Uri>>, params: FileChooserParams): Boolean {
            on.chooseFiles(params, done)
            return true
        }

        override fun onPermissionRequest(request: PermissionRequest) {
            val site = Address.host(request.origin.toString()) ?: return request.deny()
            // Protected video needs an identifier of this phone. Private tabs don't hand it out.
            if (request.resources.all { it == PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID }) {
                return if (profile == null) request.grant(request.resources) else request.deny()
            }
            val known = request.resources.filter { it == PermissionRequest.RESOURCE_AUDIO_CAPTURE || it == PermissionRequest.RESOURCE_VIDEO_CAPTURE }
            if (known.isEmpty()) return request.deny()
            on.askPermission(site, known) { yes -> if (yes) request.grant(known.toTypedArray()) else request.deny() }
        }

        override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) {
            on.askPermission(Address.host(origin) ?: origin, listOf(LOCATION)) { yes -> callback.invoke(origin, yes, false) }
        }
    }

    companion object {
        const val LOCATION = "location"

        /** Whether private tabs can keep their cookies apart. Without it they would leak into ordinary tabs. */
        fun privateTabsSupported() = WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)
    }
}
