package com.bloodkite.browser.blood

import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.system.Os
import android.system.OsConstants
import android.util.Log
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.OutputStream
import java.util.concurrent.Executors

/**
 * The Blood engine: a program inside the APK that this starts and drives over the DevTools protocol, through its
 * standard input and output. No port is opened. Everything here is called on the main thread, and answers and
 * events come back on it.
 */
class Blood(private val context: Context) {
    fun interface Listener {
        fun onEvent(method: String, params: JSONObject)
    }

    private class Run(val process: Process, val out: OutputStream, val proxy: Proxy)

    private val main = Handler(Looper.getMainLooper())
    private val writer = Executors.newSingleThreadExecutor { Thread(it, "blood-out").apply { isDaemon = true } }
    private val answers = HashMap<Int, (JSONObject?, String?) -> Unit>()
    private val sessions = HashMap<String, Listener>()
    private val program = File(context.applicationInfo.nativeLibraryDir, "libblood.so")
    private val profiles = File(context.filesDir, "blood")
    private var run: Run? = null
    private var lastId = 0

    /** Popups and downloads, which belong to the browser and not to one page's session. */
    var onBrowserEvent: Listener = Listener { _, _ -> }

    /** The whole engine is gone, because the app asked for it or by itself. Every fast page has to be opened again. */
    var onExit: (asked: Boolean) -> Unit = {}

    /**
     * The engine is built for 64-bit Arm only. Other phones do without, and so do x86 emulators and Chromebooks that
     * translate Arm code: they get epoll_ctl wrong, so the engine never hears from the app.
     */
    val supported: Boolean by lazy { program.exists() && Build.SUPPORTED_ABIS.first() == "arm64-v8a" }

    val running get() = run != null

    private fun start(): Run? {
        run?.let { return it }
        if (!supported) return null
        val proxy = Proxy()
        // ProcessBuilder can't pass descriptors 3 and 4, which --remote-debugging-pipe uses, so the shell moves them.
        val script = "exec \"\$0\" \"\$@\" 3<&0 4>&1 >/dev/null </dev/null"
        val process = try {
            ProcessBuilder("/system/bin/sh", "-c", script, program.path, "--remote-debugging-pipe", "--no-startup-window",
                "--process-per-page", "--proxy-server=${proxy.url}", "--user-data-dir=${profile().path}")
                .directory(context.filesDir).apply {
                    environment()["HOME"] = context.filesDir.path
                    environment()["XDG_CACHE_HOME"] = context.cacheDir.path
                    environment()["TMPDIR"] = context.cacheDir.path
                    environment()["FONTCONFIG_FILE"] = fontConfig().path
                }.start()
        } catch (e: Exception) {
            Log.e(TAG, "The engine did not start", e)
            proxy.close()
            return null
        }
        val started = Run(process, process.outputStream, proxy)
        run = started
        Thread({ read(started) }, "blood-in").apply { isDaemon = true }.start()
        Thread({ runCatching { process.errorStream.bufferedReader().forEachLine { Log.w(TAG, it) } } }, "blood-err").apply { isDaemon = true }.start()
        send("Target.setDiscoverTargets", JSONObject().put("discover", true))
        send("Browser.setDownloadBehavior", JSONObject().put("behavior", "deny").put("eventsEnabled", true))
        return started
    }

    /**
     * Android's own fonts for every script, and before them the ones the engine looks for when a page asks for Arial,
     * Courier or no font in particular. Without those it would take whichever font comes first.
     */
    private fun fontConfig(): File {
        val fonts = File(context.filesDir, "fonts").apply { mkdirs() }
        for (name in context.assets.list("fonts").orEmpty()) {
            val copy = File(fonts, name)
            if (!copy.exists()) {
                val part = File(fonts, "$name.part")
                context.assets.open("fonts/$name").use { from -> part.outputStream().use(from::copyTo) }
                part.renameTo(copy)
            }
        }
        return File(context.filesDir, "fonts.conf").apply {
            writeText("<?xml version=\"1.0\"?><fontconfig><dir>$fonts</dir><dir>/system/fonts</dir><dir>/product/fonts</dir></fontconfig>")
        }
    }

    /** Where the engine keeps the cookies and storage of ordinary tabs. Each time they are forgotten a new folder begins. */
    private fun profile(): File {
        val all = profiles.listFiles().orEmpty().sortedBy { it.name }
        all.dropLast(1).forEach { it.deleteRecursively() }
        return all.lastOrNull() ?: newProfile()
    }

    private fun newProfile() = File(profiles, "${System.currentTimeMillis()}").apply { mkdirs() }

    /** Messages are JSON, each ended by a zero byte. */
    private fun read(from: Run) {
        val input = BufferedInputStream(from.process.inputStream, 1 shl 16)
        val message = ByteArrayOutputStream(1 shl 16)
        val buffer = ByteArray(1 shl 16)
        runCatching {
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                var start = 0
                for (i in 0 until n) if (buffer[i] == 0.toByte()) {
                    message.write(buffer, start, i - start)
                    val json = JSONObject(message.toString("UTF-8"))
                    message.reset()
                    start = i + 1
                    main.post { receive(json) }
                }
                message.write(buffer, start, n - start)
            }
        }.onFailure { Log.w(TAG, "The engine's output ended", it) }
        val code = runCatching { from.process.destroy(); from.process.waitFor() }.getOrNull()
        main.post { if (run === from) ended(code, false) }
    }

    private fun ended(code: Int?, asked: Boolean) {
        if (!asked) Log.w(TAG, "The engine stopped with $code")
        run?.proxy?.close()
        run = null
        sessions.clear()
        val waiting = answers.values.toList()
        answers.clear()
        waiting.forEach { it(null, "The engine stopped") }
        onExit(asked)
    }

    private fun receive(json: JSONObject) {
        if (json.has("id")) {
            val error = json.optJSONObject("error")?.optString("message")
            if (error != null) Log.w(TAG, "Refused: $error")
            answers.remove(json.getInt("id"))?.invoke(json.optJSONObject("result"), error)
            return
        }
        val method = json.optString("method")
        val params = json.optJSONObject("params") ?: JSONObject()
        val session = json.optString("sessionId")
        if (session.isEmpty()) onBrowserEvent.onEvent(method, params) else sessions[session]?.onEvent(method, params)
    }

    fun send(method: String, params: JSONObject = JSONObject(), session: String? = null, answer: (JSONObject?, String?) -> Unit = { _, _ -> }) {
        val to = run ?: return answer(null, "The engine isn't running")
        val id = ++lastId
        answers[id] = answer
        val message = JSONObject().put("id", id).put("method", method).put("params", params)
        if (session != null) message.put("sessionId", session)
        val bytes = message.toString().toByteArray() + 0
        writer.execute { runCatching { to.out.write(bytes); to.out.flush() } }
    }

    class Target(val id: String, val session: String, val context: String?)

    /** Opens an empty page. Pages with the same [context] share cookies; null is the ordinary context. */
    fun open(context: String?, listener: Listener, done: (Target?) -> Unit) {
        if (start() == null) return done(null)
        val params = JSONObject().put("url", "about:blank")
        if (context != null) params.put("browserContextId", context)
        send("Target.createTarget", params) { created, _ ->
            val id = created?.optString("targetId") ?: return@send done(null)
            send("Target.attachToTarget", JSONObject().put("targetId", id).put("flatten", true)) { attached, _ ->
                val session = attached?.optString("sessionId") ?: return@send done(null)
                sessions[session] = listener
                done(Target(id, session, context))
            }
        }
    }

    fun close(target: Target) {
        sessions.remove(target.session)
        send("Target.closeTarget", JSONObject().put("targetId", target.id))
    }

    /** A set of cookies of its own, in memory only. */
    fun newContext(done: (String?) -> Unit) {
        if (start() == null) return done(null)
        send("Target.createBrowserContext") { made, _ -> done(made?.optString("browserContextId")) }
    }

    fun dropContext(id: String) = send("Target.disposeBrowserContext", JSONObject().put("browserContextId", id))

    /** Memory of every engine process in bytes, shared pages counted once. Slow: call off the main thread. */
    fun memory(): Long {
        val parents = HashMap<Int, Int>()
        for (entry in File("/proc").list().orEmpty()) {
            val pid = entry.toIntOrNull() ?: continue
            val stat = runCatching { File("/proc/$pid/stat").readText() }.getOrNull() ?: continue
            parents[pid] = stat.substringAfterLast(") ").split(' ').getOrNull(1)?.toIntOrNull() ?: continue
        }
        val front = parents.entries.filter { it.value == Os.getpid() }.map { it.key }.toSet()
        return parents.keys.filter { it in front || parents[it] in front }.sumOf(::proportional)
    }

    private fun proportional(pid: Int): Long =
        runCatching {
            File("/proc/$pid/smaps_rollup").useLines { lines -> lines.first { it.startsWith("Pss:") } }
                .filter(Char::isDigit).toLong() * 1024
        }.recoverCatching {
            File("/proc/$pid/statm").readText().split(' ')[1].toLong() * Os.sysconf(OsConstants._SC_PAGESIZE)
        }.getOrDefault(0)

    /** Ends the engine and drops its cookies and storage. As it ends it may still write to the old folder, which goes for good at the next start. */
    fun forget() {
        val old = profiles.listFiles().orEmpty()
        newProfile()
        stop()
        old.forEach { it.deleteRecursively() }
    }

    /** Pages opened from now on get a new engine, even while the old one is still ending. */
    fun stop() {
        run?.process?.destroy() ?: return
        ended(null, true)
    }

    private companion object {
        const val TAG = "Blood"
    }
}
