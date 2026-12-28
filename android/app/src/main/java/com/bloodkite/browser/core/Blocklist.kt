package com.bloodkite.browser.core

/** Ad and tracker hosts. The list itself is `crates/core/data/blocklist.txt`, shared with the desktop app. */
class Blocklist(lines: Sequence<String>) {
    private val hosts = lines.map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("#") }.toHashSet()

    fun blocks(host: String): Boolean {
        var rest = host.lowercase()
        while (true) {
            if (rest in hosts) return true
            val dot = rest.indexOf('.')
            if (dot < 0) return false
            rest = rest.substring(dot + 1)
        }
    }
}
