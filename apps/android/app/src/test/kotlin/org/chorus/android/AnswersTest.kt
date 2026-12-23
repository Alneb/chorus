package org.chorus.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AnswersTest {
  @Test
  fun `the last answers are kept, the one longest unused goes first`() {
    val answers = Answers(2)
    answers.keep("a", 1)
    answers.keep("b", 2)
    assertEquals(1, answers.of<Int>("a"))
    answers.keep("c", 3)
    assertNull(answers.of<Int>("b"))
    assertEquals(1, answers.of<Int>("a"))
    answers.keep("a", null)
    assertNull(answers.of<Int>("a"))
    answers.forget()
    assertNull(answers.of<Int>("c"))
  }
}
