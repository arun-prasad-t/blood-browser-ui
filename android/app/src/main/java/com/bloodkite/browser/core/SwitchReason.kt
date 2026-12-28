package com.bloodkite.browser.core

/**
 * Why a page can't stay in fast mode. It then moves to full mode by itself. The same rules as `policy.rs` has for the
 * desktop app.
 *
 * [learnedAfter] is after how many switches a site opens in full mode right away. Someone who signed in did so in full
 * mode, so there once is enough. Null if the site may just have been down.
 */
enum class SwitchReason(val told: String, val learnedAfter: Int?) {
    Password("Switched to full mode to keep your sign-in safe", 1),
    Media("Switched to full mode to play video and sound", 2),

    /** Large 3D graphics, which Blood draws without the graphics chip. */
    Graphics("Switched to full mode for 3D graphics", 2),

    /** The site turned Blood away, or checks for bots. */
    Check("Switched to full mode because this site turns fast mode away", 2),

    /** Nothing showed up on the page. */
    Blank("Switched to full mode because fast mode couldn’t show this page", 2),

    /** The page kept the engine busy for too long. */
    Slow("Switched to full mode because this page is demanding", 2),

    /** The page didn't open at all. */
    Failed("Switched to full mode because fast mode couldn’t open this page", null),
    Crash("Switched to full mode because fast mode couldn’t show this page", 2),
}
