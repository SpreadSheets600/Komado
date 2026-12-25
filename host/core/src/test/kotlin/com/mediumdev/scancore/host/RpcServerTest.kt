package com.mediumdev.scancore.host

import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.JsonNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class RpcServerTest {
    private val answers = LinkedBlockingQueue<String>()

    private val server =
        RpcServer({ method, _ ->
            when (method) {
                "hang" -> while (true) Thread.onSpinWait()
                "giveUp" -> throw CancellationException("gave up")
            }
            JsonNull
        }, 300)

    private fun ask(method: String): String {
        server.submit("""{"id":1,"method":"$method","params":{}}""") { answers.add(it) }
        return answers.poll(10, TimeUnit.SECONDS).orEmpty()
    }

    @Test
    fun `an extension that never stops is answered for`() {
        assertTrue(ask("hang").contains("504"))
        assertTrue(ask("hello").contains("result"))
    }

    @Test
    fun `an extension that cancels itself is answered for`() {
        assertTrue(ask("giveUp").contains("gave up"))
    }
}
