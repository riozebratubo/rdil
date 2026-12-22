// DIL platform support: dil::secret on Android (dil/support/dil_secret.h).
//
// AES-256-GCM under a key that lives inside AndroidKeyStore and never leaves
// it. Written in Java rather than as JNI against the same framework classes
// because KeyGenParameterSpec.Builder takes varargs, and ten lines here are
// fifty there. Loaded out of DIL's embedded dex by dil::android::dex_class().
//
// A sealed blob is one byte of IV length, the IV, then the ciphertext with its
// GCM tag -- the IV is the keystore's choice (it refuses a caller-chosen one).
package dil;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import java.security.KeyStore;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

public final class DilSecret
{
    private static final String STORE = "AndroidKeyStore";

    private DilSecret() {}

    private static synchronized SecretKey key(String alias) throws Exception
    {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        if (!store.containsAlias(alias))
        {
            KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
            generator.init(new KeyGenParameterSpec.Builder(alias,
                                   KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                               .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                               .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                               .setKeySize(256)
                               .build());
            generator.generateKey();
        }
        return (SecretKey) store.getKey(alias, null);
    }

    // Null on any failure; the native side reports it as "not sealed".
    public static byte[] seal(String alias, byte[] plain)
    {
        try
        {
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key(alias));
            byte[] iv  = cipher.getIV();
            byte[] out = cipher.doFinal(plain);
            byte[] blob = new byte[1 + iv.length + out.length];
            blob[0] = (byte) iv.length;
            System.arraycopy(iv, 0, blob, 1, iv.length);
            System.arraycopy(out, 0, blob, 1 + iv.length, out.length);
            return blob;
        }
        catch (Throwable e)
        {
            return null;
        }
    }

    public static byte[] open(String alias, byte[] blob)
    {
        try
        {
            if (blob == null || blob.length < 2)
                return null;
            int ivLength = blob[0] & 0xff;
            if (ivLength < 12 || blob.length < 1 + ivLength + 16)
                return null;
            byte[] iv = new byte[ivLength];
            System.arraycopy(blob, 1, iv, 0, ivLength);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key(alias), new GCMParameterSpec(128, iv));
            return cipher.doFinal(blob, 1 + ivLength, blob.length - 1 - ivLength);
        }
        catch (Throwable e)
        {
            return null;
        }
    }
}
