package com.ultradisplay.app

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.lifecycle.lifecycleScope
import com.ultradisplay.app.transport.DiscoveryClient
import com.ultradisplay.app.ui.HomeScreen
import com.ultradisplay.app.ui.StreamActivity

class MainActivity : ComponentActivity() {
    private val discoveryClient = DiscoveryClient()
    private val suppressAutoConnect = mutableStateOf(false)

    private val streamLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        if (result.data?.getBooleanExtra(StreamActivity.EXTRA_SUPPRESS_AUTO_CONNECT, false) == true) {
            suppressAutoConnect.value = true
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                val hosts by discoveryClient.hosts.collectAsState()
                HomeScreen(
                    hosts = hosts,
                    suppressAutoConnect = suppressAutoConnect.value,
                    onResetAutoConnectSuppress = { suppressAutoConnect.value = false },
                    onConnect = { cfg ->
                        val intent = Intent(this, StreamActivity::class.java).apply {
                            putExtra("hostIp", cfg.hostIp)
                            putExtra("port", cfg.port)
                            putExtra("useAdbTcp", cfg.useAdbTcp)
                            putExtra("targetFps", cfg.targetFps)
                            putExtra("maxBitrateKbps", cfg.maxBitrateKbps)
                            putExtra("preferHevc", cfg.preferHevc)
                            putExtra("showHud", cfg.showHud)
                            putExtra("hardwareCursor", cfg.hardwareCursor)
                            putExtra("pressureCurve", cfg.pressureCurve.name)
                            putExtra("palmRejection", cfg.palmRejection.name)
                            putExtra("sideButton", cfg.sideButton.name)
                            putExtra("touchMode", cfg.touchMode.name)
                            putExtra("displayMode", cfg.displayMode)
                            putExtra("extendPosition", cfg.extendPosition)
                            putExtra("pairingPin", cfg.pairingPin)
                            putExtra("hostPubKeyB64", cfg.hostPubKeyB64)
                            putExtra("rawLan", cfg.rawLan)
                            putExtra("hostName", cfg.hostName)
                        }
                        streamLauncher.launch(intent)
                    }
                )
            }
        }
    }

    override fun onStart() {
        super.onStart()
        discoveryClient.start(lifecycleScope)
    }

    override fun onStop() {
        super.onStop()
        discoveryClient.stop()
    }
}
