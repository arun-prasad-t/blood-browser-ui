package com.bloodkite.browser.reader

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import java.util.Locale

/** Reads passages aloud with the phone's own voice. Nothing starts before the first [play]. */
class Speaker(context: Context, private val passages: List<String>, private val lang: String, private val on: Listener) {
    interface Listener {
        fun onSpeaker()
        fun onSpeakerFailed(why: String)
    }

    private val context = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val audio = context.getSystemService(AudioManager::class.java)
    private val sound = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(sound).setWillPauseWhenDucked(true)
        .setOnAudioFocusChangeListener({ if (it < 0) pause() }, main).build()
    private var voice: TextToSpeech? = null
    private var ready = false

    /** Names what is being said, so that news about something stopped earlier is not mistaken for it. */
    private var turn = 0

    var at = 0
        private set
    var speaking = false
        private set
    var rate = 1f
        set(value) {
            field = value
            if (speaking) say()
        }

    val passage get() = passages[at]
    val hasNext get() = at < passages.lastIndex

    fun play() {
        if (speaking) return
        speaking = true
        if (voice == null) start() else say()
        on.onSpeaker()
    }

    fun pause() {
        if (!speaking) return
        speaking = false
        turn++
        voice?.stop()
        audio.abandonAudioFocusRequest(focus)
        on.onSpeaker()
    }

    fun move(by: Int) {
        at = (at + by).coerceIn(passages.indices)
        if (speaking) say()
        on.onSpeaker()
    }

    fun close() {
        speaking = false
        turn++
        audio.abandonAudioFocusRequest(focus)
        voice?.shutdown()
        voice = null
        ready = false
    }

    private fun start() {
        lateinit var made: TextToSpeech
        made = TextToSpeech(context) { status ->
            // Can come before the constructor returns.
            main.post {
                when {
                    voice !== made -> Unit
                    status != TextToSpeech.SUCCESS -> fail("This phone has no voice to read with. Install one, such as Speech Services by Google.")
                    !speaks(made) -> fail("This phone has no voice for ${Locale.forLanguageTag(lang).displayLanguage}. You can add one in the phone’s text-to-speech settings.")
                    else -> {
                        made.setAudioAttributes(sound)
                        made.setOnUtteranceProgressListener(Progress())
                        ready = true
                        if (speaking) say()
                    }
                }
            }
        }
        voice = made
    }

    private fun speaks(voice: TextToSpeech) = Locale.forLanguageTag(lang).language.isEmpty() ||
        voice.setLanguage(Locale.forLanguageTag(lang)) >= TextToSpeech.LANG_AVAILABLE

    private fun fail(why: String) {
        close()
        on.onSpeaker()
        on.onSpeakerFailed(why)
    }

    private fun say() {
        val voice = voice?.takeIf { ready } ?: return
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return pause()
        voice.setSpeechRate(rate)
        if (voice.speak(passage, TextToSpeech.QUEUE_FLUSH, null, "${++turn}") != TextToSpeech.SUCCESS) fail("The phone’s voice stopped working. Try again.")
    }

    private inner class Progress : UtteranceProgressListener() {
        private fun then(id: String, act: () -> Unit) {
            main.post { if (speaking && id == "$turn") act() }
        }

        override fun onStart(id: String) = Unit

        override fun onDone(id: String) = then(id) {
            if (hasNext) move(1) else {
                pause()
                at = 0
                on.onSpeaker()
            }
        }

        @Deprecated("Android still asks for it")
        override fun onError(id: String) = then(id) { fail("The phone’s voice couldn’t read this.") }
        override fun onError(id: String, code: Int) = then(id) { fail("The phone’s voice couldn’t read this.") }
    }
}
