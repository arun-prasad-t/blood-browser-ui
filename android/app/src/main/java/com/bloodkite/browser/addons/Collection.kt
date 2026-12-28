package com.bloodkite.browser.addons

import android.os.Handler
import android.os.Looper
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.concurrent.ExecutorService

/**
 * Mozilla's collection of extensions. What to ask there and how to read it is decided in Rust; this loads it.
 * Files come straight from Mozilla, and only for something the person chose. Used on the main thread.
 */
class Collection(private val addons: Addons, private val network: ExecutorService, private val folder: File) {
    /** [entry] is what the Rust side knows about it, or null for one of the short list, which knows no more than this. */
    class Entry(val id: String, val name: String, val summary: String, val users: Long, val page: String?, val missing: List<String>, val entry: JSONObject?)

    /** The window, while there is one. */
    interface Window {
        /** What a list of the collection shows is not what it was. */
        fun collectionChanged()

        /** Asks the person about an extension that is here now. */
        fun askAddon(offer: Offer)
        fun notAdded(why: String)
    }

    var window: Window? = null
        set(value) {
            field = value
            if (value != null) update()
        }

    private val main = Handler(Looper.getMainLooper())
    private val coming = HashSet<String>()

    var text = ""
    var busy = false
        private set

    /** What the last search found, or null if there was none. */
    var found: Result<List<Entry>>? = null
        private set

    /** The ones that we tried. */
    val tried: List<Entry> by lazy {
        (addons.call("tried") as? JSONArray)?.objects().orEmpty()
            .map { Entry(it.getString("id"), it.getString("name"), it.getString("does"), 0, null, emptyList(), null) }
    }

    fun isComing(entry: Entry) = entry.id in coming

    fun search() {
        val url = addons.call("searchUrl", "text" to text) as? String ?: return
        busy = true
        window?.collectionChanged()
        load({ String(Http.get(url, ANSWER)) }) { answer ->
            // Someone may have gone back to the short list by now.
            if (!busy) return@load
            busy = false
            found = answer.mapCatching(::entries)
            window?.collectionChanged()
        }
    }

    fun back() {
        text = ""
        busy = false
        found = null
        window?.collectionChanged()
    }

    /** Loads an extension, and then asks about it. */
    fun get(entry: Entry) {
        if (!coming.add(entry.id)) return
        window?.collectionChanged()
        entry.entry?.let { return download(entry.id, it, true) }
        val url = addons.call("entryUrl", "id" to entry.id) as? String ?: return
        load({ String(Http.get(url, ANSWER)) }) { answer ->
            answer.mapCatching { text -> entries(text).find { it.id == entry.id }?.entry ?: throw IOException("Mozilla’s collection doesn’t have it any more.") }
                .onSuccess { download(entry.id, it, true) }.onFailure { failed(entry.id, it) }
        }
    }

    private fun entries(answer: String) = (addons.ask("entries", "text" to answer) as JSONArray).objects().map {
        Entry(it.getString("id"), it.getString("name"), it.getString("summary"), it.getLong("users"), it.getString("page").ifEmpty { null },
            it.getJSONArray("missing").strings(), it)
    }

    private fun download(id: String, entry: JSONObject, asked: Boolean) {
        val file = File.createTempFile("addon", ".zip", folder)
        load({ file.writeBytes(Http.get(entry.getString("file"), FILE)) }) { done ->
            val offer = done.mapCatching { addons.offer(file, entry) }
            file.delete()
            coming.remove(id)
            offer.onSuccess {
                when {
                    asked -> window?.run { collectionChanged(); askAddon(it) } ?: addons.decide(it, false)
                    // An update that wants nothing new goes in without a question.
                    !it.wantsMore -> addons.decide(it, true)
                    else -> window?.askAddon(it) ?: addons.decide(it, false)
                }
            }.onFailure { if (asked) failed(id, it) else Log.w(TAG, "$id didn't update", it) }
        }
    }

    private fun failed(id: String, why: Throwable) {
        coming.remove(id)
        window?.collectionChanged()
        window?.notAdded(why.message.orEmpty())
    }

    /** Looks for newer releases of what came from there. The Rust side gives an address once a day at most. */
    private fun update() {
        val url = addons.call("updatesUrl") as? String ?: return
        load({ String(Http.get(url, ANSWER)) }) { answer ->
            val newer = answer.getOrNull()?.let { addons.call("updates", "text" to it) } as? JSONArray ?: return@load
            newer.objects().forEach { download(it.getString("id"), it, false) }
        }
    }

    private fun <T> load(work: () -> T, then: (Result<T>) -> Unit) = network.execute {
        val result = runCatching(work)
        main.post { then(result) }
    }

    private companion object {
        const val TAG = "Collection"
        const val ANSWER = 8_000_000
        const val FILE = 100_000_000
    }
}
