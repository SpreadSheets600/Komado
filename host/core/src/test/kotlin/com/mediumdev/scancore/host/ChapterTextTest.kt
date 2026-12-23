package com.mediumdev.scancore.host

import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class ChapterTextTest {
    private fun read(html: String) =
        ChapterText.blocks(html, "https://fixture.test/novel/1").map { block ->
            val runs = block.rows("runs").joinToString("|") { it.text("text").orEmpty() + if (it.text("italic") == "true") "*" else "" }
            block.jsonObject.string("kind") to runs.ifEmpty { block.text("url").orEmpty() }
        }

    @Test
    fun `html becomes blocks in order`() {
        val html =
            """
            <div><h2>One</h2><p>It <i>was</i>
              dark.</p><p style="display: none">Stolen from us</p><p>***</p>
            <blockquote><p>A letter</p></blockquote><img src="/map.png"><script>alert(1)</script></div>
            """
        assertEquals(
            listOf(
                "heading" to "One",
                "text" to "It |was*| dark.",
                "break" to "",
                "quote" to "A letter",
                "image" to "https://fixture.test/map.png",
            ),
            read(html),
        )
    }

    @Test
    fun `empty lines end paragraphs`() {
        assertEquals(
            listOf("text" to "One\nstill one", "text" to "Two", "text" to "Three*"),
            read("One<br>still one<br><br>\n Two <br/> <br/><em>Three</em>"),
        )
    }
}
