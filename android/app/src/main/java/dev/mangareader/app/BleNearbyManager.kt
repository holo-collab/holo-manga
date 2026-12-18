package dev.mangareader.app

import android.annotation.SuppressLint
import android.bluetooth.*
import android.bluetooth.le.*
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelUuid
import android.util.Log
import java.util.ArrayDeque
import java.util.UUID

/**
 * Minimal, lossless BLE GATT transport for Holo Manga Nearby Transfer.
 * All crypto (ephemeral Ed25519 DH + 6-digit SAS + XChaCha20-Poly1305) and
 * windowed framing live in Rust (`crates/sync/src/ble.rs`).
 */
@SuppressLint("MissingPermission")
class BleNearbyManager(
    private val context: Context,
    private val onPeerFound: (id: String, name: String, rssi: Int) -> Unit,
    private val onConnected: (mtu: Int) -> Unit,
    private val onMtuChanged: (mtu: Int) -> Unit,
    private val onRx: (data: ByteArray) -> Unit,
    private val onError: (msg: String) -> Unit,
    private val onDisconnected: () -> Unit,
) {
    companion object {
        val SERVICE_UUID: UUID = UUID.fromString("686f6c6f-6d61-6e67-612d-6e6561726279")
        val RX_CHAR_UUID: UUID = UUID.fromString("686f6c6f-6d61-6e67-612d-6e6561727278")
        val TX_CHAR_UUID: UUID = UUID.fromString("686f6c6f-6d61-6e67-612d-6e6561727478")
        val CCCD_UUID: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
    }

    private enum class Role { NONE, RECEIVE, SEND }

    private val thread = HandlerThread("holo-ble").apply { start() }
    private val handler = Handler(thread.looper)

    private var role = Role.NONE
    private var negotiatedMtu = 23

    // Peripheral (Receive)
    private var gattServer: BluetoothGattServer? = null
    private var advertiser: BluetoothLeAdvertiser? = null
    private var advertiseCallback: AdvertiseCallback? = null
    private var txCharServer: BluetoothGattCharacteristic? = null
    private var subscribedDevice: BluetoothDevice? = null

    // Central (Send)
    private var scanner: BluetoothLeScanner? = null
    private var scanCallback: ScanCallback? = null
    private val discovered = HashMap<String, BluetoothDevice>()
    private var gattClient: BluetoothGatt? = null
    private var rxCharClient: BluetoothGattCharacteristic? = null
    private var servicesRequested = false
    private var connectedNotified = false

    // Serialized TX queue so Android BLE never drops overlapping GATT ops
    private val txQueue = ArrayDeque<ByteArray>()
    private var txInFlight = false
    private val txWatchdog = Runnable {
        if (txInFlight) {
            txInFlight = false
            pumpTxLocked()
        }
    }

    private fun bluetoothManager(): BluetoothManager? =
        context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager

    private fun bluetoothAdapter(): BluetoothAdapter? = bluetoothManager()?.adapter

    fun startReceive(@Suppress("UNUSED_PARAMETER") deviceName: String) {
        handler.post {
            stopLocked()
            val mgr = bluetoothManager()
            val adapter = mgr?.adapter
            if (adapter == null || !adapter.isEnabled) {
                onError("Turn on Bluetooth to receive over Nearby Transfer")
                return@post
            }
            val adv = adapter.bluetoothLeAdvertiser
            if (adv == null) {
                onError("This device does not support Bluetooth advertising. Try sending from this device instead.")
                return@post
            }
            role = Role.RECEIVE
            negotiatedMtu = 23

            val server = try {
                mgr.openGattServer(context, gattServerCallback)
            } catch (t: Throwable) {
                onError("Bluetooth GATT server failed: ${t.message ?: "unavailable"}")
                return@post
            }
            if (server == null) {
                onError("Could not open Bluetooth GATT server")
                return@post
            }
            gattServer = server

            val service = BluetoothGattService(SERVICE_UUID, BluetoothGattService.SERVICE_TYPE_PRIMARY)
            val rxChar = BluetoothGattCharacteristic(
                RX_CHAR_UUID,
                BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE,
                BluetoothGattCharacteristic.PERMISSION_WRITE,
            )
            val txChar = BluetoothGattCharacteristic(
                TX_CHAR_UUID,
                BluetoothGattCharacteristic.PROPERTY_NOTIFY,
                BluetoothGattCharacteristic.PERMISSION_READ,
            )
            val cccd = BluetoothGattDescriptor(
                CCCD_UUID,
                BluetoothGattDescriptor.PERMISSION_READ or BluetoothGattDescriptor.PERMISSION_WRITE,
            )
            txChar.addDescriptor(cccd)
            service.addCharacteristic(rxChar)
            service.addCharacteristic(txChar)
            txCharServer = txChar

            if (!server.addService(service)) {
                stopLocked()
                onError("Failed to register Bluetooth Nearby service")
                return@post
            }

            advertiser = adv
            val settings = AdvertiseSettings.Builder()
                .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_LOW_LATENCY)
                .setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_HIGH)
                .setConnectable(true)
                .build()
            // Keep adv packet strictly <= 31B: 128-bit UUID in adv, local name in scan response.
            val advData = AdvertiseData.Builder()
                .setIncludeDeviceName(false)
                .setIncludeTxPowerLevel(false)
                .addServiceUuid(ParcelUuid(SERVICE_UUID))
                .build()
            val scanResp = AdvertiseData.Builder()
                .setIncludeDeviceName(true)
                .build()
            val cb = object : AdvertiseCallback() {
                override fun onStartFailure(errorCode: Int) {
                    handler.post {
                        if (role == Role.RECEIVE) {
                            onError("Bluetooth advertising failed (code $errorCode)")
                        }
                    }
                }
            }
            advertiseCallback = cb
            try {
                adv.startAdvertising(settings, advData, scanResp, cb)
            } catch (t: Throwable) {
                stopLocked()
                onError("Bluetooth advertising failed: ${t.message ?: "error"}")
            }
        }
    }

    fun startScan() {
        handler.post {
            stopLocked()
            val adapter = bluetoothAdapter()
            if (adapter == null || !adapter.isEnabled) {
                onError("Turn on Bluetooth to scan for nearby devices")
                return@post
            }
            val sc = adapter.bluetoothLeScanner
            if (sc == null) {
                onError("Bluetooth Low Energy scanner is unavailable")
                return@post
            }
            role = Role.SEND
            scanner = sc
            val filter = ScanFilter.Builder()
                .setServiceUuid(ParcelUuid(SERVICE_UUID))
                .build()
            val settings = ScanSettings.Builder()
                .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
                .build()
            val cb = object : ScanCallback() {
                override fun onScanResult(callbackType: Int, result: ScanResult) {
                    handler.post {
                        if (role != Role.SEND) return@post
                        val dev = result.device ?: return@post
                        val addr = dev.address ?: return@post
                        discovered[addr] = dev
                        val name = result.scanRecord?.deviceName?.takeIf { it.isNotBlank() }
                            ?: dev.name?.takeIf { it.isNotBlank() }
                            ?: "Holo Manga"
                        onPeerFound(addr, name, result.rssi)
                    }
                }

                override fun onScanFailed(errorCode: Int) {
                    handler.post {
                        if (role == Role.SEND) {
                            onError("Bluetooth scan failed (code $errorCode)")
                        }
                    }
                }
            }
            scanCallback = cb
            try {
                sc.startScan(listOf(filter), settings, cb)
            } catch (t: Throwable) {
                stopLocked()
                onError("Bluetooth scan failed: ${t.message ?: "error"}")
            }
        }
    }

    fun connectPeer(peerId: String) {
        handler.post {
            if (role != Role.SEND) return@post
            val dev = discovered[peerId]
            if (dev == null) {
                onError("Selected Bluetooth device is no longer nearby")
                return@post
            }
            stopScanOnlyLocked()
            servicesRequested = false
            connectedNotified = false
            negotiatedMtu = 23
            gattClient = try {
                dev.connectGatt(context, false, gattClientCallback, BluetoothDevice.TRANSPORT_LE)
            } catch (t: Throwable) {
                onError("Bluetooth connect failed: ${t.message ?: "error"}")
                null
            }
        }
    }

    fun sendPackets(packets: List<ByteArray>) {
        if (packets.isEmpty()) return
        handler.post {
            for (pkt in packets) {
                if (pkt.isNotEmpty()) {
                    txQueue.addLast(pkt)
                }
            }
            pumpTxLocked()
        }
    }

    fun stop() {
        handler.post { stopLocked() }
    }

    fun shutdown() {
        handler.post {
            stopLocked()
            thread.quitSafely()
        }
    }

    private fun stopScanOnlyLocked() {
        val sc = scanner
        val cb = scanCallback
        if (sc != null && cb != null) {
            try {
                sc.stopScan(cb)
            } catch (_: Throwable) {
            }
        }
        scanCallback = null
        scanner = null
    }

    private fun stopLocked() {
        role = Role.NONE
        handler.removeCallbacks(txWatchdog)
        txQueue.clear()
        txInFlight = false
        servicesRequested = false
        connectedNotified = false

        stopScanOnlyLocked()
        discovered.clear()

        try {
            val adv = advertiser
            val cb = advertiseCallback
            if (adv != null && cb != null) adv.stopAdvertising(cb)
        } catch (_: Throwable) {
        }
        advertiseCallback = null
        advertiser = null

        try {
            gattClient?.disconnect()
            gattClient?.close()
        } catch (_: Throwable) {
        }
        gattClient = null
        rxCharClient = null

        try {
            gattServer?.clearServices()
            gattServer?.close()
        } catch (_: Throwable) {
        }
        gattServer = null
        txCharServer = null
        subscribedDevice = null
    }

    private fun pumpTxLocked() {
        if (txInFlight || txQueue.isEmpty()) return
        val pkt = txQueue.peekFirst() ?: return
        var started = false
        when (role) {
            Role.RECEIVE -> {
                val server = gattServer ?: return
                val dev = subscribedDevice ?: return
                val ch = txCharServer ?: return
                started = try {
                    if (Build.VERSION.SDK_INT >= 33) {
                        server.notifyCharacteristicChanged(dev, ch, false, pkt) == BluetoothStatusCodes.SUCCESS
                    } else {
                        @Suppress("DEPRECATION")
                        ch.value = pkt
                        @Suppress("DEPRECATION")
                        server.notifyCharacteristicChanged(dev, ch, false)
                    }
                } catch (_: Throwable) {
                    false
                }
            }
            Role.SEND -> {
                val gatt = gattClient ?: return
                val ch = rxCharClient ?: return
                started = try {
                    if (Build.VERSION.SDK_INT >= 33) {
                        gatt.writeCharacteristic(
                            ch,
                            pkt,
                            BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE,
                        ) == BluetoothStatusCodes.SUCCESS
                    } else {
                        @Suppress("DEPRECATION")
                        ch.writeType = BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
                        @Suppress("DEPRECATION")
                        ch.value = pkt
                        @Suppress("DEPRECATION")
                        gatt.writeCharacteristic(ch)
                    }
                } catch (_: Throwable) {
                    false
                }
            }
            Role.NONE -> return
        }
        if (started) {
            txQueue.removeFirst()
            txInFlight = true
            handler.removeCallbacks(txWatchdog)
            handler.postDelayed(txWatchdog, 250L)
        } else {
            // Transient BUSY from stack: retry briefly
            handler.postDelayed({ pumpTxLocked() }, 10L)
        }
    }

    private val gattServerCallback = object : BluetoothGattServerCallback() {
        override fun onConnectionStateChange(device: BluetoothDevice, status: Int, newState: Int) {
            handler.post {
                if (role != Role.RECEIVE) return@post
                if (newState == BluetoothProfile.STATE_DISCONNECTED && device.address == subscribedDevice?.address) {
                    subscribedDevice = null
                    onDisconnected()
                }
            }
        }

        override fun onMtuChanged(device: BluetoothDevice, mtu: Int) {
            handler.post {
                if (role != Role.RECEIVE) return@post
                negotiatedMtu = mtu.coerceAtLeast(23)
                Log.i("HoloBle", "server MTU changed: $negotiatedMtu")
                onMtuChanged(negotiatedMtu)
            }
        }

        override fun onCharacteristicWriteRequest(
            device: BluetoothDevice,
            requestId: Int,
            characteristic: BluetoothGattCharacteristic,
            preparedWrite: Boolean,
            responseNeeded: Boolean,
            offset: Int,
            value: ByteArray?,
        ) {
            handler.post {
                if (responseNeeded) {
                    try {
                        gattServer?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, 0, null)
                    } catch (_: Throwable) {
                    }
                }
                if (role == Role.RECEIVE && characteristic.uuid == RX_CHAR_UUID && value != null && value.isNotEmpty()) {
                    onRx(value.copyOf())
                }
            }
        }

        override fun onDescriptorWriteRequest(
            device: BluetoothDevice,
            requestId: Int,
            descriptor: BluetoothGattDescriptor,
            preparedWrite: Boolean,
            responseNeeded: Boolean,
            offset: Int,
            value: ByteArray?,
        ) {
            handler.post {
                if (responseNeeded) {
                    try {
                        gattServer?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, 0, null)
                    } catch (_: Throwable) {
                    }
                }
                if (role != Role.RECEIVE || descriptor.uuid != CCCD_UUID) return@post
                val enabled = value != null && value.size >= 2 && (value[0].toInt() and 0x01) != 0
                if (enabled) {
                    subscribedDevice = device
                    try {
                        val adv = advertiser
                        val cb = advertiseCallback
                        if (adv != null && cb != null) adv.stopAdvertising(cb)
                    } catch (_: Throwable) {
                    }
                    try {
                        // Request BLE 5.0 2M PHY for 2x radio throughput when both sides support it.
                        gattServer?.setPreferredPhy(
                            device,
                            BluetoothDevice.PHY_LE_2M_MASK,
                            BluetoothDevice.PHY_LE_2M_MASK,
                            BluetoothDevice.PHY_OPTION_NO_PREFERRED,
                        )
                    } catch (_: Throwable) {
                    }
                    Log.i("HoloBle", "server subscribed by ${device.address}, mtu=$negotiatedMtu")
                    onConnected(negotiatedMtu)
                    pumpTxLocked()
                } else if (device.address == subscribedDevice?.address) {
                    subscribedDevice = null
                    onDisconnected()
                }
            }
        }

        override fun onNotificationSent(device: BluetoothDevice, status: Int) {
            handler.post {
                handler.removeCallbacks(txWatchdog)
                txInFlight = false
                pumpTxLocked()
            }
        }
    }

    private val gattClientCallback = object : BluetoothGattCallback() {
        override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
            handler.post {
                if (role != Role.SEND || gatt != gattClient) return@post
                if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                    try {
                        gatt.requestConnectionPriority(BluetoothGatt.CONNECTION_PRIORITY_HIGH)
                        gatt.setPreferredPhy(
                            BluetoothDevice.PHY_LE_2M_MASK,
                            BluetoothDevice.PHY_LE_2M_MASK,
                            BluetoothDevice.PHY_OPTION_NO_PREFERRED,
                        )
                    } catch (_: Throwable) {
                    }
                    if (!gatt.requestMtu(512)) {
                        servicesRequested = true
                        gatt.discoverServices()
                    }
                } else {
                    if (connectedNotified) {
                        onDisconnected()
                    } else {
                        onError("Bluetooth connection failed (status $status)")
                    }
                }
            }
        }

        override fun onMtuChanged(gatt: BluetoothGatt, mtu: Int, status: Int) {
            handler.post {
                if (role != Role.SEND || gatt != gattClient) return@post
                negotiatedMtu = if (status == BluetoothGatt.GATT_SUCCESS) mtu.coerceAtLeast(23) else 23
                Log.i("HoloBle", "client MTU changed: $negotiatedMtu (status=$status)")
                onMtuChanged(negotiatedMtu)
                if (!servicesRequested) {
                    servicesRequested = true
                    gatt.discoverServices()
                }
            }
        }

        override fun onPhyUpdate(gatt: BluetoothGatt, txPhy: Int, rxPhy: Int, status: Int) {
            Log.i("HoloBle", "client PHY updated: tx=$txPhy rx=$rxPhy status=$status")
        }

        override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
            handler.post {
                if (role != Role.SEND || gatt != gattClient) return@post
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    onError("Bluetooth service discovery failed (status $status)")
                    return@post
                }
                val svc = gatt.getService(SERVICE_UUID)
                val rx = svc?.getCharacteristic(RX_CHAR_UUID)
                val tx = svc?.getCharacteristic(TX_CHAR_UUID)
                if (rx == null || tx == null) {
                    onError("Peer is missing Holo Manga Bluetooth service")
                    return@post
                }
                rxCharClient = rx
                gatt.setCharacteristicNotification(tx, true)
                val cccd = tx.getDescriptor(CCCD_UUID)
                if (cccd == null) {
                    connectedNotified = true
                    onConnected(negotiatedMtu)
                    return@post
                }
                val ok = try {
                    if (Build.VERSION.SDK_INT >= 33) {
                        gatt.writeDescriptor(cccd, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE) == BluetoothStatusCodes.SUCCESS
                    } else {
                        @Suppress("DEPRECATION")
                        cccd.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                        @Suppress("DEPRECATION")
                        gatt.writeDescriptor(cccd)
                    }
                } catch (_: Throwable) {
                    false
                }
                if (!ok) {
                    onError("Failed to subscribe to Bluetooth notifications")
                }
            }
        }

        override fun onDescriptorWrite(gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, status: Int) {
            handler.post {
                if (role != Role.SEND || gatt != gattClient) return@post
                if (status != BluetoothGatt.GATT_SUCCESS) {
                    onError("Failed to enable Bluetooth notifications (status $status)")
                    return@post
                }
                if (!connectedNotified) {
                    connectedNotified = true
                    // Re-assert high connection priority right as bulk transfer starts (prevents OEMs from throttling interval).
                    try {
                        gatt.requestConnectionPriority(BluetoothGatt.CONNECTION_PRIORITY_HIGH)
                    } catch (_: Throwable) {
                    }
                    Log.i("HoloBle", "client ready, mtu=$negotiatedMtu")
                    onConnected(negotiatedMtu)
                    pumpTxLocked()
                }
            }
        }

        override fun onCharacteristicWrite(gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, status: Int) {
            handler.post {
                handler.removeCallbacks(txWatchdog)
                txInFlight = false
                pumpTxLocked()
            }
        }

        override fun onCharacteristicChanged(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
            value: ByteArray,
        ) {
            handler.post {
                if (role == Role.SEND && characteristic.uuid == TX_CHAR_UUID && value.isNotEmpty()) {
                    onRx(value.copyOf())
                }
            }
        }

        @Deprecated("Deprecated in API 33")
        override fun onCharacteristicChanged(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
        ) {
            if (Build.VERSION.SDK_INT >= 33) return
            @Suppress("DEPRECATION")
            val v = characteristic.value?.copyOf() ?: return
            handler.post {
                if (role == Role.SEND && characteristic.uuid == TX_CHAR_UUID && v.isNotEmpty()) {
                    onRx(v)
                }
            }
        }
    }
}
