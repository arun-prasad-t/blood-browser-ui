package com.bloodkite.browser.blood

import java.io.Closeable
import java.io.InputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.UnknownHostException
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.Executors

/**
 * The only way out for the Blood engine. Android has no `/etc/resolv.conf`, so the engine can't look up names
 * itself; this looks them up the way every other app does, VPN and private DNS included, and drops connections
 * to blocked hosts. HTTPS stays encrypted end to end: only the host name is visible here.
 *
 * It listens on the loopback address, which other apps can reach too, so each run has its own password.
 */
class FilterProxy(private val blocks: (String) -> Boolean) : Closeable {
    private val server = ServerSocket(0, 64, InetAddress.getByName("127.0.0.1"))
    private val password = ByteArray(24).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }
    private val expected = "Basic " + Base64.getEncoder().encodeToString("app:$password".toByteArray())
    private val pool = Executors.newCachedThreadPool { Thread(it, "proxy").apply { isDaemon = true } }

    val url = "http://app:$password@127.0.0.1:${server.localPort}"

    init {
        pool.execute {
            while (!server.isClosed) {
                val client = runCatching { server.accept() }.getOrNull() ?: continue
                pool.execute { client.use { runCatching { serve(it) } } }
            }
        }
    }

    override fun close() {
        server.close()
        pool.shutdown()
    }

    private fun serve(client: Socket) {
        client.soTimeout = HEAD_TIMEOUT
        client.tcpNoDelay = true
        val input = client.getInputStream()
        val head = readHead(input) ?: return
        val lines = head.split("\r\n")
        val (method, target) = lines[0].split(' ').also { if (it.size != 3) return }
        val headers = lines.drop(1).filter { ':' in it }
        fun value(name: String) = headers.find { it.substringBefore(':').equals(name, true) }?.substringAfter(':')?.trim()
        if (value("Proxy-Authorization") != expected) return client.reply("407 Proxy Authentication Required", "Proxy-Authenticate: Basic realm=\"app\"\r\n")

        val tunnel = method == "CONNECT"
        if (!tunnel && !target.startsWith("http://", true)) return client.reply("400 Bad Request")
        val authority = if (tunnel) target else target.substring(7).split('/', '?', limit = 2)[0].substringAfterLast('@')
        val port = authority.substringAfterLast(']').substringAfter(':', "80").toIntOrNull() ?: return client.reply("400 Bad Request")
        val host = if (authority.startsWith("[")) authority.substringBefore(']') + "]" else authority.substringBefore(':')
        if (host.isEmpty()) return client.reply("400 Bad Request")
        if (blocks(host)) return client.reply("403 Blocked")

        val upstream = try {
            connect(host, port)
        } catch (_: UnknownHostException) {
            return client.reply("502 Name Not Found")
        } catch (_: Exception) {
            return client.reply("504 No Connection")
        }
        upstream.use {
            client.soTimeout = 0
            if (tunnel) {
                client.getOutputStream().write("HTTP/1.1 200 OK\r\n\r\n".toByteArray())
            } else {
                // One request per connection: `Connection: close` makes the end of the answer unambiguous.
                val rest = target.substring(7).let { it.substring(it.indexOfAny(charArrayOf('/', '?')).takeIf { i -> i >= 0 } ?: it.length) }
                val path = if (rest.startsWith("/")) rest else "/$rest"
                val kept = headers.filterNot { h -> h.substringBefore(':').lowercase() in hopByHop }
                upstream.getOutputStream().write(
                    "$method $path HTTP/1.1\r\n${kept.joinToString("") { h -> "$h\r\n" }}Connection: close\r\n\r\n".toByteArray(Charsets.ISO_8859_1))
            }
            val up = pool.submit {
                runCatching { input.copyTo(upstream.getOutputStream(), 16384) }
                runCatching { upstream.shutdownOutput() }
            }
            runCatching { upstream.getInputStream().copyTo(client.getOutputStream(), 16384) }
            runCatching { client.shutdownOutput(); client.close() }
            up.cancel(true)
        }
    }

    /** Tries each address in turn, so a broken IPv6 route doesn't break the site. */
    private fun connect(host: String, port: Int): Socket {
        var failure: Exception? = null
        for (address in InetAddress.getAllByName(host.trim('[', ']')).take(4)) {
            val socket = Socket()
            try {
                socket.tcpNoDelay = true
                socket.connect(InetSocketAddress(address, port), CONNECT_TIMEOUT)
                return socket
            } catch (e: Exception) {
                socket.close()
                failure = e
            }
        }
        throw failure ?: UnknownHostException(host)
    }

    private fun readHead(input: InputStream): String? {
        val out = StringBuilder()
        while (out.length < 65536) {
            val b = input.read()
            if (b < 0) return null
            out.append(b.toChar())
            if (b == '\n'.code && out.endsWith("\r\n\r\n")) return out.substring(0, out.length - 4)
        }
        return null
    }

    private fun Socket.reply(status: String, extra: String = "") {
        getOutputStream().write("HTTP/1.1 $status\r\n${extra}Content-Length: 0\r\nConnection: close\r\n\r\n".toByteArray())
    }

    private companion object {
        const val HEAD_TIMEOUT = 15_000
        const val CONNECT_TIMEOUT = 8_000
        val hopByHop = setOf("connection", "proxy-connection", "proxy-authorization", "keep-alive", "upgrade")
    }
}
