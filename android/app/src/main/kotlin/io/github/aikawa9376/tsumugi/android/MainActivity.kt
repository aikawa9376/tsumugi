package io.github.aikawa9376.tsumugi.android

import android.Manifest.permission.ACCESS_LOCAL_NETWORK
import android.content.ActivityNotFoundException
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
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.launch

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
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.RESUMED) {
                model.installConfirmation.collect {
                    val confirmation = model.takeInstallConfirmation() ?: return@collect
                    openInstallScreen(confirmation)
                }
            }
        }
        setContent {
            TsumugiTheme {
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
                    App(model, onInstallUpdate = ::installUpdate)
                } else {
                    PairingLayout(
                        title = "Local network access",
                        description = "Allow Tsumugi to connect to work machines on your local network.",
                    ) {
                        PairingPanel {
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
    }

    override fun onResume() {
        super.onResume()
        localNetworkAllowed = canUseLocalNetwork()
    }

    private fun canUseLocalNetwork(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN ||
            checkSelfPermission(ACCESS_LOCAL_NETWORK) == PERMISSION_GRANTED

    private fun installUpdate() {
        if (packageManager.canRequestPackageInstalls()) {
            model.installUpdate()
        } else {
            openInstallScreen(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:$packageName".toUri()))
        }
    }

    private fun openInstallScreen(intent: Intent) {
        try {
            startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            model.installConfirmationFailed()
        } catch (_: SecurityException) {
            model.installConfirmationFailed()
        }
    }

    private fun openAppSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri()))
    }
}
