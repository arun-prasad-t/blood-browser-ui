package com.bloodkite.browser.blood

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class CookiesTest {
    @Test fun cookiesReadLikeAServerSentThem() {
        val answer = JSONObject("""{"cookies":[
            {"name":"a","value":"1","domain":"www.shop.example","path":"/","expires":-1,"httpOnly":true,"secure":true},
            {"name":"b","value":"2","domain":".shop.example","path":"/x","expires":86400,"httpOnly":false,"secure":false,"sameSite":"Lax"},
            {"name":"c","value":"3","domain":"shop.example","path":"/"},
            {"name":"d","value":"4","domain":".other.example","path":"/"}]}""")
        assertEquals(listOf("a=1; Path=/; Secure; HttpOnly", "b=2; Domain=shop.example; Path=/x; Expires=Fri, 02 Jan 1970 00:00:00 GMT; SameSite=Lax"),
            Cookies.of(answer, "www.shop.example"))
    }
}
