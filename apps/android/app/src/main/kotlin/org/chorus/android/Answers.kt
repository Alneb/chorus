package org.chorus.android

/** What the server said last, by what was asked: a page gone back to starts from it, and so keeps its place.
 *  The page asks again all the same. */
class Answers(private val most: Int = 200) {
  private val all = object : LinkedHashMap<String, Any>(16, 0.75f, true) {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Any>?): Boolean = size > most
  }

  /** `what` always means the same sort of answer. */
  @Suppress("UNCHECKED_CAST")
  @Synchronized
  fun <T> of(what: String): T? = all[what] as T?

  @Synchronized
  fun keep(what: String, answer: Any?) {
    if (answer == null) all.remove(what) else all[what] = answer
  }

  @Synchronized
  fun forget() = all.clear()
}
