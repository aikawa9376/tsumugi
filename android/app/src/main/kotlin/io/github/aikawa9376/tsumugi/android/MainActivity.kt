package io.github.aikawa9376.tsumugi.android

import android.Manifest.permission.ACCESS_LOCAL_NETWORK
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.ConnectivityManager
import android.net.Network
import android.os.Handler
import android.os.Looper
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleStartEffect

class MainActivity : ComponentActivity() {
    private val model: WorkModel by viewModels()
    private var localNetworkAllowed by mutableStateOf(false)
    private var permissionNeedsSettings by mutableStateOf(false)
    private val requestLocalNetwork = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        localNetworkAllowed = granted
        permissionNeedsSettings = !granted && !shouldShowRequestPermissionRationale(ACCESS_LOCAL_NETWORK)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        localNetworkAllowed = canUseLocalNetwork()
        enableEdgeToEdge()
        setContent {
            MaterialTheme(colorScheme = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
                if (localNetworkAllowed) {
                    // An app in the background loses its socket: the work is
                    // taken again, whole, each time it comes to the front.
                    LifecycleStartEffect(model) {
                        val connectivity = getSystemService(ConnectivityManager::class.java)
                        val current = DefaultNetwork<Network>()
                        var active = true
                        val callback = object : ConnectivityManager.NetworkCallback() {
                            override fun onAvailable(network: Network) {
                                if (active && current.available(network)) model.start()
                            }

                            override fun onLost(network: Network) {
                                if (active && current.lost(network)) model.start()
                            }
                        }
                        model.start()
                        connectivity.registerDefaultNetworkCallback(callback, Handler(Looper.getMainLooper()))
                        onStopOrDispose {
                            active = false
                            connectivity.unregisterNetworkCallback(callback)
                            model.stop()
                            model.cancelPairing()
                        }
                    }
                    App(model)
                } else {
                    Column(
                        modifier = Modifier.safeDrawingPadding().padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text("Local network access", style = MaterialTheme.typography.titleLarge)
                        Text("Allow Tsumugi to connect to work machines on your local network.")
                        if (permissionNeedsSettings) {
                            Button(onClick = ::openAppSettings) { Text("Open app settings") }
                        } else {
                            Button(onClick = { requestLocalNetwork.launch(ACCESS_LOCAL_NETWORK) }) {
                                Text("Allow local network")
                            }
                        }
                    }
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        localNetworkAllowed = canUseLocalNetwork()
    }

    private fun canUseLocalNetwork(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN ||
            checkSelfPermission(ACCESS_LOCAL_NETWORK) == PERMISSION_GRANTED

    private fun openAppSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri()))
    }
}
