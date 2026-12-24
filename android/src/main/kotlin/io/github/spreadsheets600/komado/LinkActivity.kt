package io.github.spreadsheets600.komado

import android.app.Activity
import android.os.Bundle

class LinkActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Phone.link = intent.dataString.orEmpty()
        startActivity(packageManager.getLaunchIntentForPackage(packageName))
        finish()
    }
}
