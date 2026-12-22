// DIL platform support: certificate pins checked inside the TLS handshake.
//
// dil::net's Tls::pins used to be compared once the handshake was over. For a
// request with a body that is too late on Android: getOutputStream() writes
// the request headers -- an Authorization, a Cookie -- as part of opening the
// stream, so a server that was about to be refused had already been told them.
// A trust manager is the one place java.net lets a certificate be refused
// before anything is written, and a trust manager has to be a class; so it is
// one here, carried in the same embedded dex as DilTrustAll and loaded by
// dil::android::dex_class().
//
// What it trusts first is what the request asked for -- the system's store, a
// CA of the request's own, or nothing at all when verification is off (the
// trust-on-first-use pairing) -- and then the leaf must match a pin besides.
// The pins are spelled as dil_net_android.cpp spells them:
//
//     "sha256/<base64 of SHA-256 of the SubjectPublicKeyInfo>"
//     "cert-sha256/<base64 of SHA-256 of the whole certificate>"
//
// One socket factory per distinct (pins, verify, CA): java.net pools
// connections by socket factory, so a second request with the same pins
// reuses the first one's connection, and never one that another request's
// factory made.
package dil;

import android.util.Base64;

import java.io.ByteArrayInputStream;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.security.cert.Certificate;
import java.security.cert.CertificateException;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.util.HashMap;

import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.TrustManager;
import javax.net.ssl.TrustManagerFactory;
import javax.net.ssl.X509TrustManager;

public final class DilPinning implements X509TrustManager
{
    private static final HashMap<String, SSLSocketFactory> FACTORIES = new HashMap<>();

    private final String[] pins;
    private final X509TrustManager inner;   // null: verification is off

    private DilPinning(String[] pins, X509TrustManager inner)
    {
        this.pins  = pins;
        this.inner = inner;
    }

    // The factory for these pins. `verify` false trusts any chain and leaves
    // the pins as the only check; `caPem`, when not empty, is trusted instead
    // of the system's store.
    public static synchronized SSLSocketFactory socketFactory(String[] pins, boolean verify, String caPem)
        throws Exception
    {
        StringBuilder key = new StringBuilder();
        key.append(verify ? 'v' : 'n').append('\n');
        for (String p : pins)
            key.append(p).append('\n');
        key.append(caPem == null ? "" : caPem);
        final String k = key.toString();

        SSLSocketFactory factory = FACTORIES.get(k);
        if (factory != null)
            return factory;

        X509TrustManager inner = null;
        if (verify)
        {
            TrustManagerFactory tmf = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm());
            if (caPem != null && !caPem.isEmpty())
            {
                KeyStore store = KeyStore.getInstance(KeyStore.getDefaultType());
                store.load(null, null);
                CertificateFactory cf = CertificateFactory.getInstance("X.509");
                int i = 0;
                for (Certificate c : cf.generateCertificates(new ByteArrayInputStream(caPem.getBytes("UTF-8"))))
                    store.setCertificateEntry("ca" + (i++), c);
                if (i == 0)
                    throw new CertificateException("no certificate could be read out of tls.ca_pem");
                tmf.init(store);
            }
            else
            {
                tmf.init((KeyStore) null);
            }
            for (TrustManager tm : tmf.getTrustManagers())
                if (tm instanceof X509TrustManager)
                {
                    inner = (X509TrustManager) tm;
                    break;
                }
            if (inner == null)
                throw new CertificateException("the platform has no X.509 trust manager");
        }

        SSLContext context = SSLContext.getInstance("TLS");
        context.init(null, new TrustManager[] { new DilPinning(pins.clone(), inner) }, null);
        factory = context.getSocketFactory();
        FACTORIES.put(k, factory);
        return factory;
    }

    private static String hash(byte[] bytes) throws Exception
    {
        byte[] d = MessageDigest.getInstance("SHA-256").digest(bytes);
        return Base64.encodeToString(d, Base64.NO_WRAP);
    }

    @Override
    public void checkClientTrusted(X509Certificate[] chain, String authType) throws CertificateException
    {
        throw new CertificateException("DIL does not accept client connections");
    }

    @Override
    public void checkServerTrusted(X509Certificate[] chain, String authType) throws CertificateException
    {
        if (inner != null)
            inner.checkServerTrusted(chain, authType);
        if (chain == null || chain.length == 0)
            throw new CertificateException("the server sent no certificate");

        String spki, whole;
        try
        {
            spki  = "sha256/" + hash(chain[0].getPublicKey().getEncoded());
            whole = "cert-sha256/" + hash(chain[0].getEncoded());
        }
        catch (Exception e)
        {
            throw new CertificateException("the server's certificate could not be hashed: " + e);
        }
        for (String want : pins)
            if (want.equals(spki) || want.equals(whole))
                return;
        throw new CertificateException("the server's certificate does not match any pin (it is " + spki + ")");
    }

    @Override
    public X509Certificate[] getAcceptedIssuers()
    {
        return inner != null ? inner.getAcceptedIssuers() : new X509Certificate[0];
    }
}
