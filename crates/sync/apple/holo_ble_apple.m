#import <Foundation/Foundation.h>
#import <CoreBluetooth/CoreBluetooth.h>
#include <stdint.h>
#include <stddef.h>

static NSString *const kHoloServiceUUID = @"686f6c6f-6d61-6e67-612d-6e6561726279";
static NSString *const kHoloRxCharUUID  = @"686f6c6f-6d61-6e67-612d-6e6561727278";
static NSString *const kHoloTxCharUUID  = @"686f6c6f-6d61-6e67-612d-6e6561727478";

typedef void (*HoloBlePeerFn)(void *ctx, const char *peer_id, const char *name, int32_t rssi);
typedef void (*HoloBleConnectedFn)(void *ctx, int32_t mtu);
typedef void (*HoloBleRxFn)(void *ctx, const uint8_t *data, size_t len);
typedef void (*HoloBleErrorFn)(void *ctx, const char *msg);
typedef void (*HoloBleDisconnectedFn)(void *ctx);

typedef NS_ENUM(NSInteger, HoloBleMode) {
    HoloBleModeNone = 0,
    HoloBleModeReceive = 1,
    HoloBleModeSend = 2,
};

@interface HoloBleController : NSObject <CBCentralManagerDelegate, CBPeripheralDelegate, CBPeripheralManagerDelegate>
@property (nonatomic, assign) void *ctx;
@property (nonatomic, assign) HoloBlePeerFn onPeer;
@property (nonatomic, assign) HoloBleConnectedFn onConnected;
@property (nonatomic, assign) HoloBleRxFn onRx;
@property (nonatomic, assign) HoloBleErrorFn onError;
@property (nonatomic, assign) HoloBleDisconnectedFn onDisconnected;
@property (nonatomic, strong) dispatch_queue_t queue;
@property (nonatomic, assign) HoloBleMode mode;
@property (nonatomic, assign) BOOL alive;

// Peripheral (Receive) state
@property (nonatomic, strong) CBPeripheralManager *peripheralMgr;
@property (nonatomic, copy) NSString *advName;
@property (nonatomic, strong) CBMutableCharacteristic *rxCharMut;
@property (nonatomic, strong) CBMutableCharacteristic *txCharMut;
@property (nonatomic, strong) CBCentral *subscribedCentral;
@property (nonatomic, assign) BOOL serviceAdded;

// Central (Send) state
@property (nonatomic, strong) CBCentralManager *centralMgr;
@property (nonatomic, strong) NSMutableDictionary<NSString *, CBPeripheral *> *discovered;
@property (nonatomic, strong) CBPeripheral *activePeripheral;
@property (nonatomic, strong) CBCharacteristic *remoteRxChar;
@property (nonatomic, strong) CBCharacteristic *remoteTxChar;
@property (nonatomic, assign) BOOL connectedNotified;

// Backpressure-aware TX queue (used by both roles)
@property (nonatomic, strong) NSMutableArray<NSData *> *txQueue;
@end

@implementation HoloBleController

- (instancetype)initWithCtx:(void *)ctx
                     onPeer:(HoloBlePeerFn)onPeer
                onConnected:(HoloBleConnectedFn)onConnected
                       onRx:(HoloBleRxFn)onRx
                    onError:(HoloBleErrorFn)onError
             onDisconnected:(HoloBleDisconnectedFn)onDisconnected {
    self = [super init];
    if (self) {
        _ctx = ctx;
        _onPeer = onPeer;
        _onConnected = onConnected;
        _onRx = onRx;
        _onError = onError;
        _onDisconnected = onDisconnected;
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        _queue = dispatch_queue_create("dev.holomanga.ble", attr);
        _discovered = [NSMutableDictionary dictionary];
        _txQueue = [NSMutableArray array];
        _alive = YES;
        _mode = HoloBleModeNone;
    }
    return self;
}

- (void)emitError:(NSString *)msg {
    if (!self.alive || !self.onError) return;
    const char *s = msg.UTF8String ?: "Bluetooth error";
    self.onError(self.ctx, s);
}

- (void)resetLocked {
    self.mode = HoloBleModeNone;
    self.connectedNotified = NO;
    self.serviceAdded = NO;
    [self.txQueue removeAllObjects];

    if (self.peripheralMgr) {
        if (self.peripheralMgr.isAdvertising) {
            [self.peripheralMgr stopAdvertising];
        }
        [self.peripheralMgr removeAllServices];
        self.peripheralMgr.delegate = nil;
        self.peripheralMgr = nil;
    }
    self.rxCharMut = nil;
    self.txCharMut = nil;
    self.subscribedCentral = nil;

    if (self.centralMgr) {
        if (self.centralMgr.isScanning) {
            [self.centralMgr stopScan];
        }
        if (self.activePeripheral) {
            self.activePeripheral.delegate = nil;
            [self.centralMgr cancelPeripheralConnection:self.activePeripheral];
        }
        self.centralMgr.delegate = nil;
        self.centralMgr = nil;
    }
    self.activePeripheral = nil;
    self.remoteRxChar = nil;
    self.remoteTxChar = nil;
    [self.discovered removeAllObjects];
}

- (void)startReceiveWithName:(NSString *)name {
    dispatch_async(self.queue, ^{
        if (!self.alive) return;
        [self resetLocked];
        self.mode = HoloBleModeReceive;
        // Keep advertised name concise so legacy 31-byte BLE adv fits UUID + name cleanly.
        NSString *clean = [name stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
        if (clean.length == 0) clean = @"Holo Manga";
        if (clean.length > 16) clean = [clean substringToIndex:16];
        self.advName = clean;
        self.peripheralMgr = [[CBPeripheralManager alloc] initWithDelegate:self queue:self.queue options:@{
            CBPeripheralManagerOptionShowPowerAlertKey: @YES,
        }];
    });
}

- (void)startScan {
    dispatch_async(self.queue, ^{
        if (!self.alive) return;
        [self resetLocked];
        self.mode = HoloBleModeSend;
        self.centralMgr = [[CBCentralManager alloc] initWithDelegate:self queue:self.queue options:@{
            CBCentralManagerOptionShowPowerAlertKey: @YES,
        }];
    });
}

- (void)connectPeerId:(NSString *)peerId {
    dispatch_async(self.queue, ^{
        if (!self.alive || self.mode != HoloBleModeSend || !self.centralMgr) return;
        CBPeripheral *p = self.discovered[peerId];
        if (!p) {
            [self emitError:@"Selected Bluetooth device is no longer nearby"];
            return;
        }
        if (self.centralMgr.isScanning) {
            [self.centralMgr stopScan];
        }
        self.activePeripheral = p;
        self.activePeripheral.delegate = self;
        self.connectedNotified = NO;
        [self.centralMgr connectPeripheral:p options:nil];
    });
}

- (void)enqueueSend:(NSData *)data {
    dispatch_async(self.queue, ^{
        if (!self.alive || data.length == 0) return;
        [self.txQueue addObject:data];
        [self flushTxLocked];
    });
}

- (void)flushTxLocked {
    if (!self.alive || self.txQueue.count == 0) return;
    if (self.mode == HoloBleModeReceive) {
        if (!self.peripheralMgr || !self.txCharMut || !self.subscribedCentral) return;
        while (self.txQueue.count > 0) {
            NSData *pkt = self.txQueue[0];
            BOOL ok = [self.peripheralMgr updateValue:pkt
                                    forCharacteristic:self.txCharMut
                                 onSubscribedCentrals:@[self.subscribedCentral]];
            if (!ok) {
                // CoreBluetooth will call peripheralManagerIsReadyToUpdateSubscribers: when ready.
                break;
            }
            [self.txQueue removeObjectAtIndex:0];
        }
    } else if (self.mode == HoloBleModeSend) {
        if (!self.activePeripheral || !self.remoteRxChar) return;
        while (self.txQueue.count > 0) {
            if (!self.activePeripheral.canSendWriteWithoutResponse) {
                // CoreBluetooth will call peripheralIsReadyToSendWriteWithoutResponse: when ready.
                break;
            }
            NSData *pkt = self.txQueue[0];
            [self.txQueue removeObjectAtIndex:0];
            [self.activePeripheral writeValue:pkt
                            forCharacteristic:self.remoteRxChar
                                         type:CBCharacteristicWriteWithoutResponse];
        }
    }
}

- (void)stop {
    dispatch_async(self.queue, ^{
        [self resetLocked];
    });
}

- (void)shutdown {
    dispatch_sync(self.queue, ^{
        self.alive = NO;
        [self resetLocked];
    });
}

#pragma mark - CBPeripheralManagerDelegate (Receiver)

- (void)peripheralManagerDidUpdateState:(CBPeripheralManager *)peripheral {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    switch (peripheral.state) {
        case CBManagerStatePoweredOn: {
            if (self.serviceAdded) return;
            CBUUID *svcUUID = [CBUUID UUIDWithString:kHoloServiceUUID];
            CBUUID *rxUUID = [CBUUID UUIDWithString:kHoloRxCharUUID];
            CBUUID *txUUID = [CBUUID UUIDWithString:kHoloTxCharUUID];

            self.rxCharMut = [[CBMutableCharacteristic alloc]
                initWithType:rxUUID
                  properties:(CBCharacteristicPropertyWrite | CBCharacteristicPropertyWriteWithoutResponse)
                       value:nil
                 permissions:CBAttributePermissionsWriteable];
            self.txCharMut = [[CBMutableCharacteristic alloc]
                initWithType:txUUID
                  properties:CBCharacteristicPropertyNotify
                       value:nil
                 permissions:CBAttributePermissionsReadable];

            CBMutableService *svc = [[CBMutableService alloc] initWithType:svcUUID primary:YES];
            svc.characteristics = @[self.rxCharMut, self.txCharMut];
            [peripheral addService:svc];
            break;
        }
        case CBManagerStatePoweredOff:
            [self emitError:@"Turn on Bluetooth to receive over Nearby Transfer"];
            break;
        case CBManagerStateUnauthorized:
            [self emitError:@"Bluetooth permission denied — allow Bluetooth in Settings"];
            break;
        case CBManagerStateUnsupported:
            [self emitError:@"Bluetooth Low Energy is not supported on this device"];
            break;
        default:
            break;
    }
}

- (void)peripheralManager:(CBPeripheralManager *)peripheral didAddService:(CBService *)service error:(NSError *)error {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    if (error) {
        [self emitError:[NSString stringWithFormat:@"Bluetooth service failed: %@", error.localizedDescription]];
        return;
    }
    self.serviceAdded = YES;
    CBUUID *svcUUID = [CBUUID UUIDWithString:kHoloServiceUUID];
    [peripheral startAdvertising:@{
        CBAdvertisementDataServiceUUIDsKey: @[svcUUID],
        CBAdvertisementDataLocalNameKey: self.advName ?: @"Holo Manga",
    }];
}

- (void)peripheralManagerDidStartAdvertising:(CBPeripheralManager *)peripheral error:(NSError *)error {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    if (error) {
        [self emitError:[NSString stringWithFormat:@"Bluetooth advertising failed: %@", error.localizedDescription]];
    }
}

- (void)peripheralManager:(CBPeripheralManager *)peripheral
                  central:(CBCentral *)central
didSubscribeToCharacteristic:(CBCharacteristic *)characteristic {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    self.subscribedCentral = central;
    if (peripheral.isAdvertising) {
        [peripheral stopAdvertising];
    }
    int32_t mtu = (int32_t)central.maximumUpdateValueLength + 3;
    if (mtu < 23) mtu = 23;
    if (self.onConnected) {
        self.onConnected(self.ctx, mtu);
    }
    [self flushTxLocked];
}

- (void)peripheralManager:(CBPeripheralManager *)peripheral
                  central:(CBCentral *)central
didUnsubscribeFromCharacteristic:(CBCharacteristic *)characteristic {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    if (central == self.subscribedCentral) {
        self.subscribedCentral = nil;
        if (self.onDisconnected) {
            self.onDisconnected(self.ctx);
        }
    }
}

- (void)peripheralManager:(CBPeripheralManager *)peripheral didReceiveWriteRequests:(NSArray<CBATTRequest *> *)requests {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    for (CBATTRequest *req in requests) {
        if ([req.characteristic.UUID isEqual:self.rxCharMut.UUID] && req.value.length > 0) {
            if (self.onRx) {
                self.onRx(self.ctx, (const uint8_t *)req.value.bytes, (size_t)req.value.length);
            }
        }
    }
    if (requests.count > 0) {
        [peripheral respondToRequest:requests[0] withResult:CBATTErrorSuccess];
    }
}

- (void)peripheralManagerIsReadyToUpdateSubscribers:(CBPeripheralManager *)peripheral {
    if (!self.alive || peripheral != self.peripheralMgr) return;
    [self flushTxLocked];
}

#pragma mark - CBCentralManagerDelegate & CBPeripheralDelegate (Sender)

- (void)centralManagerDidUpdateState:(CBCentralManager *)central {
    if (!self.alive || central != self.centralMgr) return;
    switch (central.state) {
        case CBManagerStatePoweredOn: {
            CBUUID *svcUUID = [CBUUID UUIDWithString:kHoloServiceUUID];
            [central scanForPeripheralsWithServices:@[svcUUID]
                                            options:@{ CBCentralManagerScanOptionAllowDuplicatesKey: @YES }];
            break;
        }
        case CBManagerStatePoweredOff:
            [self emitError:@"Turn on Bluetooth to scan for nearby devices"];
            break;
        case CBManagerStateUnauthorized:
            [self emitError:@"Bluetooth permission denied — allow Bluetooth in Settings"];
            break;
        case CBManagerStateUnsupported:
            [self emitError:@"Bluetooth Low Energy is not supported on this device"];
            break;
        default:
            break;
    }
}

- (void)centralManager:(CBCentralManager *)central
 didDiscoverPeripheral:(CBPeripheral *)peripheral
     advertisementData:(NSDictionary<NSString *, id> *)advertisementData
                  RSSI:(NSNumber *)RSSI {
    if (!self.alive || central != self.centralMgr) return;
    NSString *pid = peripheral.identifier.UUIDString;
    if (pid.length == 0) return;
    self.discovered[pid] = peripheral;

    NSString *advName = advertisementData[CBAdvertisementDataLocalNameKey];
    NSString *name = (advName.length > 0) ? advName : (peripheral.name.length > 0 ? peripheral.name : @"Holo Manga");
    int32_t rssi = RSSI ? RSSI.intValue : -70;
    if (rssi == 127) rssi = -70;
    if (self.onPeer) {
        self.onPeer(self.ctx, pid.UTF8String, name.UTF8String, rssi);
    }
}

- (void)centralManager:(CBCentralManager *)central didConnectPeripheral:(CBPeripheral *)peripheral {
    if (!self.alive || peripheral != self.activePeripheral) return;
    CBUUID *svcUUID = [CBUUID UUIDWithString:kHoloServiceUUID];
    [peripheral discoverServices:@[svcUUID]];
}

- (void)centralManager:(CBCentralManager *)central didFailToConnectPeripheral:(CBPeripheral *)peripheral error:(NSError *)error {
    if (!self.alive || peripheral != self.activePeripheral) return;
    [self emitError:[NSString stringWithFormat:@"Bluetooth connection failed: %@", error.localizedDescription ?: @"unknown"]];
}

- (void)centralManager:(CBCentralManager *)central didDisconnectPeripheral:(CBPeripheral *)peripheral error:(NSError *)error {
    if (!self.alive || peripheral != self.activePeripheral) return;
    self.activePeripheral = nil;
    self.remoteRxChar = nil;
    self.remoteTxChar = nil;
    if (self.onDisconnected) {
        self.onDisconnected(self.ctx);
    }
}

- (void)peripheral:(CBPeripheral *)peripheral didDiscoverServices:(NSError *)error {
    if (!self.alive || peripheral != self.activePeripheral) return;
    if (error) {
        [self emitError:[NSString stringWithFormat:@"Bluetooth service discovery failed: %@", error.localizedDescription]];
        return;
    }
    CBUUID *svcUUID = [CBUUID UUIDWithString:kHoloServiceUUID];
    CBUUID *rxUUID = [CBUUID UUIDWithString:kHoloRxCharUUID];
    CBUUID *txUUID = [CBUUID UUIDWithString:kHoloTxCharUUID];
    for (CBService *s in peripheral.services) {
        if ([s.UUID isEqual:svcUUID]) {
            [peripheral discoverCharacteristics:@[rxUUID, txUUID] forService:s];
            return;
        }
    }
    [self emitError:@"Holo Manga Nearby service not found on peer"];
}

- (void)peripheral:(CBPeripheral *)peripheral didDiscoverCharacteristicsForService:(CBService *)service error:(NSError *)error {
    if (!self.alive || peripheral != self.activePeripheral) return;
    if (error) {
        [self emitError:[NSString stringWithFormat:@"Bluetooth characteristic discovery failed: %@", error.localizedDescription]];
        return;
    }
    CBUUID *rxUUID = [CBUUID UUIDWithString:kHoloRxCharUUID];
    CBUUID *txUUID = [CBUUID UUIDWithString:kHoloTxCharUUID];
    for (CBCharacteristic *c in service.characteristics) {
        if ([c.UUID isEqual:rxUUID]) {
            self.remoteRxChar = c;
        } else if ([c.UUID isEqual:txUUID]) {
            self.remoteTxChar = c;
        }
    }
    if (!self.remoteRxChar || !self.remoteTxChar) {
        [self emitError:@"Peer is missing Holo Manga Bluetooth characteristics"];
        return;
    }
    [peripheral setNotifyValue:YES forCharacteristic:self.remoteTxChar];
}

- (void)peripheral:(CBPeripheral *)peripheral
didUpdateNotificationStateForCharacteristic:(CBCharacteristic *)characteristic
             error:(NSError *)error {
    if (!self.alive || peripheral != self.activePeripheral) return;
    if (error) {
        [self emitError:[NSString stringWithFormat:@"Bluetooth notify subscribe failed: %@", error.localizedDescription]];
        return;
    }
    if (!characteristic.isNotifying || self.connectedNotified) return;
    self.connectedNotified = YES;
    NSUInteger maxWrite = [peripheral maximumWriteValueLengthForType:CBCharacteristicWriteWithoutResponse];
    int32_t mtu = (int32_t)maxWrite + 3;
    if (mtu < 23) mtu = 23;
    if (self.onConnected) {
        self.onConnected(self.ctx, mtu);
    }
    [self flushTxLocked];
}

- (void)peripheral:(CBPeripheral *)peripheral
didUpdateValueForCharacteristic:(CBCharacteristic *)characteristic
             error:(NSError *)error {
    if (!self.alive || peripheral != self.activePeripheral || error) return;
    NSData *val = characteristic.value;
    if (val.length > 0 && self.onRx) {
        self.onRx(self.ctx, (const uint8_t *)val.bytes, (size_t)val.length);
    }
}

- (void)peripheralIsReadyToSendWriteWithoutResponse:(CBPeripheral *)peripheral {
    if (!self.alive || peripheral != self.activePeripheral) return;
    [self flushTxLocked];
}

@end

#pragma mark - C Bridge

void *holo_ble_apple_create(
    void *ctx,
    HoloBlePeerFn on_peer,
    HoloBleConnectedFn on_connected,
    HoloBleRxFn on_rx,
    HoloBleErrorFn on_error,
    HoloBleDisconnectedFn on_disconnected
) {
    HoloBleController *ctrl = [[HoloBleController alloc] initWithCtx:ctx
                                                              onPeer:on_peer
                                                         onConnected:on_connected
                                                                onRx:on_rx
                                                             onError:on_error
                                                      onDisconnected:on_disconnected];
    return (__bridge_retained void *)ctrl;
}

void holo_ble_apple_start_receive(void *handle, const char *device_name) {
    if (!handle) return;
    HoloBleController *ctrl = (__bridge HoloBleController *)handle;
    NSString *name = device_name ? [NSString stringWithUTF8String:device_name] : @"Holo Manga";
    [ctrl startReceiveWithName:name];
}

void holo_ble_apple_start_scan(void *handle) {
    if (!handle) return;
    HoloBleController *ctrl = (__bridge HoloBleController *)handle;
    [ctrl startScan];
}

void holo_ble_apple_connect(void *handle, const char *peer_id) {
    if (!handle || !peer_id) return;
    HoloBleController *ctrl = (__bridge HoloBleController *)handle;
    NSString *pid = [NSString stringWithUTF8String:peer_id];
    [ctrl connectPeerId:pid];
}

void holo_ble_apple_send(void *handle, const uint8_t *data, size_t len) {
    if (!handle || !data || len == 0) return;
    HoloBleController *ctrl = (__bridge HoloBleController *)handle;
    NSData *pkt = [NSData dataWithBytes:data length:len];
    [ctrl enqueueSend:pkt];
}

void holo_ble_apple_stop(void *handle) {
    if (!handle) return;
    HoloBleController *ctrl = (__bridge HoloBleController *)handle;
    [ctrl stop];
}

void holo_ble_apple_destroy(void *handle) {
    if (!handle) return;
    HoloBleController *ctrl = (__bridge_transfer HoloBleController *)handle;
    [ctrl shutdown];
}
