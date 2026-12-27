package com.bloodkite.browser.core

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

/** `Fast` is the Blood engine. `Full` is the web engine that ships with the phone. */
enum class Engine { Fast, Full }

enum class Theme(val label: String) { System("Same as phone"), Light("Light"), Dark("Dark") }

data class Settings(
    val search: SearchEngine = SearchEngine.DuckDuckGo,
    val theme: Theme = Theme.System,
    val defaultEngine: Engine = Engine.Full,
    /** Only read when the ad blocker is put in place, which is an extension now. */
    val blockAds: Boolean = true,
    /** Ask the search engine for suggestions while typing. Never in private tabs. */
    val searchSuggestions: Boolean = true,
    /** Background tabs sleep after this many minutes; 0 turns it off. */
    val sleepAfterMinutes: Int = 10,
    /** Past this many awake tabs, the one used longest ago goes to sleep. */
    val awakeTabs: Int = 4,
    val sleepOnLeave: Boolean = false,
    val imagesOnWifiOnly: Boolean = false,
    val textPercent: Int = 100,
    val keepHistory: Boolean = true,
    /** Try https for every http address, and ask before opening a site that has none. */
    val httpsOnly: Boolean = false,
    /** Puts Quit in the menu, which forgets everything but bookmarks, downloads and settings. */
    val clearOnQuit: Boolean = false,
    /** Text size in the reader. */
    val readerPercent: Int = 100,
)

data class Visit(val url: String, val title: String, val at: Long, val count: Int)
data class Bookmark(val url: String, val title: String)
data class Download(val id: Long, val name: String, val url: String, val at: Long)
data class SavedTab(val url: String, val title: String, val engine: Engine?, val at: Long)
data class Suggestion(val url: String, val title: String, val bookmarked: Boolean)

/** Everything kept between runs, as JSON files in one folder. Used from one thread; files are written on another. */
class Store(private val dir: File, private val now: () -> Long = System::currentTimeMillis) {
    private val writer = Executors.newSingleThreadExecutor { Thread(it, "store").apply { isDaemon = true } }
    private val history = ArrayList<Visit>()
    private val sites = sortedMapOf<String, Engine>()

    val bookmarks = ArrayList<Bookmark>()
    val downloads = ArrayList<Download>()

    var settings = Settings()
        set(value) {
            field = value
            saveSettings()
        }

    init {
        dir.mkdirs()
        obj("settings")?.let { settings = readSettings(it) }
        list("history") { history += Visit(it.getString("url"), it.getString("title"), it.getLong("at"), it.getInt("count")) }
        list("bookmarks") { bookmarks += Bookmark(it.getString("url"), it.getString("title")) }
        list("downloads") { downloads += Download(it.getLong("id"), it.getString("name"), it.getString("url"), it.getLong("at")) }
        obj("sites")?.let { o -> for (k in o.keys()) sites[k] = enumOr(o.optString(k), Engine.Full) }
    }

    // Engine choice

    fun engineFor(url: String): Engine = siteChoice(url) ?: if (Address.isWeb(url)) settings.defaultEngine else Engine.Full

    fun siteChoice(url: String): Engine? = Address.site(url)?.let { sites[it] }

    fun rememberEngine(url: String, engine: Engine) {
        sites[Address.site(url) ?: return] = engine
        saveSites()
    }

    fun forgetEngine(site: String) {
        if (sites.remove(site) != null) saveSites()
    }

    fun sites(): Map<String, Engine> = sites

    private fun saveSites() = save("sites", JSONObject().apply { sites.forEach { (k, v) -> put(k, v.name) } })

    // History, oldest first in memory

    fun visit(url: String, title: String) {
        if (!settings.keepHistory || !Address.isWeb(url)) return
        val at = history.indexOfLast { it.url == url }
        val old = if (at >= 0) history.removeAt(at) else null
        history += Visit(url, title.ifEmpty { old?.title.orEmpty() }, now(), (old?.count ?: 0) + 1)
        while (history.size > HISTORY_LIMIT) history.removeAt(0)
        saveHistory()
    }

    fun setTitle(url: String, title: String) {
        val at = history.indexOfLast { it.url == url }
        if (at < 0 || title.isEmpty() || history[at].title == title) return
        history[at] = history[at].copy(title = title)
        saveHistory()
    }

    /** Newest first. */
    fun history(): List<Visit> = history.asReversed()

    fun removeVisit(url: String) {
        if (history.removeAll { it.url == url }) saveHistory()
    }

    fun clearHistory() {
        history.clear()
        saveHistory()
    }

    private fun saveHistory() = save("history", array(history) {
        put("url", it.url).put("title", it.title).put("at", it.at).put("count", it.count)
    })

    /** Best first: addresses that start with the text, then bookmarks, then the most visited. */
    fun suggest(text: String, limit: Int): List<Suggestion> {
        val words = text.lowercase().split(' ').filter { it.isNotBlank() }
        if (words.isEmpty()) return emptyList()
        fun matches(url: String, title: String): Boolean {
            val hay = "$url $title".lowercase()
            return words.all { it in hay }
        }
        fun lead(url: String) = if (Address.site(url)?.startsWith(words[0]) == true) 1000 else 0
        val marked = bookmarks.filter { matches(it.url, it.title) }
        val known = marked.mapTo(HashSet()) { it.url }
        val found = marked.map { (50 + lead(it.url)) to Suggestion(it.url, it.title, true) } +
            history().filter { it.url !in known && matches(it.url, it.title) }
                .map { (minOf(it.count, 40) + lead(it.url)) to Suggestion(it.url, it.title, false) }
        return found.sortedByDescending { it.first }.take(limit).map { it.second }
    }

    // Bookmarks and downloads

    fun isBookmarked(url: String) = bookmarks.any { it.url == url }

    /** True if the page is bookmarked now. */
    fun toggleBookmark(url: String, title: String): Boolean {
        val removed = bookmarks.removeAll { it.url == url }
        if (!removed) bookmarks += Bookmark(url, title.ifEmpty { Address.display(url) })
        save("bookmarks", array(bookmarks) { put("url", it.url).put("title", it.title) })
        return !removed
    }

    fun addDownload(download: Download) {
        downloads.add(0, download)
        while (downloads.size > DOWNLOAD_LIMIT) downloads.removeAt(downloads.lastIndex)
        saveDownloads()
    }

    fun removeDownload(id: Long) {
        if (downloads.removeAll { it.id == id }) saveDownloads()
    }

    private fun saveDownloads() = save("downloads", array(downloads) {
        put("id", it.id).put("name", it.name).put("url", it.url).put("at", it.at)
    })

    // Tabs. Private tabs must never be passed in.

    fun saveTabs(tabs: List<SavedTab>, selected: Int) = save("tabs", JSONObject().put("selected", selected).put("tabs", tabs(tabs)))

    fun loadTabs(): Pair<List<SavedTab>, Int> {
        val o = obj("tabs") ?: return emptyList<SavedTab>() to 0
        return o.optJSONArray("tabs")?.objects()?.map(::tab).orEmpty() to o.optInt("selected")
    }

    /** Tabs closed lately, newest first. They tell where someone has been, so without history they aren't kept. */
    fun saveClosed(tabs: List<SavedTab>) = save("closed", tabs(if (settings.keepHistory) tabs else emptyList()))

    fun loadClosed(): List<SavedTab> = ArrayList<SavedTab>().apply { list("closed") { add(tab(it)) } }

    private fun tabs(tabs: List<SavedTab>) = array(tabs) {
        put("url", it.url).put("title", it.title).put("engine", it.engine?.name ?: "").put("at", it.at)
    }

    private fun tab(o: JSONObject) =
        SavedTab(o.getString("url"), o.getString("title"), Engine.entries.find { it.name == o.optString("engine") }, o.optLong("at"))

    // Files

    private fun saveSettings() = settings.run {
        save("settings", JSONObject().put("search", search.name).put("theme", theme.name).put("defaultEngine", defaultEngine.name)
            .put("blockAds", blockAds).put("searchSuggestions", searchSuggestions).put("sleepAfterMinutes", sleepAfterMinutes)
            .put("awakeTabs", awakeTabs).put("sleepOnLeave", sleepOnLeave).put("imagesOnWifiOnly", imagesOnWifiOnly)
            .put("textPercent", textPercent).put("keepHistory", keepHistory)
            .put("httpsOnly", httpsOnly).put("clearOnQuit", clearOnQuit).put("readerPercent", readerPercent))
    }

    private fun readSettings(o: JSONObject): Settings {
        val d = Settings()
        return Settings(
            enumOr(o.optString("search"), d.search), enumOr(o.optString("theme"), d.theme),
            enumOr(o.optString("defaultEngine"), d.defaultEngine), o.optBoolean("blockAds", d.blockAds),
            o.optBoolean("searchSuggestions", d.searchSuggestions), o.optInt("sleepAfterMinutes", d.sleepAfterMinutes),
            o.optInt("awakeTabs", d.awakeTabs), o.optBoolean("sleepOnLeave", d.sleepOnLeave),
            o.optBoolean("imagesOnWifiOnly", d.imagesOnWifiOnly), o.optInt("textPercent", d.textPercent),
            o.optBoolean("keepHistory", d.keepHistory), o.optBoolean("httpsOnly", d.httpsOnly),
            o.optBoolean("clearOnQuit", d.clearOnQuit), o.optInt("readerPercent", d.readerPercent),
        )
    }

    private inline fun <reified T : Enum<T>> enumOr(name: String, default: T): T = enumValues<T>().find { it.name == name } ?: default

    private inline fun <T> array(items: List<T>, crossinline fill: JSONObject.(T) -> Unit) =
        JSONArray().apply { items.forEach { put(JSONObject().apply { fill(it) }) } }

    private fun JSONArray.objects() = (0 until length()).map { getJSONObject(it) }

    /** Holds the text now, so later changes don't reach the file halfway. A crash leaves the old file or the new one. */
    private fun save(name: String, value: Any) {
        val text = value.toString()
        writer.execute {
            val temp = File(dir, "$name.tmp")
            runCatching {
                temp.writeText(text)
                temp.renameTo(File(dir, "$name.json"))
            }
        }
    }

    /** Waits until everything so far is on disk. */
    fun flush() {
        writer.submit {}.get()
    }

    private fun obj(name: String) = runCatching { JSONObject(File(dir, "$name.json").readText()) }.getOrNull()

    private fun list(name: String, each: (JSONObject) -> Unit) {
        val array = runCatching { JSONArray(File(dir, "$name.json").readText()) }.getOrNull() ?: return
        for (item in array.objects()) runCatching { each(item) }
    }

    private companion object {
        const val HISTORY_LIMIT = 5000
        const val DOWNLOAD_LIMIT = 200
    }
}
