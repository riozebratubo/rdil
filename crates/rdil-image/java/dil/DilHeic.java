package dil;

import android.graphics.Bitmap;
import android.graphics.ColorSpace;
import android.graphics.ImageDecoder;
import android.os.Build;

import java.nio.ByteBuffer;

/**
 * HEIC for DIL (dil/runtime/dil_heic_android.cpp): Android decodes it, DIL reads the
 * pixels. Embedded in libmain.so as a dex of its own, built only for an app that asks
 * for IMAGE_HEIC.
 *
 * The bitmap comes back in software memory, in sRGB (an iPhone's Display P3 photo is
 * converted, as DIL draws everything as sRGB), with straight rather than premultiplied
 * alpha, rotated and mirrored as the file says -- ImageDecoder does that much itself.
 */
public final class DilHeic {
    private DilHeic() {}

    /** The picture, or null when it does not decode (or this is older than Android 9). */
    public static Bitmap decode(byte[] data) {
        if (Build.VERSION.SDK_INT < 28) {
            return null;
        }
        try {
            return Api28.decode(data);
        } catch (Throwable t) {
            return null;
        }
    }

    // ImageDecoder is Android 9's: kept in a class of its own, which an older phone
    // never loads.
    private static final class Api28 {
        static Bitmap decode(byte[] data) throws java.io.IOException {
            ImageDecoder.Source src = ImageDecoder.createSource(ByteBuffer.wrap(data));
            Bitmap bmp = ImageDecoder.decodeBitmap(src, new ImageDecoder.OnHeaderDecodedListener() {
                @Override
                public void onHeaderDecoded(ImageDecoder d, ImageDecoder.ImageInfo info, ImageDecoder.Source s) {
                    d.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
                    d.setUnpremultipliedRequired(true);
                    d.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB));
                }
            });
            if (bmp.getConfig() != Bitmap.Config.ARGB_8888) {
                // A deep picture comes back half-float or 10-bit: eight bits a channel is what DIL reads.
                Bitmap eight = bmp.copy(Bitmap.Config.ARGB_8888, false);
                bmp.recycle();
                bmp = eight;
            }
            return bmp;
        }
    }
}
