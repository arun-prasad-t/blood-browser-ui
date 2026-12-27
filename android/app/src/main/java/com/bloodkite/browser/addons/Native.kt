package com.bloodkite.browser.addons

/**
 * The part of the app that runs extensions, written in Rust and shared with the desktop app: `crates/android`.
 * [open] gives the number that the others take, or 0. All but [call] may be used from any thread.
 */
object Native {
    init {
        System.loadLibrary("bloodkite")
    }

    @JvmStatic external fun open(folder: String, platform: String, blockAds: Boolean): Long

    /** Answers with JSON: `v` is the value or `x` says what went wrong, and `actions` are for the app to do. */
    @JvmStatic external fun call(at: Long, what: String, args: String): String

    /** A line of JSON about a file of an extension, then the file. [kind] is empty when a web page asks. */
    @JvmStatic external fun resource(at: Long, addon: String, path: String, kind: String): ByteArray?

    /** Whether a page of the host [page] must not load [url]. */
    @JvmStatic external fun blocks(at: Long, url: String, page: String, private: Boolean): Boolean
}
