// DIL platform support: dil::bt on Android (dil/bt/dil_bt.h).
//
// The half of Bluetooth that has to be Java. ScanCallback,
// BluetoothGattCallback and BroadcastReceiver are abstract classes, and JNI
// can make no subclass of one, so each is subclassed here and forwards what it
// hears to the native methods dil_bt_android.cpp registers. Everything else
// here is a static the C++ side calls to start or stop something.
//
// Compiled into a dex of its own (not the shared one under
// dil/support/android/dil/) and carried in dil_bt_android.cpp's translation
// unit, so an app that never names dil::bt carries none of it. Loaded out of
// memory by dil::android::dex_class().
//
// The natives only copy what they are given and post it to the frame thread,
// so they may be called from any thread: the binder threads GATT and scan
// callbacks arrive on, the main thread a receiver runs on, or an RFCOMM
// link's own reader.
package dil;

import android.app.Activity;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCallback;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattDescriptor;
import android.bluetooth.BluetoothGattService;
import android.bluetooth.BluetoothManager;
import android.bluetooth.BluetoothSocket;
import android.bluetooth.BluetoothStatusCodes;
import android.bluetooth.le.BluetoothLeScanner;
import android.bluetooth.le.ScanCallback;
import android.bluetooth.le.ScanFilter;
import android.bluetooth.le.ScanRecord;
import android.bluetooth.le.ScanResult;
import android.bluetooth.le.ScanSettings;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.location.LocationManager;
import android.os.Build;
import android.os.ParcelUuid;
import android.util.SparseArray;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.RejectedExecutionException;

public final class DilBluetooth
{
    private DilBluetooth() {}

    // ---- into C++ (registered by dil_bt_android.cpp) --------------------------

    static native void nativePower(int state);
    static native void nativeScanResult(long id, String address, String name, int rssi, boolean connectable,
                                        String[] services, int manufacturerId, byte[] manufacturerData);
    static native void nativeScanFailed(long id, int code);
    static native void nativeFound(long id, String address, String name, int rssi, int type);
    static native void nativeDiscoveryDone(long id);
    static native void nativeGattState(long id, int status, int state);
    static native void nativeGattServices(long id, int status, String[] rows);
    static native void nativeGattResult(long id, int kind, int status, String service, String characteristic,
                                        byte[] value, int number);
    static native void nativeStream(long id, int kind, byte[] data, String message);

    // nativeGattResult's kinds.
    static final int READ = 0, WRITE = 1, NOTIFY = 2, DESCRIPTOR = 3, MTU = 4, RSSI = 5;

    // nativeStream's kinds.
    static final int CONNECTED = 0, DATA = 1, CLOSED = 2;

    // What an operation's start returns: 0 started (the answer comes as a
    // callback), DONE finished already and fine, anything else refused.
    static final int STARTED = 0, NO_CHARACTERISTIC = 1, REFUSED = 2, NO_PERMISSION = 3, DONE = 9;

    static final UUID CCCD = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb");

    // ---- the adapter ------------------------------------------------------------

    static BluetoothAdapter adapter(Context c)
    {
        try
        {
            BluetoothManager m = (BluetoothManager) c.getSystemService(Context.BLUETOOTH_SERVICE);
            return m == null ? null : m.getAdapter();
        }
        catch (Throwable t)
        {
            return null;
        }
    }

    static boolean enabled(BluetoothAdapter a)
    {
        try
        {
            return a.isEnabled();
        }
        catch (Throwable t)
        {
            return false;
        }
    }

    // BluetoothAdapter.STATE_* (10 off, 11 turning on, 12 on, 13 turning off);
    // -1 for no adapter at all.
    public static int power(Context c)
    {
        BluetoothAdapter a = adapter(c);
        if (a == null)
            return -1;
        try
        {
            return a.getState();
        }
        catch (Throwable t)
        {
            return BluetoothAdapter.STATE_OFF;
        }
    }

    public static boolean requestEnable(Activity activity)
    {
        if (adapter(activity) == null)
            return false;
        try
        {
            activity.startActivity(new Intent(BluetoothAdapter.ACTION_REQUEST_ENABLE));
            return true;
        }
        catch (Throwable t)
        {
            return false;
        }
    }

    static void register(Context c, BroadcastReceiver r, IntentFilter f)
    {
        // Every broadcast listened for here is the system's own, which a
        // receiver hears whatever it says; Android 13+ just wants it said.
        if (Build.VERSION.SDK_INT >= 33)
            c.registerReceiver(r, f, Context.RECEIVER_EXPORTED);
        else
            c.registerReceiver(r, f);
    }

    static BroadcastReceiver powerReceiver;

    // Once per process, against the application context, so it outlives any
    // one activity.
    public static synchronized void watchPower(Context c)
    {
        if (powerReceiver != null)
            return;
        powerReceiver = new BroadcastReceiver() {
            @Override
            public void onReceive(Context context, Intent intent)
            {
                nativePower(intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, -1));
            }
        };
        register(c.getApplicationContext(), powerReceiver, new IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED));
    }

    // "address \t type \t name" per paired device.
    public static String[] bonded(Context c)
    {
        BluetoothAdapter a = adapter(c);
        if (a == null)
            return new String[0];
        try
        {
            Set<BluetoothDevice> set = a.getBondedDevices();
            if (set == null)
                return new String[0];
            ArrayList<String> rows = new ArrayList<String>();
            for (BluetoothDevice d : set)
            {
                String name = d.getName();
                rows.add(d.getAddress() + "\t" + d.getType() + "\t" + (name == null ? "" : name));
            }
            return rows.toArray(new String[0]);
        }
        catch (Throwable t)
        {
            return new String[0];
        }
    }

    // Before Android 12 a BLE scan hears nothing while location is off.
    public static boolean locationOff(Context c)
    {
        if (Build.VERSION.SDK_INT >= 31)
            return false;
        try
        {
            LocationManager lm = (LocationManager) c.getSystemService(Context.LOCATION_SERVICE);
            if (lm == null)
                return false;
            if (Build.VERSION.SDK_INT >= 28)
                return !lm.isLocationEnabled();
            return !lm.isProviderEnabled(LocationManager.GPS_PROVIDER) &&
                   !lm.isProviderEnabled(LocationManager.NETWORK_PROVIDER);
        }
        catch (Throwable t)
        {
            return false;
        }
    }

    // ---- BLE scanning -----------------------------------------------------------

    // The callback (hand it back to stopScan), or a String saying why not.
    // every: hand on every advert; otherwise one per device, and again only
    // when it says something new (ScanOptions::every_advert in dil_bt.h).
    public static Object startScan(Context c, final long id, String[] services, int mode, boolean every)
    {
        BluetoothAdapter a = adapter(c);
        if (a == null)
            return "no bluetooth";
        if (!enabled(a))
            return "bluetooth is off";
        BluetoothLeScanner scanner;
        try
        {
            scanner = a.getBluetoothLeScanner();
        }
        catch (Throwable t)
        {
            return "no permission";
        }
        if (scanner == null)
            return "bluetooth is off";

        List<ScanFilter> filters = null;
        if (services != null && services.length > 0)
        {
            filters = new ArrayList<ScanFilter>();
            for (String u : services)
            {
                try
                {
                    filters.add(new ScanFilter.Builder().setServiceUuid(ParcelUuid.fromString(u)).build());
                }
                catch (IllegalArgumentException e)
                {
                    return "not a UUID: " + u;
                }
            }
        }
        ScanSettings settings = new ScanSettings.Builder().setScanMode(mode).build();

        final HashMap<String, String> seen = every ? null : new HashMap<String, String>();
        ScanCallback cb = new ScanCallback() {
            @Override
            public void onScanResult(int type, ScanResult r)
            {
                report(id, r, seen);
            }

            @Override
            public void onBatchScanResults(List<ScanResult> results)
            {
                for (ScanResult r : results)
                    report(id, r, seen);
            }

            @Override
            public void onScanFailed(int code)
            {
                nativeScanFailed(id, code);
            }
        };
        try
        {
            scanner.startScan(filters, settings, cb);
        }
        catch (SecurityException e)
        {
            return "no permission";
        }
        catch (Throwable t)
        {
            return "could not scan: " + t;
        }
        return cb;
    }

    // seen: what each address said last, when only news is handed on. A
    // device repeats its advert many times a second; each one handed on was a
    // frame of the app's, so a repeat stops here, before JNI.
    static void report(long id, ScanResult r, HashMap<String, String> seen)
    {
        BluetoothDevice d   = r.getDevice();
        ScanRecord      rec = r.getScanRecord();
        String name = rec != null ? rec.getDeviceName() : null;
        if (name == null)
        {
            try
            {
                name = d.getName();
            }
            catch (Throwable t)
            {
                name = null;
            }
        }
        String[] uuids = new String[0];
        int      mfr   = -1;
        byte[]   data  = null;
        if (rec != null)
        {
            List<ParcelUuid> us = rec.getServiceUuids();
            if (us != null)
            {
                uuids = new String[us.size()];
                for (int i = 0; i < us.size(); ++i)
                    uuids[i] = us.get(i).toString();
            }
            SparseArray<byte[]> m = rec.getManufacturerSpecificData();
            if (m != null && m.size() > 0)
            {
                mfr  = m.keyAt(0);
                data = m.valueAt(0);
            }
        }
        boolean connectable = Build.VERSION.SDK_INT >= 26 ? r.isConnectable() : true;
        if (seen != null)
        {
            // The rule: a device's manufacturer data and signal strength are
            // updated in place, not news -- phones and earbuds turn theirs
            // over all the time.
            StringBuilder sig = new StringBuilder();
            sig.append(name).append('|').append(connectable);
            for (String u : uuids)
                sig.append('|').append(u);
            String now = sig.toString();
            synchronized (seen)
            {
                if (now.equals(seen.get(d.getAddress())))
                    return;
                seen.put(d.getAddress(), now);
            }
        }
        nativeScanResult(id, d.getAddress(), name, r.getRssi(), connectable, uuids, mfr, data);
    }

    public static void stopScan(Context c, Object cb)
    {
        BluetoothAdapter a = adapter(c);
        if (a == null || cb == null)
            return;
        try
        {
            BluetoothLeScanner scanner = a.getBluetoothLeScanner();
            if (scanner != null)
                scanner.stopScan((ScanCallback) cb);
        }
        catch (Throwable t)
        {
            // Bluetooth went off under it, which stopped it anyway.
        }
    }

    // ---- Classic discovery ------------------------------------------------------

    public static Object startDiscovery(Context c, final long id)
    {
        final BluetoothAdapter a = adapter(c);
        if (a == null)
            return "no bluetooth";
        if (!enabled(a))
            return "bluetooth is off";
        final Context app = c.getApplicationContext();

        BroadcastReceiver r = new BroadcastReceiver() {
            // A finish broadcast left over from a discovery that was running
            // before this one started is not this one's.
            boolean started;

            @Override
            public void onReceive(Context context, Intent intent)
            {
                String action = intent.getAction();
                if (BluetoothDevice.ACTION_FOUND.equals(action))
                {
                    BluetoothDevice d = intent.getParcelableExtra(BluetoothDevice.EXTRA_DEVICE);
                    if (d == null)
                        return;
                    String name = intent.getStringExtra(BluetoothDevice.EXTRA_NAME);
                    int    type = 0;
                    try
                    {
                        if (name == null)
                            name = d.getName();
                        type = d.getType();
                    }
                    catch (Throwable t)
                    {
                        // no permission for the name: the address is enough
                    }
                    short rssi = intent.getShortExtra(BluetoothDevice.EXTRA_RSSI, (short) 0);
                    nativeFound(id, d.getAddress(), name, rssi, type);
                }
                else if (BluetoothAdapter.ACTION_DISCOVERY_STARTED.equals(action))
                {
                    started = true;
                }
                else if (BluetoothAdapter.ACTION_DISCOVERY_FINISHED.equals(action))
                {
                    if (started)
                        nativeDiscoveryDone(id);
                }
            }
        };
        IntentFilter f = new IntentFilter();
        f.addAction(BluetoothDevice.ACTION_FOUND);
        f.addAction(BluetoothAdapter.ACTION_DISCOVERY_STARTED);
        f.addAction(BluetoothAdapter.ACTION_DISCOVERY_FINISHED);
        register(app, r, f);

        boolean ok;
        try
        {
            if (a.isDiscovering())
                a.cancelDiscovery();
            ok = a.startDiscovery();
        }
        catch (SecurityException e)
        {
            unregister(app, r);
            return "no permission";
        }
        if (!ok)
        {
            unregister(app, r);
            return "could not start discovery";
        }
        return r;
    }

    static void unregister(Context c, BroadcastReceiver r)
    {
        try
        {
            c.unregisterReceiver(r);
        }
        catch (Throwable t)
        {
            // not registered
        }
    }

    public static void stopDiscovery(Context c, Object r)
    {
        BluetoothAdapter a = adapter(c);
        try
        {
            if (a != null)
                a.cancelDiscovery();
        }
        catch (Throwable t)
        {
            // no permission to cancel: it ends on its own
        }
        if (r != null)
            unregister(c.getApplicationContext(), (BroadcastReceiver) r);
    }

    // ---- GATT -------------------------------------------------------------------

    static final class Gatt extends BluetoothGattCallback
    {
        final long             id;
        volatile BluetoothGatt gatt;

        Gatt(long id)
        {
            this.id = id;
        }

        @Override
        public void onConnectionStateChange(BluetoothGatt g, int status, int state)
        {
            nativeGattState(id, status, state);
        }

        @Override
        public void onServicesDiscovered(BluetoothGatt g, int status)
        {
            ArrayList<String> rows = new ArrayList<String>();
            if (status == BluetoothGatt.GATT_SUCCESS)
            {
                for (BluetoothGattService s : g.getServices())
                {
                    rows.add(s.getUuid() + "\t\t0");
                    for (BluetoothGattCharacteristic ch : s.getCharacteristics())
                        rows.add(s.getUuid() + "\t" + ch.getUuid() + "\t" + ch.getProperties());
                }
            }
            nativeGattServices(id, status, rows.toArray(new String[0]));
        }

        // Android 13 added overloads that carry the value, and calls those; the
        // old ones read it off the characteristic, which a second notification
        // can overwrite before it is read. Each old one answers only where it
        // is the one the system calls.
        @Override
        @SuppressWarnings("deprecation")
        public void onCharacteristicRead(BluetoothGatt g, BluetoothGattCharacteristic c, int status)
        {
            if (Build.VERSION.SDK_INT < 33)
                result(READ, status, c, c.getValue());
        }

        @Override
        public void onCharacteristicRead(BluetoothGatt g, BluetoothGattCharacteristic c, byte[] value, int status)
        {
            result(READ, status, c, value);
        }

        @Override
        public void onCharacteristicWrite(BluetoothGatt g, BluetoothGattCharacteristic c, int status)
        {
            result(WRITE, status, c, null);
        }

        @Override
        @SuppressWarnings("deprecation")
        public void onCharacteristicChanged(BluetoothGatt g, BluetoothGattCharacteristic c)
        {
            if (Build.VERSION.SDK_INT < 33)
                result(NOTIFY, 0, c, c.getValue());
        }

        @Override
        public void onCharacteristicChanged(BluetoothGatt g, BluetoothGattCharacteristic c, byte[] value)
        {
            result(NOTIFY, 0, c, value);
        }

        @Override
        public void onDescriptorWrite(BluetoothGatt g, BluetoothGattDescriptor d, int status)
        {
            result(DESCRIPTOR, status, d.getCharacteristic(), null);
        }

        @Override
        public void onMtuChanged(BluetoothGatt g, int mtu, int status)
        {
            nativeGattResult(id, MTU, status, null, null, null, mtu);
        }

        @Override
        public void onReadRemoteRssi(BluetoothGatt g, int rssi, int status)
        {
            nativeGattResult(id, RSSI, status, null, null, null, rssi);
        }

        void result(int kind, int status, BluetoothGattCharacteristic c, byte[] value)
        {
            nativeGattResult(id, kind, status, c.getService().getUuid().toString(), c.getUuid().toString(), value,
                             0);
        }
    }

    // The Gatt (hand it to every call below), or a String saying why not.
    public static Object gattConnect(Context c, long id, String address, boolean autoConnect)
    {
        BluetoothAdapter a = adapter(c);
        if (a == null)
            return "no bluetooth";
        if (!enabled(a))
            return "bluetooth is off";
        if (!BluetoothAdapter.checkBluetoothAddress(address))
            return "not a Bluetooth address: " + address;
        Gatt g = new Gatt(id);
        try
        {
            BluetoothDevice d  = a.getRemoteDevice(address);
            BluetoothGatt   bg = d.connectGatt(c.getApplicationContext(), autoConnect, g,
                                               BluetoothDevice.TRANSPORT_LE);
            if (bg == null)
                return "could not connect";
            g.gatt = bg;
        }
        catch (SecurityException e)
        {
            return "no permission";
        }
        catch (Throwable t)
        {
            return "could not connect: " + t;
        }
        return g;
    }

    static BluetoothGattCharacteristic find(Gatt g, String service, String characteristic)
    {
        BluetoothGatt bg = g.gatt;
        if (bg == null)
            return null;
        try
        {
            BluetoothGattService s = bg.getService(UUID.fromString(service));
            return s == null ? null : s.getCharacteristic(UUID.fromString(characteristic));
        }
        catch (IllegalArgumentException e)
        {
            return null;
        }
    }

    public static int discover(Object o)
    {
        Gatt g = (Gatt) o;
        try
        {
            return g.gatt != null && g.gatt.discoverServices() ? STARTED : REFUSED;
        }
        catch (SecurityException e)
        {
            return NO_PERMISSION;
        }
    }

    public static int read(Object o, String service, String characteristic)
    {
        Gatt                        g = (Gatt) o;
        BluetoothGattCharacteristic c = find(g, service, characteristic);
        if (c == null)
            return NO_CHARACTERISTIC;
        try
        {
            return g.gatt.readCharacteristic(c) ? STARTED : REFUSED;
        }
        catch (SecurityException e)
        {
            return NO_PERMISSION;
        }
    }

    // `type` is BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT (2) or
    // WRITE_TYPE_NO_RESPONSE (1). Android answers both with
    // onCharacteristicWrite, the second once the packet is queued.
    @SuppressWarnings("deprecation")
    public static int write(Object o, String service, String characteristic, byte[] value, int type)
    {
        Gatt                        g = (Gatt) o;
        BluetoothGattCharacteristic c = find(g, service, characteristic);
        if (c == null)
            return NO_CHARACTERISTIC;
        try
        {
            if (Build.VERSION.SDK_INT >= 33)
                return g.gatt.writeCharacteristic(c, value, type) == BluetoothStatusCodes.SUCCESS ? STARTED : REFUSED;
            c.setWriteType(type);
            c.setValue(value);
            return g.gatt.writeCharacteristic(c) ? STARTED : REFUSED;
        }
        catch (SecurityException e)
        {
            return NO_PERMISSION;
        }
    }

    // Notifications when the characteristic has them, else indications: the
    // local switch, then the device's own (the CCCD). A characteristic with
    // no CCCD is switched locally only, and that is the whole of it.
    @SuppressWarnings("deprecation")
    public static int subscribe(Object o, String service, String characteristic, boolean on)
    {
        Gatt                        g = (Gatt) o;
        BluetoothGattCharacteristic c = find(g, service, characteristic);
        if (c == null)
            return NO_CHARACTERISTIC;
        try
        {
            if (!g.gatt.setCharacteristicNotification(c, on))
                return REFUSED;
            BluetoothGattDescriptor d = c.getDescriptor(CCCD);
            if (d == null)
                return DONE;
            byte[] v = !on ? BluetoothGattDescriptor.DISABLE_NOTIFICATION_VALUE
                     : (c.getProperties() & BluetoothGattCharacteristic.PROPERTY_NOTIFY) != 0
                           ? BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                           : BluetoothGattDescriptor.ENABLE_INDICATION_VALUE;
            if (Build.VERSION.SDK_INT >= 33)
                return g.gatt.writeDescriptor(d, v) == BluetoothStatusCodes.SUCCESS ? STARTED : REFUSED;
            d.setValue(v);
            return g.gatt.writeDescriptor(d) ? STARTED : REFUSED;
        }
        catch (SecurityException e)
        {
            return NO_PERMISSION;
        }
    }

    public static int requestMtu(Object o, int mtu)
    {
        Gatt g = (Gatt) o;
        try
        {
            return g.gatt != null && g.gatt.requestMtu(mtu) ? STARTED : REFUSED;
        }
        catch (SecurityException e)
        {
            return NO_PERMISSION;
        }
    }

    public static int readRssi(Object o)
    {
        Gatt g = (Gatt) o;
        try
        {
            return g.gatt != null && g.gatt.readRemoteRssi() ? STARTED : REFUSED;
        }
        catch (SecurityException e)
        {
            return NO_PERMISSION;
        }
    }

    // Disconnects and lets the system's connection go: close() also stops the
    // callbacks, so nothing is heard after it.
    public static void gattClose(Object o)
    {
        BluetoothGatt bg = ((Gatt) o).gatt;
        if (bg == null)
            return;
        try
        {
            bg.disconnect();
        }
        catch (Throwable t)
        {
            // gone already
        }
        try
        {
            bg.close();
        }
        catch (Throwable t)
        {
            // gone already
        }
    }

    // ---- RFCOMM -----------------------------------------------------------------

    static final class Link implements Runnable
    {
        final long             id;
        final BluetoothAdapter adapter;
        final String           address;
        final UUID             uuid;
        final boolean          secure;
        final ExecutorService  writer = Executors.newSingleThreadExecutor();
        volatile BluetoothSocket sock;
        volatile boolean         closed;

        Link(long id, BluetoothAdapter adapter, String address, UUID uuid, boolean secure)
        {
            this.id      = id;
            this.adapter = adapter;
            this.address = address;
            this.uuid    = uuid;
            this.secure  = secure;
        }

        // The link's own thread: connect -- which blocks, and may show the
        // system's pairing dialog -- then read until it ends.
        @Override
        public void run()
        {
            try
            {
                try
                {
                    adapter.cancelDiscovery();   // discovery slows a connect to a crawl
                }
                catch (Throwable t)
                {
                    // not discovering, or not allowed to say
                }
                BluetoothDevice d = adapter.getRemoteDevice(address);
                BluetoothSocket s = secure ? d.createRfcommSocketToServiceRecord(uuid)
                                           : d.createInsecureRfcommSocketToServiceRecord(uuid);
                sock = s;
                if (closed)
                    return;
                s.connect();
                if (closed)
                    return;
                nativeStream(id, CONNECTED, null, null);

                InputStream in  = s.getInputStream();
                byte[]      buf = new byte[4096];
                for (;;)
                {
                    int n = in.read(buf);
                    if (n < 0)
                    {
                        if (!closed)
                            nativeStream(id, CLOSED, null, "");
                        return;
                    }
                    if (n > 0)
                        nativeStream(id, DATA, Arrays.copyOf(buf, n), null);
                }
            }
            catch (SecurityException e)
            {
                if (!closed)
                    nativeStream(id, CLOSED, null, "no permission");
            }
            catch (IOException e)
            {
                if (!closed)
                    nativeStream(id, CLOSED, null, e.getMessage() == null ? "i/o error" : e.getMessage());
            }
            catch (Throwable t)
            {
                if (!closed)
                    nativeStream(id, CLOSED, null, String.valueOf(t));
            }
            finally
            {
                shut();
            }
        }

        void closeSocket()
        {
            BluetoothSocket s = sock;
            if (s == null)
                return;
            try
            {
                s.close();   // also what unblocks a connect() or a read()
            }
            catch (IOException e)
            {
                // closed already
            }
        }

        void shut()
        {
            closeSocket();
            writer.shutdownNow();
        }
    }

    // The Link (hand it to rfcommSend/rfcommClose), or a String saying why not.
    public static Object rfcommConnect(Context c, long id, String address, String uuid, boolean secure)
    {
        BluetoothAdapter a = adapter(c);
        if (a == null)
            return "no bluetooth";
        if (!enabled(a))
            return "bluetooth is off";
        if (!BluetoothAdapter.checkBluetoothAddress(address))
            return "not a Bluetooth address: " + address;
        UUID u;
        try
        {
            u = UUID.fromString(uuid);
        }
        catch (IllegalArgumentException e)
        {
            return "not a UUID: " + uuid;
        }
        Link l = new Link(id, a, address, u, secure);
        Thread t = new Thread(l, "dil-rfcomm");
        t.setDaemon(true);
        t.start();
        return l;
    }

    // In order, on the link's writer thread; a write that fails closes the
    // socket, and the reader reports why.
    public static void rfcommSend(Object o, final byte[] data)
    {
        final Link l = (Link) o;
        try
        {
            l.writer.execute(new Runnable() {
                @Override
                public void run()
                {
                    try
                    {
                        BluetoothSocket s = l.sock;
                        if (s == null)
                            return;
                        OutputStream out = s.getOutputStream();
                        out.write(data);
                        out.flush();
                    }
                    catch (IOException e)
                    {
                        l.closeSocket();
                    }
                }
            });
        }
        catch (RejectedExecutionException e)
        {
            // closed
        }
    }

    public static void rfcommClose(Object o)
    {
        Link l   = (Link) o;
        l.closed = true;
        l.shut();
    }
}
