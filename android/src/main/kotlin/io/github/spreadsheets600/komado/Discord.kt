package io.github.spreadsheets600.komado

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.util.Log
import com.discord.socialsdk.rpc.IDiscordRpcCallback
import com.discord.socialsdk.rpc.IDiscordRpcConnection
import com.discord.socialsdk.rpc.IDiscordRpcService
import org.json.JSONObject

class Discord private constructor(
    private val context: Context,
    private val app: Long,
    private var wanted: String,
) : IDiscordRpcCallback.Stub(), ServiceConnection {
    private var connection: IDiscordRpcConnection? = null
    private var ready = false

    override fun onServiceConnected(name: ComponentName, service: IBinder) = later {
        connection = IDiscordRpcService.Stub.asInterface(service).connect(app, "1", this)
        if (connection == null) leave()
    }

    override fun onServiceDisconnected(name: ComponentName) = later {
        connection = null
        ready = false
    }

    override fun onBindingDied(name: ComponentName) = later { leave() }

    override fun onNullBinding(name: ComponentName) = later { leave() }

    override fun onFrame(frame: String?) = later {
        val said = JSONObject(frame.orEmpty())
        when (said.optString("evt")) {
            "READY" -> {
                ready = true
                connection?.sendFrame(wanted)
            }
            "ERROR" -> Log.w("komado", "Discord refused: ${said.opt("data")}")
        }
    }

    override fun onClose(code: Int, reason: String?) = later {
        Log.w("komado", "Discord hung up: $code $reason")
        leave()
    }

    private fun show(frame: String) {
        wanted = frame
        if (ready) connection?.sendFrame(frame)
    }

    private fun leave() {
        current = null
        runCatching {
            if (ready) {
                val nothing = JSONObject(wanted)
                nothing.getJSONObject("args").put("activity", JSONObject.NULL)
                connection?.sendFrame(nothing.toString())
            }
            connection?.disconnect()
        }
        runCatching { context.unbindService(this) }
    }

    private fun later(act: () -> Unit) {
        thread.post { if (current === this) attempt(act) }
    }

    private fun attempt(act: () -> Unit) {
        runCatching(act).onFailure {
            Log.w("komado", "Discord shows nothing", it)
            leave()
        }
    }

    companion object {
        private val thread = Handler(HandlerThread("discord").apply { start() }.looper)
        private var current: Discord? = null

        fun tell(context: Context, message: String) {
            thread.post {
                val now = current
                if (message.isEmpty()) {
                    now?.leave()
                    return@post
                }
                val about = JSONObject(message)
                val frame = about.getString("frame")
                if (now != null) {
                    now.attempt { now.show(frame) }
                    return@post
                }
                val new = Discord(context.applicationContext, about.getString("app").toLong(), frame)
                current = new
                new.attempt {
                    val service = Intent(IDiscordRpcService.DESCRIPTOR).setPackage("com.discord")
                    if (!new.context.bindService(service, new, Context.BIND_AUTO_CREATE)) new.leave()
                }
            }
        }
    }
}
