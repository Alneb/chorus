package org.chorus.android

private const val AGAIN = 30 * 60_000L
private const val MOST = 3

/** When a person is asked whether they want to report what failed: seldom, and never twice about one thing. The same as
 *  on the web (web/src/lib/steps.ts `Suggesting`). */
class Suggesting {
  private val about = mutableSetOf<String>()
  private var last: Long? = null

  @Synchronized
  fun may(what: String, now: Long): Boolean {
    if (what in about || about.size >= MOST || last?.let { now - it < AGAIN } == true) return false
    about += what
    last = now
    return true
  }
}
