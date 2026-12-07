package com.ultradisplay.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.lifecycle.lifecycleScope
import com.ultradisplay.app.transport.DiscoveryClient
import com.ultradisplay.app.ui.AppPrefs
import com.ultradisplay.app.ui.HomeScreen
import com.ultradisplay.app.ui.StreamActivity
import com.ultradisplay.app.ui.theme.ThemeChoice
import com.ultradisplay.app.ui.theme.UltraDisplayTheme
import com.ultradisplay.app.ui.theme.isDarkFor

class MainActivity : ComponentActivity() {
    private val discoveryClient = DiscoveryClient()
    private val suppressAutoConnect = mutableStateOf(false)
    private val savedHostsVersion = mutableIntStateOf(0)
    private val sessionStatus = mutableStateOf<String?>(null)

    private val streamLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        savedHostsVersion.intValue++ // a successful session may have saved a new PC
        if (result.data?.getBooleanExtra(StreamActivity.EXTRA_SUPPRESS_AUTO_CONNECT, false) == true) {
            suppressAutoConnect.value = true
        }
        sessionStatus.value = result.data?.getStringExtra(StreamActivity.EXTRA_STATUS_MESSAGE)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // The manifest starts us on the navy launch theme; switch to the app theme before drawing.
        setTheme(R.style.Theme_UltraDisplay)
        super.onCreate(savedInstanceState)

        val themeChoice = mutableStateOf(
            ThemeChoice.fromKey(AppPrefs.prefs(this).getString(AppPrefs.KEY_THEME, null))
        )

        setContent {
            val choice by themeChoice
            val dark = isDarkFor(choice)
            DisposableEffect(dark) {
                val bars = if (dark) {
                    SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
                } else {
                    SystemBarStyle.light(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT)
                }
                enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
                onDispose {}
            }
            UltraDisplayTheme(choice) {
                val hosts by discoveryClient.hosts.collectAsState()
                HomeScreen(
                    hosts = hosts,
                    suppressAutoConnect = suppressAutoConnect.value,
                    savedHostsVersion = savedHostsVersion.intValue,
                    onResetAutoConnectSuppress = { suppressAutoConnect.value = false },
                    onThemeChange = { themeChoice.value = it },
                    statusMessage = sessionStatus.value,
                    onDismissStatus = { sessionStatus.value = null },
                    onConnect = { cfg ->
                        sessionStatus.value = null
                        streamLauncher.launch(cfg.toIntent(this, StreamActivity::class.java))
                    }
                )
            }
        }
    }

    override fun onStart() {
        super.onStart()
        discoveryClient.start(lifecycleScope, this)
    }

    override fun onStop() {
        super.onStop()
        discoveryClient.stop()
    }
}
