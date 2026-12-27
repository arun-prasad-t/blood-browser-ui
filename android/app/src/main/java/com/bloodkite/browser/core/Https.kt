package com.bloodkite.browser.core

/** The address changes of HTTPS-only mode. */
object Https {
    private val ipv4 = Regex("""\d{1,3}(\.\d{1,3}){3}""")

    /**
     * The https address to try instead of [url], or null to leave it alone. Phones and boxes at home are left alone:
     * they are reached by number or by a `.local` name, and nobody gives those certificates.
     */
    fun upgrade(url: String): String? {
        if (!url.startsWith("http://", true)) return null
        val host = Address.host(url) ?: return null
        if (host == "localhost" || host.endsWith(".localhost") || host.endsWith(".local") || host.startsWith("[") || ipv4.matches(host)) return null
        val rest = url.substring("http://".length)
        val end = rest.indexOfAny(charArrayOf('/', '?', '#')).let { if (it < 0) rest.length else it }
        // Port 80 is where http lives. Any other was chosen, so it is kept.
        return "https://" + rest.substring(0, end).removeSuffix(":80") + rest.substring(end)
    }
}
