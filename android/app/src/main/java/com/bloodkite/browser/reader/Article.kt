package com.bloodkite.browser.reader

import org.json.JSONObject

/** The text of a page without everything around it, as `extract.js` found it. */
class Article(
    val url: String, val title: String, val byline: String, val site: String, val lang: String, val dir: String,
    val minutes: Int, val html: String, passages: List<String>,
) {
    /** What is read aloud, one after the other. */
    val passages = (listOf(title) + passages).filter { it.isNotBlank() }.flatMap { split(it, PASSAGE_LIMIT) }

    companion object {
        /** Voices refuse more than 4000 characters at once. Shorter also makes going back and forward useful. */
        const val PASSAGE_LIMIT = 1200

        /** Decides whether the address bar offers the reader: enough text in long paragraphs. Start pages rarely are articles. */
        const val LOOKS_READABLE = """(()=>{if(location.pathname==='/')return'';let n=0;
            for(const p of document.querySelectorAll('p')){const l=p.textContent.trim().length;
            if(l>140&&p.getClientRects().length&&(n+=l)>1200)return'yes'}return''})()"""

        fun parse(json: String?): Article? {
            if (json.isNullOrEmpty()) return null
            val o = runCatching { JSONObject(json) }.getOrNull() ?: return null
            val passages = o.optJSONArray("passages")
            return Article(o.optString("url"), o.optString("title"), o.optString("byline"), o.optString("site"), o.optString("lang"),
                o.optString("dir"), maxOf(1, (o.optInt("length") + 550) / 1100), o.optString("html"),
                List(passages?.length() ?: 0) { passages!!.getString(it) })
        }

        /** Cuts [text] into pieces of at most [limit], after a sentence if one ends in time, else between words. */
        fun split(text: String, limit: Int): List<String> {
            val out = ArrayList<String>()
            var rest = text.trim()
            while (rest.length > limit) {
                val head = rest.substring(0, limit)
                val sentence = head.indexOfLast { it in "。！？" }.let { if (it < 0) 0 else it + 1 }
                    .coerceAtLeast(maxOf(head.lastIndexOf(". "), head.lastIndexOf("? "), head.lastIndexOf("! ")) + 1)
                val at = when {
                    sentence > limit / 3 -> sentence
                    head.lastIndexOf(' ') > 0 -> head.lastIndexOf(' ')
                    // Not between the two halves of one character.
                    head.last().isHighSurrogate() -> limit - 1
                    else -> limit
                }
                out += rest.substring(0, at).trim()
                rest = rest.substring(at).trim()
            }
            if (rest.isNotEmpty()) out += rest
            return out
        }
    }
}
