package com.bloodkite.browser.addons

import org.json.JSONArray
import org.json.JSONObject

internal fun JSONArray.objects() = (0 until length()).map(::getJSONObject)
internal fun JSONArray.strings() = (0 until length()).map(::getString)
internal fun JSONObject.text(name: String): String? = if (isNull(name)) null else getString(name)

/** An extension, for the lists of the app. */
class Addon(o: JSONObject) {
    class Item(val id: Any, val title: String, val enabled: Boolean)

    /** Its name in addresses, and in every call. */
    val uuid: String = o.getString("uuid")
    val id: String = o.getString("id")
    val name: String = o.getString("name")
    val description: String = o.getString("description")
    val release: String = o.getString("release")
    val enabled = o.getBoolean("enabled")

    /** It may run in private tabs. */
    val private = o.getBoolean("private")

    /** Made by us and part of the app, so it can't be removed. */
    val ours = o.getBoolean("ours")

    /** It came from Mozilla's collection. */
    val collection = o.getBoolean("collection")
    val can = o.getJSONArray("can").strings()

    /** Something happens when its entry in the menu is pressed. */
    val button = o.getBoolean("button") && o.getBoolean("button_enabled")
    val badge: String = o.getString("badge")

    /** A file in [root], or a `data:` address. */
    val icon = o.text("icon")
    val root: String = o.getString("root")
    val options = o.text("options")
    val menu = o.getJSONArray("menu").objects().map { Item(it.get("id"), it.getString("title"), it.getBoolean("enabled")) }
}

/** An extension that waits for the person's decision. */
class Offer(val number: Long, o: JSONObject) {
    val name: String = o.getString("name")
    val release: String = o.getString("release")
    val can = o.getJSONArray("can").strings()

    /** What it wants and this browser doesn't have. */
    val missing = o.getJSONArray("missing").strings()
    val updates = o.getBoolean("updates")

    /** Whether it wants more than the release before it. */
    val wantsMore = o.getBoolean("wants_more")

    /** It comes from Mozilla's collection. */
    val collection = o.getBoolean("collection")
}
