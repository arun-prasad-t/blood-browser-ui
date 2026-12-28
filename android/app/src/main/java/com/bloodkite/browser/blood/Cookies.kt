package com.bloodkite.browser.blood

import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/** Turns what the engine says about its cookies into what a server would have sent. */
object Cookies {
    /** Those that [host] gets, from the answer to `Storage.getCookies`. */
    fun of(answer: JSONObject, host: String): List<String> {
        val all = answer.optJSONArray("cookies") ?: return emptyList()
        return (0 until all.length()).map(all::getJSONObject).filter { isFor(it.optString("domain"), host) }.map(::header)
    }

    private fun isFor(domain: String, host: String) = domain.removePrefix(".") == host || domain.startsWith(".") && host.endsWith(domain)

    private fun header(c: JSONObject) = buildString {
        append(c.getString("name")).append('=').append(c.getString("value"))
        // Only cookies meant for subdomains too start with a dot. The others must not name a domain.
        c.optString("domain").takeIf { it.startsWith(".") }?.let { append("; Domain=").append(it.drop(1)) }
        append("; Path=").append(c.optString("path", "/"))
        val expires = c.optDouble("expires", -1.0)
        if (expires > 0) append("; Expires=").append(date(expires.toLong()))
        if (c.optBoolean("secure")) append("; Secure")
        if (c.optBoolean("httpOnly")) append("; HttpOnly")
        c.optString("sameSite").takeIf { it.isNotEmpty() }?.let { append("; SameSite=").append(it) }
    }

    private fun date(seconds: Long): String =
        SimpleDateFormat("EEE, dd MMM yyyy HH:mm:ss 'GMT'", Locale.US).apply { timeZone = TimeZone.getTimeZone("GMT") }.format(Date(seconds * 1000))
}
