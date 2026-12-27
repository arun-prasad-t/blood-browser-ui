package com.bloodkite.browser.blood

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URI
import java.util.Base64
import kotlin.concurrent.thread

class FilterProxyTest {
    private val proxy = FilterProxy { it == "ads.example" }
    private val address = URI(proxy.url)
    private val auth = "Proxy-Authorization: Basic ${Base64.getEncoder().encodeToString(address.userInfo.toByteArray())}\r\n"

    /** Answers one connection with "ok" after its request head, and keeps the head. */
    private val seen = StringBuilder()
    private val origin = ServerSocket(0, 5, InetAddress.getByName("127.0.0.1")).also { server ->
        thread(isDaemon = true) {
            runCatching { server.accept() }.getOrNull()?.use { s ->
                while (!seen.endsWith("\r\n\r\n")) seen.append(s.getInputStream().read().toChar())
                s.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".toByteArray())
            }
        }
    }

    @After fun close() {
        proxy.close()
        origin.close()
    }

    private fun ask(request: String): String = Socket(address.host, address.port).use {
        it.soTimeout = 5000
        it.getOutputStream().write(request.toByteArray())
        String(it.getInputStream().readBytes())
    }

    @Test fun refusesAppsWithoutThePassword() {
        assertTrue(ask("GET http://127.0.0.1:${origin.localPort}/ HTTP/1.1\r\n\r\n").startsWith("HTTP/1.1 407"))
    }

    @Test fun blocksHosts() {
        assertTrue(ask("CONNECT ads.example:443 HTTP/1.1\r\n$auth\r\n").startsWith("HTTP/1.1 403"))
        assertTrue(ask("GET http://ads.example/x HTTP/1.1\r\n$auth\r\n").startsWith("HTTP/1.1 403"))
    }

    @Test fun forwardsPlainRequestsWithoutThePassword() {
        val answer = ask("GET http://127.0.0.1:${origin.localPort}/a?b=http://c HTTP/1.1\r\nHost: x\r\n$auth\r\n")
        assertTrue(answer, answer.endsWith("ok"))
        assertEquals("GET /a?b=http://c HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n", seen.toString())
    }

    @Test fun tunnels() {
        val answer = ask("CONNECT 127.0.0.1:${origin.localPort} HTTP/1.1\r\n$auth\r\nhello\r\n\r\n")
        assertTrue(answer, answer.startsWith("HTTP/1.1 200 OK\r\n\r\nHTTP/1.1 200 OK") && answer.endsWith("ok"))
        assertEquals("hello\r\n\r\n", seen.toString())
    }
}
