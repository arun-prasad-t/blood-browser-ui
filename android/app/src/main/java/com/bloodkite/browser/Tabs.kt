package com.bloodkite.browser

import android.os.Bundle
import android.os.SystemClock
import com.bloodkite.browser.core.Address
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.SavedTab
import com.bloodkite.browser.core.Store
import com.bloodkite.browser.page.Failure
import com.bloodkite.browser.page.Page

class Tab(val private: Boolean, var url: String = "", var title: String = "") {
    /** Extensions know it by this number, which is never used again. */
    val id = ++last

    /** Null while the tab sleeps or shows the start page. */
    var page: Page? = null

    /** What the engine needs to bring a sleeping page back. */
    var state: Bundle? = null

    /** The person's choice for this tab alone. It ends when the tab goes to another site. */
    var engine: Engine? = null
    var desktop = false

    /** Someone may be signing in, which can lead over several sites. The tab stays in full mode until they ask for an address. */
    var signingIn = false

    /** When the page last moved to full mode by itself. */
    var movedAt = Long.MIN_VALUE / 2

    /** Someone tapped a video in fast mode, so it plays in full mode without a second tap. */
    var playsAtOnce = false

    /** Every site this tab has been to. */
    val sites = HashSet<String>()
    var progress = 100
    var failure: Failed? = null
    var notice: Notice? = null

    /** The page looks like an article, so the address bar offers the reader. */
    var readable = false

    /** The last address that HTTPS-only mode changed. */
    var upgrade: Upgrade? = null

    /** The tab whose page opened this one. Going back past the first page returns there. */
    var opener: Tab? = null
    var used = SystemClock.elapsedRealtime()

    /** When the tab was last looked at, by the clock on the wall. */
    var usedAt = System.currentTimeMillis()

    val isStart get() = url.isEmpty()
    val asleep get() = page == null && !isStart

    private companion object {
        var last = 0L
    }

    class Failed(val url: String, val failure: Failure, val detail: String)

    class Upgrade(val from: String, val to: String) {
        val at = SystemClock.elapsedRealtime()

        /** The site sent a page over https. */
        var answered = false
    }

    /** Shown above the address bar after someone changed the engine. */
    enum class Notice { FullOnce, FullAlways, FastOnce, FastAlways }
}

/** The open tabs, and which of them are awake. */
class Tabs(private val store: Store) {
    val all = ArrayList<Tab>()
    lateinit var selected: Tab
        private set

    /** Ordinary tabs closed lately, newest first, each with the place it had. Private tabs are never in here. */
    val closed = ArrayList<Pair<Tab, Int>>()

    val shown get() = all.filter { it.private == selected.private }

    fun restore() {
        val (saved, at) = store.loadTabs()
        fun tab(s: SavedTab) = Tab(false, s.url, s.title).apply { engine = s.engine; usedAt = s.at }
        saved.mapTo(all, ::tab)
        store.loadClosed().mapTo(closed) { tab(it) to Int.MAX_VALUE }
        if (all.isEmpty()) all += Tab(false)
        selected = all.getOrElse(at) { all.last() }
    }

    fun save() {
        val open = all.filter { !it.private }
        val at = open.indexOf(selected).takeIf { it >= 0 } ?: (open.size - 1)
        store.saveTabs(open.map(::saved), at.coerceAtLeast(0))
    }

    private fun saved(tab: Tab) = SavedTab(tab.url, tab.title, tab.engine, tab.usedAt)

    /** Next to its opener, or at the end. */
    fun add(tab: Tab) {
        val at = tab.opener?.let { all.indexOf(it) } ?: -1
        if (at >= 0) all.add(at + 1, tab) else all += tab
    }

    fun select(tab: Tab) {
        if (::selected.isInitialized) touch(selected)
        selected = tab
        touch(tab)
    }

    fun touch(tab: Tab) {
        tab.used = SystemClock.elapsedRealtime()
        tab.usedAt = System.currentTimeMillis()
    }

    /** Takes the tab out and says which one to show instead of it. */
    fun remove(tab: Tab): Tab {
        val at = all.indexOf(tab)
        all.remove(tab)
        all.filter { it.opener === tab }.forEach { it.opener = null }
        if (tab !== selected) return selected
        return tab.opener?.takeIf { it in all }
            ?: all.filterIndexed { i, t -> t.private == tab.private && i >= at }.firstOrNull()
            ?: all.lastOrNull { it.private == tab.private }
            ?: all.lastOrNull()
            ?: Tab(false).also { all += it }
    }

    /** Takes the tab out like [remove], and keeps it for [reopen]. */
    fun close(tab: Tab): Tab {
        if (tab.private || !Address.isWeb(tab.url)) return remove(tab)
        val at = all.indexOf(tab)
        sleep(tab)
        val next = remove(tab)
        tab.opener = null
        tab.failure = null
        tab.notice = null
        tab.usedAt = System.currentTimeMillis()
        closed.add(0, tab to at)
        while (closed.size > CLOSED_LIMIT) closed.removeAt(closed.lastIndex)
        // Where a tab has been takes some memory, so older ones only keep their address.
        closed.drop(CLOSED_WITH_HISTORY).forEach { it.first.state = null }
        saveClosed()
        return next
    }

    /** Puts a closed tab back where it was. It sleeps until someone looks at it. */
    fun reopen(tab: Tab) {
        val entry = closed.find { it.first === tab } ?: return
        closed.remove(entry)
        all.add(entry.second.coerceIn(0, all.size), tab)
        saveClosed()
        save()
    }

    fun forgetClosed() {
        closed.clear()
        saveClosed()
    }

    private fun saveClosed() = store.saveClosed(closed.map { saved(it.first) })

    /** Leaves one empty tab. The pages must be gone already. */
    fun clear() {
        all.clear()
        all += Tab(false)
        select(all[0])
        forgetClosed()
        save()
    }

    /** The tab beside the selected one, or null at the end of the row. */
    fun beside(next: Boolean): Tab? = shown.let { it.getOrNull(it.indexOf(selected) + if (next) 1 else -1) }

    /** Frees the tab's page. Its address, title and history stay. */
    fun sleep(tab: Tab) {
        val page = tab.page ?: return
        tab.state = page.save()
        // The tab may be in full mode only because someone was signing in. It has to wake up there.
        if (page.engine == Engine.Full) tab.engine = Engine.Full
        tab.page = null
        tab.progress = 100
        page.destroy()
    }

    fun sleepOthers() = all.filter { it !== selected && it.page?.playing != true }.forEach(::sleep)

    /** Puts tabs to sleep that weren't used for long, and the oldest past the limit. */
    fun tidy() {
        val s = store.settings
        val background = all.filter { it !== selected && it.page != null && it.page?.playing != true }.sortedBy { it.used }
        val before = SystemClock.elapsedRealtime() - s.sleepAfterMinutes * 60_000L
        background.filterIndexed { i, tab ->
            background.size - i > s.awakeTabs - 1 || s.sleepAfterMinutes > 0 && tab.used < before
        }.forEach(::sleep)
    }

    private companion object {
        const val CLOSED_LIMIT = 25
        const val CLOSED_WITH_HISTORY = 5
    }
}
