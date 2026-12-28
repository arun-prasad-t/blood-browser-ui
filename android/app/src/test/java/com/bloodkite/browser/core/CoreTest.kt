package com.bloodkite.browser.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class CoreTest {
    @get:Rule val folder = TemporaryFolder()

    private fun open(text: String) = Address.resolve(text, SearchEngine.DuckDuckGo)!!

    // The address cases are the ones in crates/core/src/address.rs, so that both apps behave alike.

    @Test fun addressesOpen() {
        assertEquals("https://example.com/", open("example.com"))
        assertEquals("https://example.com/a?b=c", open(" example.com/a?b=c "))
        assertEquals("http://example.com/", open("http://example.com"))
        assertEquals("http://localhost:8080/x", open("localhost:8080/x"))
        assertEquals("http://192.168.1.1/", open("192.168.1.1"))
        assertEquals("http://[::1]:3000/", open("[::1]:3000"))
        assertEquals("https://example.com:8443/", open("example.com:8443"))
    }

    @Test fun everythingElseIsSearched() {
        for (text in listOf("rust", "what is 3.5", "3.5", "42", "a@b.com", "node.js tutorial", "foo:bar", "e.g",
            "javascript:alert(1)", "JavaScript:alert(1)", "data:text/html,x", "vbscript:x", "file:///etc/hosts")) {
            assertTrue("$text -> ${open(text)}", open(text).startsWith("https://duckduckgo.com/?q="))
        }
        assertNull(Address.resolve("  ", SearchEngine.Google))
        assertEquals("https://www.google.com/search?q=a%26b+c", SearchEngine.Google.searchUrl("a&b c"))
    }

    @Test fun hosts() {
        assertEquals("example.com", Address.site("https://www.example.com/x"))
        assertNull(Address.site("about:blank"))
        assertEquals("evil.test", Address.host("https://bank.example@evil.test/"))
        assertEquals("localhost:81", Address.display("http://localhost:81/"))
        assertEquals("harbouralmanac.example", Address.nearMiss("harbouralmanc.example", listOf("other.example", "harbouralmanac.example")))
        assertNull(Address.nearMiss("harbour.example", listOf("bakery.example")))
    }

    @Test fun engineChoiceIsRememberedPerSite() {
        val store = Store(folder.root)
        assertEquals(Engine.Fast, store.engineFor("https://example.com/"))
        store.rememberEngine("https://www.example.com/a", Engine.Full)
        assertEquals(Engine.Full, store.engineFor("http://example.com/b"))
        store.rememberEngine("https://video.example/", Engine.Full)
        store.flush()
        val again = Store(folder.root)
        assertEquals(Engine.Full, again.engineFor("https://video.example/x"))
        assertEquals(Engine.Fast, again.engineFor("https://unknown.example/"))
        assertEquals(Engine.Full, again.engineFor("about:blank"))
        again.forgetEngine("video.example")
        assertEquals(Engine.Fast, again.engineFor("https://video.example/x"))
    }

    @Test fun settingsFromBeforeBloodWasTheDefaultGetTheNewOne() {
        folder.root.resolve("settings.json").writeText("""{"defaultEngine":"Full","keepHistory":false}""")
        val store = Store(folder.root)
        assertEquals(Engine.Fast, store.settings.defaultEngine)
        assertEquals(false, store.settings.keepHistory)
        store.settings = store.settings.copy(defaultEngine = Engine.Full)
        store.flush()
        assertEquals(Engine.Full, Store(folder.root).settings.defaultEngine)
    }

    @Test fun sitesThatFastPagesHadToLeaveAreLearned() {
        var time = 1L
        val bank = "https://bank.example/login"
        val film = "https://film.example/"
        val first = Store(folder.root) { time }
        assertEquals(Engine.Full, first.engineFor("https://film.example/clip.MP4?from=mail#t=5"))
        assertEquals(Engine.Fast, first.engineFor("https://film.example/clip.mp4/about"))
        assertEquals(Engine.Fast, first.engineFor("https://film.example/?file=clip.mp4"))
        first.learn(bank, SwitchReason.Password)
        first.learn(film, SwitchReason.Media)
        repeat(3) { first.learn("https://down.example/", SwitchReason.Failed) }
        assertEquals(Engine.Full, first.engineFor("https://bank.example/"))
        assertEquals(Engine.Fast, first.engineFor(film))
        first.learn(film, SwitchReason.Media)
        first.flush()

        val store = Store(folder.root) { time }
        assertEquals(mapOf("bank.example" to SwitchReason.Password, "film.example" to SwitchReason.Media), store.learned())
        assertTrue(store.asksPassword(bank) && !store.asksPassword(film) && !store.asksPassword("about:blank"))
        // A month later only the site with the password is still known.
        time += 31L * 24 * 60 * 60 * 1000
        assertEquals(Engine.Fast, store.engineFor(film))
        assertEquals(Engine.Full, store.engineFor(bank))
        // The person's word counts more.
        store.rememberEngine(bank, Engine.Fast)
        assertEquals(Engine.Fast, store.engineFor(bank))
    }

    @Test fun historyBookmarksAndTabsSurviveARestart() {
        var time = 1L
        val store = Store(folder.root) { time++ }
        store.visit("https://a.example/", "")
        store.visit("https://b.example/", "B")
        store.visit("https://a.example/", "A")
        store.visit("about:blank", "no")
        assertTrue(store.toggleBookmark("https://c.example/", ""))
        store.saveTabs(listOf(SavedTab("https://a.example/", "A", Engine.Fast, 5), SavedTab("", "", null, 6)), 1)
        store.flush()
        val again = Store(folder.root)
        assertEquals(listOf("https://a.example/", "https://b.example/"), again.history().map { it.url })
        assertEquals(2, again.history()[0].count)
        assertEquals("c.example", again.bookmarks.single().title)
        assertEquals(1, again.loadTabs().second)
        assertEquals(listOf(Engine.Fast, null), again.loadTabs().first.map { it.engine })
        assertFalse(again.toggleBookmark("https://c.example/", ""))
    }

    @Test fun historyCanBeTurnedOff() {
        val store = Store(folder.root)
        store.settings = store.settings.copy(keepHistory = false)
        store.visit("https://a.example/", "A")
        assertTrue(store.history().isEmpty())
    }

    @Test fun damagedFilesDoNotStopTheApp() {
        folder.newFile("history.json").writeText("[{\"url\":1")
        folder.newFile("settings.json").writeText("{\"theme\":\"Purple\",\"awakeTabs\":7}")
        val store = Store(folder.root)
        assertEquals(Theme.System to 7, store.settings.theme to store.settings.awakeTabs)
        assertTrue(store.history().isEmpty())
    }

    @Test fun suggestionsPutMatchingSitesFirst() {
        val store = Store(folder.root)
        store.visit("https://news.example/about-tide", "About tide")
        store.visit("https://tides.example/", "Times")
        store.toggleBookmark("https://kitchen.example/", "Tidying")
        assertEquals(listOf("https://tides.example/", "https://kitchen.example/", "https://news.example/about-tide"),
            store.suggest("tid", 5).map { it.url })
        assertTrue(store.suggest(" ", 5).isEmpty())
    }

    @Test fun httpsReplacesHttpForPublicSites() {
        assertEquals("https://example.com/a?b=http://c", Https.upgrade("http://example.com/a?b=http://c"))
        assertEquals("https://example.com/", Https.upgrade("http://example.com:80/"))
        assertEquals("https://example.com:8080/", Https.upgrade("http://example.com:8080/"))
        assertEquals("https://example.com", Https.upgrade("HTTP://example.com"))
        for (url in listOf("https://example.com/", "http://localhost:3000/", "http://192.168.1.1/", "http://[::1]/", "http://printer.local/", "about:blank", "")) {
            assertNull(url, Https.upgrade(url))
        }
    }

    @Test fun newSettingsAndClosedTabsSurviveARestart() {
        val store = Store(folder.root)
        store.settings = store.settings.copy(httpsOnly = true, clearOnQuit = true, readerPercent = 140)
        val closed = listOf(SavedTab("https://a.example/", "A", Engine.Fast, 5), SavedTab("https://b.example/", "B", null, 4))
        store.saveClosed(closed)
        store.flush()
        val again = Store(folder.root)
        assertEquals(store.settings, again.settings)
        assertEquals(closed, again.loadClosed())
        again.settings = again.settings.copy(keepHistory = false)
        again.saveClosed(closed)
        again.flush()
        assertTrue(Store(folder.root).loadClosed().isEmpty())
    }
}
