package com.bloodkite.browser.core

import java.net.IDN
import java.net.URI
import java.net.URLEncoder

enum class SearchEngine(val label: String, private val base: String) {
    DuckDuckGo("DuckDuckGo", "https://duckduckgo.com/"),
    Google("Google", "https://www.google.com/search"),
    Bing("Bing", "https://www.bing.com/search"),
    Brave("Brave Search", "https://search.brave.com/search");

    fun searchUrl(query: String): String = "$base?q=${URLEncoder.encode(query, "UTF-8")}"
}

/**
 * Turns what a person typed in the address bar into a URL. The same rules as `crates/core/src/address.rs`:
 * change both together.
 */
object Address {
    private val schemes = setOf("http", "https")
    private val ipv4 = Regex("""(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})""")
    private val ipv6 = Regex("""\[[0-9a-fA-F:.]*:[0-9a-fA-F:.]*]""")

    /** The URL to open: an address if [typed] looks like one, else a search. Null for blank text. */
    fun resolve(typed: String, engine: SearchEngine): String? {
        val text = typed.trim()
        if (text.isEmpty()) return null
        val scheme = text.substringBefore(':', "").lowercase()
        if (scheme in schemes && text.length > scheme.length + 3 && text.startsWith("://", scheme.length) &&
            text.none { it.isWhitespace() }
        ) {
            return withPath(scheme + text.substring(scheme.length))
        }
        if (looksLikeHost(text)) return withPath((if (isLocal(text)) "http://" else "https://") + text)
        return engine.searchUrl(text)
    }

    private fun withPath(url: String): String {
        val start = url.indexOf("://") + 3
        val end = url.indexOfAny(charArrayOf('/', '?', '#'), start)
        return when {
            end < 0 -> "$url/"
            url[end] == '/' -> url
            else -> url.substring(0, end) + "/" + url.substring(end)
        }
    }

    private fun hostWithoutPort(text: String): String? {
        val authority = text.split('/', '?', '#', limit = 2)[0]
        if (authority.startsWith("[")) return authority.substringBefore(']') + "]"
        val port = authority.substringAfter(':', "")
        if (':' in authority && (port.toIntOrNull() ?: -1) !in 0..65535) return null
        return authority.substringBefore(':')
    }

    private fun isLocal(text: String): Boolean {
        val host = hostWithoutPort(text) ?: return false
        return host == "localhost" || host.endsWith(".localhost") || ipv6.matches(host) ||
            ipv4.matchEntire(host)?.groupValues?.drop(1)?.all { it.toInt() <= 255 } == true
    }

    private fun looksLikeHost(text: String): Boolean {
        if (text.any { it.isWhitespace() } || '@' in text) return false
        if (isLocal(text)) return true
        val host = (hostWithoutPort(text) ?: return false).removeSuffix(".")
        val tld = host.substringAfterLast('.', "")
        if (tld.length < 2 || !tld.all { it.isLetter() || it == '-' || tld.startsWith("xn--") && it.isDigit() }) return false
        if (host.split('.').any { it.isEmpty() }) return false
        val ascii = runCatching { IDN.toASCII(host) }.getOrNull() ?: return false
        return ascii.length <= 253 && ascii.all { it.isLetterOrDigit() || it in "-._" }
    }

    fun host(url: String): String? {
        if (!isWeb(url)) return null
        val authority = url.substringAfter("://").split('/', '?', '#', limit = 2)[0].substringAfterLast('@')
        val host = if (authority.startsWith("[")) authority.substringBefore(']') + "]" else authority.substringBefore(':')
        return host.lowercase().ifEmpty { null }
    }

    /** Host without a leading `www.`. Engine choices are remembered under this name. */
    fun site(url: String): String? = host(url)?.removePrefix("www.")

    fun isWeb(url: String): Boolean = url.startsWith("http://", true) || url.startsWith("https://", true)

    private val media = Regex("(?i)https?://[^/?#]+/[^?#]*\\.(mp4|m4v|webm|mov|ogv|mp3|m4a|aac|oga|ogg|opus|flac|wav)([?#].*)?")

    /** Whether [url] names a film or a sound itself, not a page about it. */
    fun isMedia(url: String): Boolean = media.matches(url)

    /** What the address bar shows for a page while it isn't being edited. */
    fun display(url: String): String = site(url)?.let { site ->
        val port = runCatching { URI(url).port }.getOrDefault(-1)
        if (port > 0) "$site:$port" else site
    } ?: url

    /** The host among [known] that is a likely misspelling away from [host]. */
    fun nearMiss(host: String, known: Collection<String>): String? =
        known.asSequence().filter { it != host }.map { it to distance(it, host, 2) }
            .filter { it.second <= 2 && host.length > 5 }.minByOrNull { it.second }?.first

    private fun distance(a: String, b: String, limit: Int): Int {
        if (kotlin.math.abs(a.length - b.length) > limit) return limit + 1
        var row = IntArray(b.length + 1) { it }
        for (i in 1..a.length) {
            val next = IntArray(b.length + 1)
            next[0] = i
            for (j in 1..b.length) {
                next[j] = minOf(row[j] + 1, next[j - 1] + 1, row[j - 1] + if (a[i - 1] == b[j - 1]) 0 else 1)
            }
            row = next
        }
        return row[b.length]
    }
}
