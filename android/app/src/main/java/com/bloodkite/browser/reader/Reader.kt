package com.bloodkite.browser.reader

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.text.TextUtils
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.webkit.WebViewCompat
import com.bloodkite.browser.R
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Blocklist
import com.bloodkite.browser.core.Store
import com.bloodkite.browser.page.isMetered
import com.bloodkite.browser.ui.Kit
import com.bloodkite.browser.ui.weight
import java.io.ByteArrayInputStream

/** An article on a calm page of its own, and its voice. Lives as long as its screen, also when that is built again. */
class Reader(
    private val activity: Activity,
    private val article: Article,
    private val store: Store,
    private val blocklist: Blocklist,
    /** Keeps the pictures of a private tab away from ordinary cookies. */
    private val profile: String?,
    private val on: Host,
) : Speaker.Listener {
    interface Host {
        fun closeReader()
        fun openFromReader(url: String)
    }

    private val speaker = Speaker(activity, article.passages, article.lang, this)
    private var shown: View? = null
    private var listening = false

    /** How far down the article is scrolled, from 0 to 1, for when the phone is turned. */
    private var place = 0f

    private var player: View? = null
    private var playButton: ImageView? = null
    private var now: TextView? = null

    fun pause() = speaker.pause()

    fun view(kit: Kit): View {
        val page = page(kit)
        fun size(by: Int) {
            val percent = (store.settings.readerPercent + by).coerceIn(70, 250)
            store.settings = store.settings.copy(readerPercent = percent)
            page.settings.textZoom = percent
        }
        val top = kit.row(
            kit.iconButton(R.drawable.ic_arrow_left, "Back") { on.closeReader() },
            kit.text(Address.display(article.url), 16f, kit.colors.quiet, lines = 1).weight(1f),
            kit.iconButton(R.drawable.ic_a_arrow_down, "Smaller text") { size(-10) },
            kit.iconButton(R.drawable.ic_a_arrow_up, "Bigger text") { size(10) },
            kit.iconButton(R.drawable.ic_headphones, "Read aloud") {
                listening = true
                speaker.play()
                onSpeaker()
            },
        ).apply {
            minimumHeight = kit.dp(56)
            setPadding(kit.dp(8), 0, kit.dp(8), 0)
        }
        val made = kit.column(top, page.apply { layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f) }, player(kit))
        shown = made
        made.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) {
                place = place(page)
                activity.window.decorView.post {
                    page.destroy()
                    // Not when the same reader was only drawn again.
                    if (shown === made) speaker.close()
                }
            }
        })
        onSpeaker()
        return made
    }

    private fun place(page: WebView): Float {
        @Suppress("DEPRECATION")
        val height = page.contentHeight * page.scale
        return if (height > 0) page.scrollY / height else place
    }

    // The voice

    private fun player(kit: Kit): View {
        val play = kit.iconButton(R.drawable.ic_pause, "Pause") { if (speaker.speaking) speaker.pause() else speaker.play() }
        val text = kit.text("", 14f, kit.colors.quiet, lines = 2)
        val speed = kit.button(label(speaker.rate)) {}
        speed.setOnClickListener {
            speaker.rate = RATES[(RATES.indexOf(speaker.rate) + 1) % RATES.size]
            ((speed as LinearLayout).getChildAt(0) as TextView).text = label(speaker.rate)
            speed.contentDescription = "Speed ${label(speaker.rate)}"
        }
        speed.contentDescription = "Speed ${label(speaker.rate)}"
        playButton = play
        now = text
        return kit.column(
            text.apply { setPadding(kit.dp(16), kit.dp(10), kit.dp(16), 0) },
            kit.row(
                kit.iconButton(R.drawable.ic_skip_back, "Previous paragraph") { speaker.move(-1) }, play,
                kit.iconButton(R.drawable.ic_skip_forward, "Next paragraph") { speaker.move(1) },
                View(activity).weight(1f, 1), speed,
                kit.iconButton(R.drawable.ic_x, "Stop reading aloud") {
                    listening = false
                    speaker.pause()
                    onSpeaker()
                },
            ).apply { setPadding(kit.dp(6), kit.dp(2), kit.dp(6), kit.dp(6)) },
        ).apply {
            setBackgroundColor(kit.colors.frame)
            layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT)
            player = this
        }
    }

    private fun label(rate: Float) = "${rate.toString().removeSuffix(".0")}×"

    override fun onSpeaker() {
        player?.visibility = if (listening) View.VISIBLE else View.GONE
        // Android stops apps that are out of sight, and with them the voice.
        shown?.keepScreenOn = speaker.speaking
        now?.text = speaker.passage
        playButton?.apply {
            setImageResource(if (speaker.speaking) R.drawable.ic_pause else R.drawable.ic_play)
            contentDescription = if (speaker.speaking) "Pause" else "Play"
        }
    }

    override fun onSpeakerFailed(why: String) {
        listening = false
        onSpeaker()
        Toast.makeText(activity, why, Toast.LENGTH_LONG).show()
    }

    // The page

    @SuppressLint("ViewConstructor")
    private fun page(kit: Kit) = WebView(activity).apply {
        if (profile != null) WebViewCompat.setProfile(this, profile)
        setBackgroundColor(kit.colors.surface)
        // Scripts stay off, as they are unless asked for. The article comes from a page that nobody checked.
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.textZoom = store.settings.readerPercent
        settings.blockNetworkImage = store.settings.imagesOnWifiOnly && activity.isMetered()
        webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val url = request.url.toString()
                if (request.hasGesture() && Address.isWeb(url)) on.openFromReader(url)
                return true
            }

            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                if (!store.settings.blockAds || !blocklist.blocks(request.url.host ?: return null)) return null
                return WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
            }

            override fun onPageFinished(view: WebView, url: String) {
                if (place <= 0f) return
                // The height is known a moment after the text is there.
                view.postDelayed({
                    @Suppress("DEPRECATION")
                    if (view.isAttachedToWindow) view.scrollTo(0, (place * view.contentHeight * view.scale).toInt())
                }, 150)
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                view.post { on.closeReader() }
                return true
            }
        }
        loadDataWithBaseURL(article.url, html(kit), "text/html", "utf-8", null)
    }

    private fun html(kit: Kit): String {
        fun color(value: Int) = "#%06X".format(value and 0xFFFFFF)
        val c = kit.colors
        val text = color(c.text)
        val quiet = color(c.quiet)
        val line = color(c.line)
        fun safe(value: String) = TextUtils.htmlEncode(value)
        val from = listOf(article.byline, article.site.ifEmpty { Address.display(article.url) }, "${article.minutes} min").filter { it.isNotBlank() }.joinToString(" · ")
        return """<!doctype html><html lang="${safe(article.lang)}" dir="${safe(article.dir.ifEmpty { "auto" })}"><head><meta charset="utf-8">
            <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src http: https: data:; style-src 'unsafe-inline'; form-action 'none'">
            <meta name="viewport" content="width=device-width, initial-scale=1"><title>${safe(article.title)}</title><style>
            body{margin:0;background:${color(c.surface)};color:$text;font:18px/1.6 sans-serif;overflow-wrap:break-word}
            main{max-width:42rem;margin:0 auto;padding:12px 20px 64px}
            h1{font-size:1.7em;line-height:1.2;margin:0 0 .5em}h2,h3,h4{line-height:1.3;margin:1.6em 0 .5em}
            .from{color:$quiet;font-size:.85em;margin:0 0 2em}a{color:${color(c.accent)}}
            img,picture,svg,figure{max-width:100%;height:auto;margin-inline:0}img{border-radius:8px}
            figcaption,small{color:$quiet;font-size:.85em}pre{overflow-x:auto;font-size:.85em}
            blockquote{margin-inline:0;padding-inline-start:1em;border-inline-start:3px solid $line}
            table{display:block;overflow-x:auto;border-collapse:collapse}td,th{border:1px solid $line;padding:.4em .6em}
            iframe,video,audio,object,embed,form{display:none}</style></head>
            <body><main><h1>${safe(article.title)}</h1><p class="from">${safe(from)}</p>${article.html}</main></body></html>"""
    }

    companion object {
        private val RATES = listOf(1f, 1.25f, 1.5f, 2f, 0.75f)

        /** The script that looks for an article. Read when it is needed, since it is long and rarely used. */
        fun script(context: Context): String {
            fun read(name: String) = context.assets.open("reader/$name").bufferedReader().use { it.readText() }
            return read("extract.js").replace("\$READABILITY", read("Readability.js"))
        }
    }
}
