package eu.qrobotics.axon;

import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.Intent;
import android.database.Cursor;
import android.hardware.usb.UsbConstants;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbEndpoint;
import android.hardware.usb.UsbInterface;
import android.hardware.usb.UsbManager;
import android.net.Uri;
import android.os.Build;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.concurrent.CountDownLatch;

/**
 * The Java side of the Rust app. The program itself is native (loaded as libaxon_gui.so); this class only does what Android
 * lets Java do: talk to the USB programmer and show the system file pickers. The Rust code calls these methods through JNI
 * from its own thread, so the ones that wait for the user (pickFile, saveFile) block that thread, never Android's UI thread.
 */
public class AxonActivity extends NativeActivity {
    private static final String ACTION_USB_PERMISSION = "eu.qrobotics.axon.USB_PERMISSION";
    private static final int REQUEST_PICK = 4101;
    private static final int REQUEST_SAVE = 4102;
    private static final int PROGRAMMER_PID = 0x13AA;

    /** The running activity. The Rust code finds it here (the context it is given is the Application, not this activity). */
    public static volatile AxonActivity instance;

    @Override
    protected void onCreate(android.os.Bundle savedInstanceState) {
        instance = this; // before the native code starts
        super.onCreate(savedInstanceState);
    }

    @Override
    protected void onDestroy() {
        if (instance == this) instance = null;
        super.onDestroy();
    }

    private UsbManager usb;
    private UsbDevice device;
    private UsbDeviceConnection connection;
    private UsbInterface iface;
    private UsbEndpoint endpointIn;
    private UsbEndpoint endpointOut;
    private boolean permissionAsked;
    private String usbError = "";

    // ---- USB ------------------------------------------------------------------------------------------------------

    /** "vid:product" (vid in hex) of the programmer that is plugged in, or "" if none. */
    public synchronized String usbFind() {
        if (usb == null) usb = (UsbManager) getSystemService(USB_SERVICE);
        UsbDevice found = null;
        for (UsbDevice d : usb.getDeviceList().values()) {
            if (d.getProductId() == PROGRAMMER_PID && (d.getVendorId() == 0x0473 || d.getVendorId() == 0x0471)) {
                // the v2 programmer first if both are plugged in
                if (found == null || d.getVendorId() == 0x0473) found = d;
            }
        }
        if (found == null) {
            device = null;
            return "";
        }
        if (device == null || !device.equals(found)) permissionAsked = false;
        device = found;
        String name = found.getProductName();
        return String.format("%04x:%s", found.getVendorId(), name == null ? "programmer" : name);
    }

    /** 0 = open, 1 = no device, 2 = waiting for the user's permission, 3 = failed (see usbError). */
    public synchronized int usbOpen() {
        if (connection != null) return 0;
        if (device == null && usbFind().isEmpty()) return 1;
        if (!usb.hasPermission(device)) {
            if (!permissionAsked) {
                permissionAsked = true;
                Intent intent = new Intent(ACTION_USB_PERMISSION).setPackage(getPackageName());
                int flags = Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0;
                usb.requestPermission(device, PendingIntent.getBroadcast(this, 0, intent, flags));
            }
            return 2;
        }
        UsbDeviceConnection c = usb.openDevice(device);
        if (c == null) {
            usbError = "Android refused to open the device.";
            return 3;
        }
        // The HID interface (class 3); fall back to the first one.
        UsbInterface chosen = null;
        for (int i = 0; i < device.getInterfaceCount(); i++) {
            UsbInterface candidate = device.getInterface(i);
            if (candidate.getInterfaceClass() == UsbConstants.USB_CLASS_HID) {
                chosen = candidate;
                break;
            }
        }
        if (chosen == null && device.getInterfaceCount() > 0) chosen = device.getInterface(0);
        if (chosen == null || !c.claimInterface(chosen, true)) {
            c.close();
            usbError = "Could not claim the programmer's USB interface.";
            return 3;
        }
        endpointIn = null;
        endpointOut = null;
        for (int i = 0; i < chosen.getEndpointCount(); i++) {
            UsbEndpoint e = chosen.getEndpoint(i);
            if (e.getType() != UsbConstants.USB_ENDPOINT_XFER_INT) continue;
            if (e.getDirection() == UsbConstants.USB_DIR_IN) endpointIn = e;
            else endpointOut = e;
        }
        if (endpointIn == null) {
            c.releaseInterface(chosen);
            c.close();
            usbError = "The programmer has no interrupt IN endpoint.";
            return 3;
        }
        iface = chosen;
        connection = c;
        return 0;
    }

    public String usbError() {
        return usbError;
    }

    /** Sends one report (report ID first). Returns the number of bytes sent, or -1. */
    public synchronized int usbWrite(byte[] frame) {
        UsbDeviceConnection c = connection;
        if (c == null || frame.length == 0) return -1;
        if (endpointOut != null) {
            return c.bulkTransfer(endpointOut, frame, frame.length, 1000);
        }
        // No OUT endpoint: send it as a SET_REPORT (output) control request, without the report ID byte.
        int n = c.controlTransfer(0x21, 0x09, (2 << 8) | (frame[0] & 0xFF), iface.getId(), frame, 1, frame.length - 1, 1000);
        return n < 0 ? -1 : n + 1;
    }

    /** Reads one report into buf. Returns the byte count, 0 on timeout, -1 if the device is gone. */
    public int usbRead(byte[] buf, int timeoutMs) {
        UsbDeviceConnection c = connection;
        UsbEndpoint in = endpointIn;
        if (c == null || in == null) return -1;
        int n = c.bulkTransfer(in, buf, buf.length, timeoutMs);
        if (n >= 0) return n;
        UsbDevice d = device;
        if (d != null && usb.getDeviceList().containsValue(d)) return 0; // just a timeout
        return -1;
    }

    public synchronized void usbClose() {
        if (connection != null) {
            if (iface != null) connection.releaseInterface(iface);
            connection.close();
        }
        connection = null;
        iface = null;
        endpointIn = null;
        endpointOut = null;
    }

    // ---- system bars ---------------------------------------------------------------------------------------------

    private int bar(boolean top) {
        android.view.WindowInsets insets = getWindow().getDecorView().getRootWindowInsets();
        int value = 0;
        if (insets != null) {
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets bars = insets.getInsets(android.view.WindowInsets.Type.systemBars() | android.view.WindowInsets.Type.displayCutout());
                value = top ? bars.top : bars.bottom;
            } else {
                value = top ? insets.getSystemWindowInsetTop() : insets.getSystemWindowInsetBottom();
            }
        }
        if (value == 0 && top) {
            // The window is not attached yet, or reports nothing: fall back to the status bar's size from the resources.
            int id = getResources().getIdentifier("status_bar_height", "dimen", "android");
            if (id > 0) value = getResources().getDimensionPixelSize(id);
        }
        return value;
    }

    /** Height in pixels of the status bar (or cutout) that covers the top of the window. */
    public int insetTop() {
        return bar(true);
    }

    /** Height in pixels of the navigation / gesture bar that covers the bottom of the window. */
    public int insetBottom() {
        return bar(false);
    }

    // ---- typing ---------------------------------------------------------------------------------------------------
    // egui cannot open Android's keyboard, so a text box or number the user taps is edited in a system dialog instead.

    private volatile String typed;

    /** Shows a dialog with a text box (and the keyboard) and waits. Returns the new text, or null if cancelled. */
    public String promptText(String title, String initial, boolean multiline, boolean numeric) {
        typed = null;
        final CountDownLatch done = new CountDownLatch(1);
        runOnUiThread(() -> {
            final android.widget.EditText box = new android.widget.EditText(this);
            box.setText(initial);
            if (numeric) {
                box.setInputType(android.text.InputType.TYPE_CLASS_NUMBER | android.text.InputType.TYPE_NUMBER_FLAG_DECIMAL | android.text.InputType.TYPE_NUMBER_FLAG_SIGNED);
            } else if (multiline) {
                box.setInputType(android.text.InputType.TYPE_CLASS_TEXT | android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE | android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
                box.setMinLines(4);
                box.setGravity(android.view.Gravity.TOP);
            } else {
                box.setInputType(android.text.InputType.TYPE_CLASS_TEXT);
                box.setSingleLine(true);
            }
            box.setSelection(box.getText().length());
            android.app.AlertDialog dialog = new android.app.AlertDialog.Builder(this)
                .setTitle(title)
                .setView(box)
                .setPositiveButton("OK", (d, w) -> typed = box.getText().toString())
                .setNegativeButton("Cancel", null)
                .setOnDismissListener(d -> done.countDown())
                .create();
            dialog.getWindow().setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE);
            dialog.show();
            box.requestFocus();
        });
        try {
            done.await();
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
        return typed;
    }

    // ---- files ----------------------------------------------------------------------------------------------------

    public String dataDir() {
        return getFilesDir().getAbsolutePath();
    }

    public String cacheDirPath() {
        return getCacheDir().getAbsolutePath();
    }

    private CountDownLatch waiting;
    private volatile String pickedPath;
    private volatile String savedName;
    private volatile String stagedToSave;
    private volatile String suggestedName;

    /** Shows the system file picker and waits. Returns the path of a copy of the chosen file in the cache folder, or null. */
    public String pickFile() {
        pickedPath = null;
        waiting = new CountDownLatch(1);
        runOnUiThread(() -> {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*");
            startActivityForResult(intent, REQUEST_PICK);
        });
        await();
        return pickedPath;
    }

    /** Shows the system "save as" picker and copies the staged file to the chosen place. Returns its name, or null. */
    public String saveFile(String stagedPath, String displayName) {
        savedName = null;
        stagedToSave = stagedPath;
        suggestedName = displayName;
        waiting = new CountDownLatch(1);
        runOnUiThread(() -> {
            Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/octet-stream").putExtra(Intent.EXTRA_TITLE, suggestedName);
            startActivityForResult(intent, REQUEST_SAVE);
        });
        await();
        return savedName;
    }

    private void await() {
        try {
            waiting.await();
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        try {
            if (resultCode == RESULT_OK && data != null && data.getData() != null) {
                Uri uri = data.getData();
                if (requestCode == REQUEST_PICK) copyIn(uri);
                else if (requestCode == REQUEST_SAVE) copyOut(uri);
            }
        } catch (Exception e) {
            pickedPath = null;
            savedName = null;
        } finally {
            if ((requestCode == REQUEST_PICK || requestCode == REQUEST_SAVE) && waiting != null) waiting.countDown();
        }
    }

    private void copyIn(Uri uri) throws Exception {
        String name = "picked";
        try (Cursor cursor = getContentResolver().query(uri, null, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (column >= 0 && cursor.getString(column) != null) name = cursor.getString(column);
            }
        }
        name = name.replaceAll("[^A-Za-z0-9._ -]", "_");
        File dir = new File(getCacheDir(), "picked");
        dir.mkdirs();
        File out = new File(dir, name);
        try (InputStream in = getContentResolver().openInputStream(uri); OutputStream os = new FileOutputStream(out)) {
            byte[] buffer = new byte[16384];
            int n;
            while ((n = in.read(buffer)) > 0) os.write(buffer, 0, n);
        }
        pickedPath = out.getAbsolutePath();
    }

    private void copyOut(Uri uri) throws Exception {
        try (InputStream in = new FileInputStream(stagedToSave); OutputStream os = getContentResolver().openOutputStream(uri)) {
            byte[] buffer = new byte[16384];
            int n;
            while ((n = in.read(buffer)) > 0) os.write(buffer, 0, n);
        }
        savedName = suggestedName;
    }
}
