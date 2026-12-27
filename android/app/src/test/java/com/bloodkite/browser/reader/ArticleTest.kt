package com.bloodkite.browser.reader

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ArticleTest {
    @Test fun longPassagesAreCutAfterSentences() {
        assertEquals(listOf("One two three.", "Four five six."), Article.split("One two three. Four five six.", 20))
        assertEquals(listOf("aaaa bbbb", "cccc"), Article.split("aaaa bbbb cccc", 11))
        assertEquals(listOf("一二三。", "四五六"), Article.split("一二三。四五六", 5))
        assertEquals(listOf("short"), Article.split(" short ", 10))
        assertTrue(Article.split("  ", 10).isEmpty())
    }

    @Test fun nothingIsLostWithoutSpaces() {
        val text = "x" + "\uD83E\uDE81".repeat(10)
        val parts = Article.split(text, 4)
        assertEquals(text, parts.joinToString(""))
        assertTrue(parts.none { it.first().isLowSurrogate() })
    }

    @Test fun articlesAreRead() {
        val article = Article.parse("""{"url":"https://a.example/x","title":"T","length":2200,"html":"<p>Hi</p>","passages":["Hi"]}""")!!
        assertEquals(listOf("T", "Hi"), article.passages)
        assertEquals(2, article.minutes)
        assertNull(Article.parse(""))
        assertNull(Article.parse(null))
        assertNull(Article.parse("oops"))
    }
}
