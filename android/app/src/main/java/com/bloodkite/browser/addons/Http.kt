package com.bloodkite.browser.addons

import android.util.Base64
import android.webkit.WebResourceResponse
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

/** Requests that extensions make through the app, since a page of theirs may not read other sites. */
internal object Http {
    private const val LIMIT = 64_000_000
    private val own = setOf("accept-encoding", "host", "content-length")
    private val dropped = setOf("content-encoding", "content-length", "transfer-encoding", "set-cookie")

    /** The answer from [url] for a page that asked for something else, or null if it isn't one that a page can get this way. */
    fun open(url: String, headers: Map<String, String>, cookies: String?): WebResourceResponse? {
        val connection = URL(url).openConnection() as? HttpURLConnection ?: return null
        connection.connectTimeout = 20_000
        connection.readTimeout = 60_000
        for ((name, value) in headers) if (name.lowercase() !in own) connection.setRequestProperty(name, value)
        cookies?.let { connection.setRequestProperty("Cookie", it) }
        val status = connection.responseCode
        if (status !in 200..299 && status < 400) return null
        val type = connection.contentType.orEmpty()
        val out = connection.headerFields.filterKeys { it != null && it.lowercase() !in dropped }.mapValues { it.value.joinToString(", ") }
        val body = (if (status >= 400) connection.errorStream else connection.inputStream) ?: ByteArrayInputStream(ByteArray(0))
        return WebResourceResponse(type.substringBefore(';').trim().ifEmpty { "application/octet-stream" }, Regex("charset=([\\w-]+)").find(type)?.groupValues?.get(1),
            status, connection.responseMessage?.ifEmpty { null } ?: "OK", out, body)
    }

    /** What Mozilla's collection has at [url]. Off the main thread. */
    fun get(url: String, limit: Int): ByteArray {
        val connection = URL(url).openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = 20_000
            connection.readTimeout = 60_000
            val status = connection.responseCode
            if (status == 429) throw IOException("Mozilla’s collection is busy. Try again in a minute.")
            if (status != 200) throw IOException("Mozilla’s collection answered with error $status.")
            return connection.inputStream.use { read(it, limit) }
        } finally {
            connection.disconnect()
        }
    }

    private fun read(input: InputStream, limit: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(16384)
        while (true) {
            val n = input.read(buffer)
            if (n < 0) return out.toByteArray()
            out.write(buffer, 0, n)
            if (out.size() > limit) throw IOException("The answer is too long")
        }
    }

    /** Off the main thread. [ask] is the action `fetch`. */
    fun load(ask: JSONObject): JSONObject {
        val connection = URL(ask.getString("url")).openConnection() as? HttpURLConnection ?: throw IOException("Only web addresses can be fetched")
        try {
            connection.connectTimeout = 20_000
            connection.readTimeout = 60_000
            connection.useCaches = false
            connection.requestMethod = ask.getString("method")
            for (i in 0 until ask.getJSONArray("headers").length()) {
                val (name, value) = ask.getJSONArray("headers").getJSONArray(i).strings()
                if (name.lowercase() !in own) connection.addRequestProperty(name, value)
            }
            ask.text("body")?.let {
                connection.doOutput = true
                connection.outputStream.use { out -> out.write(Base64.decode(it, Base64.DEFAULT)) }
            }
            val status = connection.responseCode
            val body = (if (status >= 400) connection.errorStream else connection.inputStream)?.use { read(it, LIMIT) } ?: ByteArray(0)
            val headers = JSONArray()
            for ((name, values) in connection.headerFields) {
                if (name != null && name.lowercase() !in dropped) values.forEach { headers.put(JSONArray(listOf(name.lowercase(), it))) }
            }
            return JSONObject().put("status", status).put("statusText", connection.responseMessage.orEmpty()).put("url", connection.url.toString())
                .put("headers", headers).put("body", Base64.encodeToString(body, Base64.NO_WRAP))
        } finally {
            connection.disconnect()
        }
    }
}
