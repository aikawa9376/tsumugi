package io.github.aikawa9376.tsumugi.android

import android.Manifest.permission.ACCESS_LOCAL_NETWORK
import android.Manifest.permission.POST_NOTIFICATIONS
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
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val model: WorkModel by viewModels()
    private var localNetworkAllowed by mutableStateOf(false)
    private var permissionNeedsSettings by mutableStateOf(false)
    private var notificationsEnabled by mutableStateOf(false)
    private var notificationKinds by mutableStateOf(NotificationKinds())
    private val requestLocalNetwork = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        localNetworkAllowed = granted
        permissionNeedsSettings = !granted && !shouldShowRequestPermissionRationale(ACCESS_LOCAL_NETWORK)
        syncNotifications()
    }
    private val requestNotifications = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) setNotifications(true)
    }
    private val notificationSettings = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (canPostNotifications()) setNotifications(true)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        localNetworkAllowed = canUseLocalNetwork()
        if (model.screen.value.notificationOpen == null) openNotification(intent)
        enableEdgeToEdge()
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.RESUMED) {
                model.screen.map { screen -> screen.machines.map { it.key }.toSet() }
                    .distinctUntilChanged()
                    .collect { syncNotifications() }
            }
        }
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
                    App(
                        model,
                        onInstallUpdate = ::installUpdate,
                        notifications = NotificationMenu(notificationsEnabled, ::toggleNotifications, notificationKinds, ::chooseNotificationKinds),
                        onMachineEdited = { syncNotifications(restartMachine = it) },
                    )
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
        refreshNotificationSetting()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openNotification(intent)
    }

    private fun openNotification(intent: Intent) {
        intent.pullFeedbackNotificationTarget()?.let(model::openPullNotification)
            ?: intent.sessionNotificationTarget()?.let(model::openNotification)
    }

    private fun chooseNotificationKinds(kinds: NotificationKinds) {
        BackgroundNotifications.choose(this, kinds)
        notificationKinds = kinds
    }

    private fun refreshNotificationSetting() {
        notificationKinds = BackgroundNotifications.kinds(this)
        notificationsEnabled = BackgroundNotifications.enabled(this) && canPostNotifications()
    }

    private fun syncNotifications(restartMachine: String? = null) {
        BackgroundNotifications.sync(this, model.screen.value.machines.isNotEmpty(), restartMachine)
    }

    private fun setNotifications(enabled: Boolean) {
        BackgroundNotifications.enable(this, enabled)
        refreshNotificationSetting()
        syncNotifications()
    }

    private fun toggleNotifications() {
        when {
            notificationsEnabled -> setNotifications(false)
            canPostNotifications() -> setNotifications(true)
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                checkSelfPermission(POST_NOTIFICATIONS) != PERMISSION_GRANTED &&
                (!BackgroundNotifications.asked(this) || shouldShowRequestPermissionRationale(POST_NOTIFICATIONS)) -> {
                BackgroundNotifications.markAsked(this)
                requestNotifications.launch(POST_NOTIFICATIONS)
            }
            else -> notificationSettings.launch(
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName),
            )
        }
    }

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
