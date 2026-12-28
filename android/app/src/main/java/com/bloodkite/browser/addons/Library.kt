package com.bloodkite.browser.addons

import com.bloodkite.browser.core.Bookmark
import com.bloodkite.browser.core.Store
import com.bloodkite.browser.core.Visit
import org.json.JSONArray
import org.json.JSONObject

/** Bookmarks and history for extensions with a permission for them. The same as `ask` in `desktop/src/addons.rs`. */
internal class Library(private val store: Store) {
    fun ask(method: String, args: JSONArray): Any? {
        val arg = args.optJSONObject(0) ?: JSONObject()
        val url = arg.optString("url")
        return when (method) {
            "history.search" -> {
                // Without a start, Firefox means the last day.
                val since = arg.optDouble("startTime", System.currentTimeMillis() - 86_400_000.0)
                val limit = arg.optInt("maxResults", 100)
                JSONArray(store.history().filter { it.at >= since && hit(arg.optString("text"), it.title, it.url) }.take(limit).map(::visit))
            }
            "history.getVisits" -> JSONArray(store.history().filter { it.url == url }
                .map { JSONObject().put("id", it.url).put("visitId", "1").put("visitTime", it.at) })
            "history.addUrl" -> store.visit(url, arg.optString("title")).let { null }
            "history.deleteUrl" -> store.removeVisit(url).let { null }
            "bookmarks.search" -> {
                val text = args.opt(0) as? String ?: arg.optString("query")
                marks { hit(text, it.title, it.url) && (url.isEmpty() || it.url == url) }
            }
            "bookmarks.getTree" -> JSONArray(listOf(folder("root________", "", JSONArray(listOf(
                folder("unfiled_____", "Bookmarks", marks { true }).put("parentId", "root________"))))))
            "bookmarks.getChildren" -> marks { true }
            "bookmarks.getRecent" -> JSONArray(store.bookmarks.asReversed().take(args.optInt(0, 10)).map(::mark))
            "bookmarks.get" -> {
                val wanted = args.optJSONArray(0)?.strings() ?: listOf(args.optString(0))
                marks { it.url in wanted }
            }
            "bookmarks.create" -> {
                if (url.isEmpty()) error("Folders aren't supported")
                if (!store.isBookmarked(url)) store.toggleBookmark(url, arg.optString("title"))
                mark(store.bookmarks.first { it.url == url })
            }
            "bookmarks.remove" -> args.optString(0).let { if (store.isBookmarked(it)) store.toggleBookmark(it, "") }.let { null }
            else -> error("$method isn't available in this browser")
        }
    }

    private fun hit(text: String, title: String, url: String): Boolean {
        val hay = "$title $url".lowercase()
        return text.lowercase().split(' ').all { it in hay }
    }

    private fun visit(v: Visit) =
        JSONObject().put("id", v.url).put("url", v.url).put("title", v.title).put("lastVisitTime", v.at).put("visitCount", v.count)

    private fun mark(b: Bookmark) = JSONObject().put("id", b.url).put("parentId", "unfiled_____").put("title", b.title)
        .put("url", b.url).put("type", "bookmark").put("dateAdded", 0)

    private fun marks(fits: (Bookmark) -> Boolean) = JSONArray(store.bookmarks.filter(fits).map(::mark))

    private fun folder(id: String, title: String, children: JSONArray) =
        JSONObject().put("id", id).put("title", title).put("type", "folder").put("children", children)
}
