package org.chorus.android

import org.chorus.android.ui.Header
import org.chorus.android.ui.accessOf
import org.chorus.android.ui.gateOf
import org.chorus.android.ui.passOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.chorus.Reached

class GateTest {
  private fun header(name: String, value: String) = Header().also { it.name = name; it.value = value }

  @Test fun aLoginPagesCookiesAreAHeaderAndChorussOwnIsLeftOut() {
    assertEquals("Cookie: gate=a=b; other=1", passOf("gate=a=b; __Host-chorus_session=x; other=1; chorus_session=y"))
    assertNull(passOf("chorus_session=y"))
    assertNull(passOf(null))
  }

  @Test fun typedHeadersAndTheLoginPagesGoTogether() {
    assertNull(gateOf(listOf(header(" ", ""))))
    assertEquals("X-Token: t\nCookie: a=1", gateOf(listOf(header("X-Token:", " t "), header("", "")), "Cookie: a=1"))
  }

  @Test fun thePageSaysHowTheServerIsReached() {
    assertEquals("Signed in at its login page", accessOf(listOf("cookie"), Reached.HERE).says)
    assertEquals("Let in by a custom header", accessOf(listOf("x-token"), Reached.HERE).says)
    assertNull(accessOf(emptyList(), Reached.HERE).signIn)
    assertEquals("Sign in", accessOf(listOf("cookie"), Reached.LOGIN_PAGE).signIn)
    assertNull(accessOf(listOf("cookie"), Reached.NO_NETWORK).signIn)
  }
}
