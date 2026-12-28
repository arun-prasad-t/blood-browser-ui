package com.bloodkite.browser

import android.os.Bundle
import android.os.SystemClock
import com.bloodkite.browser.core.Engine
import com.bloodkite.browser.core.SavedTab
import com.bloodkite.browser.core.Store
import com.bloodkite.browser.page.Failure
import com.bloodkite.browser.page.Page

class Tab(val private: Boolean, var url: String = "", var title: String = "") {
    /** Null while the tab sleeps or shows the start page. */
    var page: Page? = null

    /** What the engine needs to bring a sleeping page back. */
    var state: Bundle? = null

    /** The person's choice for this tab alone. It ends when the tab goes to another site. */
    var engine: Engine? = null
    var desktop = false
    var progress = 100
    var failure: Failed? = null
    var notice: Notice? = null

    /** The tab whose page opened this one. Going back past the first page returns there. */
    var opener: Tab? = null
    var used = SystemClock.elapsedRealtime()

    /** When the tab was last looked at, by the clock on the wall. */
    var usedAt = System.currentTimeMillis()

    val isStart get() = url.isEmpty()
    val asleep get() = page == null && !isStart

    class Failed(val url: String, val failure: Failure, val detail: String)

    /** Shown above the address bar after a tab changed engines. */
    enum class Notice { FullOnce, FullAlways, FullForPassword, FullAfterCrash, FastOnce, FastAlways, MediaInFast }
}

/** The open tabs, and which of them are awake. */
class Tabs(private val store: Store) {
    val all = ArrayList<Tab>()
    lateinit var selected: Tab
        private set

    val shown get() = all.filter { it.private == selected.private }

    fun restore() {
        val (saved, at) = store.loadTabs()
        saved.mapTo(all) { s -> Tab(false, s.url, s.title).apply { engine = s.engine; usedAt = s.at } }
        if (all.isEmpty()) all += Tab(false)
        selected = all.getOrElse(at) { all.last() }
    }

    fun save() {
        val open = all.filter { !it.private }
        val at = open.indexOf(selected).takeIf { it >= 0 } ?: (open.size - 1)
        store.saveTabs(open.map { SavedTab(it.url, it.title, it.engine, it.usedAt) }, at.coerceAtLeast(0))
    }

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

    /** Frees the tab's page. Its address, title and history stay. */
    fun sleep(tab: Tab) {
        val page = tab.page ?: return
        tab.state = page.save()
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
}
