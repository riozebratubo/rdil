// DIL platform support: what dil::net's Tls::verify = false needs on Android.
//
// java.net checks a server's certificate chain with an X509TrustManager and
// its name with a HostnameVerifier, and the framework has no instance of
// either that accepts everything -- that has to be a class, so it is one here,
// carried in the same embedded dex as the input method and accessibility
// bridges (dil::android::dex_class() loads it).
//
// Accepting everything is not the end of the check: a request with pins is
// given DilPinning's factory instead, which compares the leaf certificate with
// Request::tls.pins inside the handshake, before a byte of the request goes
// out; this class then only supplies the name check. Verify off with a
// pin is trust-on-first-use; verify off with no pin trusts anyone, and is
// only ever what an app asked for in so many words.
package dil;

import java.security.cert.X509Certificate;

import javax.net.ssl.HostnameVerifier;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLSession;
import javax.net.ssl.SSLSocketFactory;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509TrustManager;

public final class DilTrustAll implements X509TrustManager, HostnameVerifier
{
    private static final DilTrustAll INSTANCE = new DilTrustAll();
    private static SSLSocketFactory factory;

    private DilTrustAll() {}

    // One socket factory for every such connection; made on first use.
    public static synchronized SSLSocketFactory socketFactory() throws Exception
    {
        if (factory == null)
        {
            SSLContext context = SSLContext.getInstance("TLS");
            context.init(null, new TrustManager[] { INSTANCE }, null);
            factory = context.getSocketFactory();
        }
        return factory;
    }

    public static HostnameVerifier hostnameVerifier()
    {
        return INSTANCE;
    }

    @Override
    public void checkClientTrusted(X509Certificate[] chain, String authType) {}

    @Override
    public void checkServerTrusted(X509Certificate[] chain, String authType) {}

    @Override
    public X509Certificate[] getAcceptedIssuers()
    {
        return new X509Certificate[0];
    }

    @Override
    public boolean verify(String hostname, SSLSession session)
    {
        return true;
    }
}
