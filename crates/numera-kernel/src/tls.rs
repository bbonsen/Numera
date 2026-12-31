//! Encrypted connections (`mqtts://`, `https://`) with rustls and the ring provider.
//!
//! The server's certificate and host name are always checked: against the operating
//! system's trust store (rustls-platform-verifier), or against the CA in the connection's
//! `ca_file` instead. There is no way to skip the check. A connection may also give a client
//! certificate (`client_cert` and `client_key`, paths to PEM files). Only the paths are
//! stored; a file's contents never appear in a message.

use crate::connections::{Address, Connection};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

/// The TLS settings of a connection, made once per link.
pub fn client_config(c: &Connection) -> Result<Arc<ClientConfig>, String> {
    config_with(c, None)
}

/// ring, as agreed (no cmake, no aws-lc). rustls 0.23.48 marks it deprecated because it has
/// no post-quantum key exchange; X25519 and the NIST curves remain.
#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn read_certs(key: &str, path: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    if !std::path::Path::new(path).is_file() {
        return Err(format!("{key}: there is no file {path}"));
    }
    let certs: Vec<_> = CertificateDer::pem_file_iter(path)
        .map_err(|_| format!("{key}: cannot read {path}"))?
        .collect::<Result<_, _>>()
        // the PEM parser's own messages may quote the file: never shown
        .map_err(|_| format!("{key}: {path} is not a PEM certificate file"))?;
    if certs.is_empty() {
        return Err(format!("{key}: {path} holds no certificate (-----BEGIN CERTIFICATE-----)"));
    }
    Ok(certs)
}

/// `now`: a different time for the certificate checks, for the tests of expired ones only.
fn config_with(c: &Connection, now: Option<rustls::pki_types::UnixTime>) -> Result<Arc<ClientConfig>, String> {
    let provider = provider();
    let builder = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(|e| format!("cannot set up TLS: {e}"))?;
    let builder = match (c.str("ca_file"), now) {
        (Some(path), now) => {
            let mut roots = RootCertStore::empty();
            for cert in read_certs("ca_file", path)? {
                roots.add(cert).map_err(|_| format!("ca_file: {path} holds a certificate that is not a CA certificate rustls can use"))?;
            }
            let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().map_err(|e| format!("ca_file: {e}"))?;
            match now {
                None => builder.with_webpki_verifier(verifier),
                Some(now) => at_time(builder, verifier, now),
            }
        }
        (None, _) => rustls_platform_verifier::BuilderVerifierExt::with_platform_verifier(builder).map_err(|e| format!("cannot use this computer's certificate store: {e}"))?,
    };
    let config = match (c.str("client_cert"), c.str("client_key")) {
        (None, None) => builder.with_no_client_auth(),
        (Some(cert), Some(key)) => {
            let certs = read_certs("client_cert", cert)?;
            if !std::path::Path::new(key).is_file() {
                return Err(format!("client_key: there is no file {key}"));
            }
            let k = PrivateKeyDer::from_pem_file(key).map_err(|_| format!("client_key: {key} holds no private key in PEM form (PKCS#8, PKCS#1 or SEC1)"))?;
            if provider.key_provider.load_private_key(k.clone_key()).is_err() {
                return Err(format!("client_key: {key} holds a private key that cannot be used: it must be RSA, Ed25519 or ECDSA on P-256 or P-384 (an EC key made with LibreSSL's `openssl ecparam` is sometimes one byte short; make a new one)"));
            }
            builder.with_client_auth_cert(certs, k).map_err(|_| format!("client_key: the key in {key} does not belong to the certificate in {cert}, or is of a kind rustls cannot use"))?
        }
        _ => return Err("a client certificate needs both client_cert and client_key".into()),
    };
    Ok(Arc::new(config))
}

#[cfg(test)]
fn at_time(builder: rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier>, inner: Arc<rustls::client::WebPkiServerVerifier>, now: rustls::pki_types::UnixTime) -> rustls::ConfigBuilder<ClientConfig, rustls::client::WantsClientCert> {
    builder.dangerous().with_custom_certificate_verifier(Arc::new(tests::At { inner, now }))
}

#[cfg(not(test))]
fn at_time(builder: rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier>, inner: Arc<rustls::client::WebPkiServerVerifier>, _now: rustls::pki_types::UnixTime) -> rustls::ConfigBuilder<ClientConfig, rustls::client::WantsClientCert> {
    builder.with_webpki_verifier(inner)
}

/// A plain or encrypted connection.
pub enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(s) => s,
            Stream::Tls(t) => &t.sock,
        }
    }
    pub fn set_read_timeout(&self, d: Option<Duration>) {
        let _ = self.tcp().set_read_timeout(d);
    }
    pub fn set_write_timeout(&self, d: Option<Duration>) {
        let _ = self.tcp().set_write_timeout(d);
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(buf),
            Stream::Tls(t) => match t.read(buf) {
                // a server that closes without close_notify: the end, as for plain TCP
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
                r => r,
            },
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(buf),
            Stream::Tls(t) => t.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(t) => t.flush(),
        }
    }
}

/// Connect to `a` (any of its addresses), with TLS when `tls` is given; the handshake is
/// done before this returns. `what` names the other side in messages ("the broker").
pub fn connect(a: &Address, timeout: Duration, tls: Option<&Arc<ClientConfig>>, what: &str) -> Result<Stream, String> {
    let addrs: Vec<_> = (a.host.as_str(), a.port).to_socket_addrs().map_err(|e| format!("cannot find {}: {e}", a.host))?.collect();
    let mut last = format!("cannot find {}", a.host);
    let mut sock = None;
    for addr in &addrs {
        match TcpStream::connect_timeout(addr, timeout) {
            Ok(s) => {
                sock = Some(s);
                break;
            }
            Err(e) => last = format!("cannot reach {what} {}: {e}", a.origin()),
        }
    }
    let mut sock = sock.ok_or(last)?;
    let _ = sock.set_nodelay(true);
    let _ = sock.set_read_timeout(Some(timeout));
    let _ = sock.set_write_timeout(Some(timeout));
    let Some(config) = tls else { return Ok(Stream::Plain(sock)) };
    let name = ServerName::try_from(a.host.clone()).map_err(|_| format!("`{}` is not a host name TLS can check", a.host))?;
    let mut conn = ClientConnection::new(config.clone(), name).map_err(|e| format!("cannot start TLS with {}: {e}", a.origin()))?;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock).map_err(|e| handshake_error(&e, a, what))?;
    }
    Ok(Stream::Tls(Box::new(StreamOwned::new(conn, sock))))
}

fn handshake_error(e: &std::io::Error, a: &Address, what: &str) -> String {
    use rustls::{AlertDescription as Alert, CertificateError as C, Error as E};
    let host = &a.host;
    match e.get_ref().and_then(|i| i.downcast_ref::<E>()) {
        Some(E::InvalidCertificate(c)) => match c {
            C::UnknownIssuer => format!("the certificate of {host} is not signed by an authority this computer trusts: if {what} has a CA of its own, give its file as ca_file"),
            C::NotValidForName | C::NotValidForNameContext { .. } => format!("the certificate of {host} is made for another host name: use the name it was made for in the address"),
            C::Expired | C::ExpiredContext { .. } => format!("the certificate of {host} has expired"),
            C::NotValidYet | C::NotValidYetContext { .. } => format!("the certificate of {host} is not valid yet: check this computer's date and time"),
            C::Revoked => format!("the certificate of {host} has been revoked"),
            other => format!("the certificate of {host} is refused: {other:?}"),
        },
        Some(E::AlertReceived(Alert::CertificateRequired)) | Some(E::AlertReceived(Alert::BadCertificate)) if a.scheme.ends_with('s') => {
            format!("{what} {} wants a client certificate it accepts (client_cert and client_key)", a.origin())
        }
        Some(E::AlertReceived(alert)) => format!("{what} {} ended the TLS handshake ({alert:?})", a.origin()),
        Some(other) => format!("TLS with {} failed: {other}", a.origin()),
        None if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => format!("{what} {} did not finish the TLS handshake in time", a.origin()),
        None if e.kind() == std::io::ErrorKind::UnexpectedEof => format!("{what} {} closed the connection during the TLS handshake: does it speak TLS on this port?", a.origin()),
        None => format!("TLS with {} failed: {e}", a.origin()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! Test certificates are made during the tests with the `openssl` program (LibreSSL on
    //! macOS); without it these tests say so and pass. No key is kept in the repository.
    use super::*;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::UnixTime;
    use serde_json::json;
    use std::path::{Path, PathBuf};

    /// Checks certificates as if it were another time.
    #[derive(Debug)]
    pub struct At {
        pub inner: Arc<rustls::client::WebPkiServerVerifier>,
        pub now: UnixTime,
    }

    impl ServerCertVerifier for At {
        fn verify_server_cert(&self, e: &CertificateDer<'_>, i: &[CertificateDer<'_>], n: &ServerName<'_>, o: &[u8], _now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
            self.inner.verify_server_cert(e, i, n, o, self.now)
        }
        fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            self.inner.verify_tls12_signature(m, c, d)
        }
        fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            self.inner.verify_tls13_signature(m, c, d)
        }
        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            self.inner.supported_verify_schemes()
        }
    }

    /// A CA, a server certificate for `localhost` and 127.0.0.1 signed by it (valid 2 days),
    /// another CA, and a client certificate signed by the first CA.
    pub struct Certs {
        pub dir: PathBuf,
    }

    impl Certs {
        pub fn path(&self, f: &str) -> String {
            self.dir.join(f).display().to_string()
        }
    }

    impl Drop for Certs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn openssl(dir: &Path, args: &[&str]) -> bool {
        std::process::Command::new("openssl").args(args).current_dir(dir).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
    }

    pub fn make_certs(tag: &str) -> Option<Certs> {
        let dir = std::env::temp_dir().join(format!("numera-tls-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok()?;
        let certs = Certs { dir: dir.clone() };
        std::fs::write(dir.join("ext.cnf"), "[req]\ndistinguished_name=dn\n[dn]\n[srv]\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=serverAuth\n[wrong]\nsubjectAltName=DNS:elsewhere.test\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n[cli]\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=clientAuth\n[ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n").ok()?;
        let ec = ["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out"];
        // The keys rustls loads. LibreSSL (macOS's `openssl`) writes the private number without
        // its leading zero byte when it has one (1 key in 256), and ring refuses such a key:
        // make another until it takes it.
        let usable = |name: &str| {
            (0..32).any(|_| {
                openssl(&dir, &[&ec[..], &[name]].concat())
                    && PrivateKeyDer::from_pem_file(dir.join(name)).is_ok_and(|k| super::provider().key_provider.load_private_key(k).is_ok())
            })
        };
        if !(usable("srv.key") && usable("cli.key")) {
            eprintln!("note: the `openssl` program is missing or failed; the TLS tests are skipped");
            return None;
        }
        let ok = [
            [&ec[..], &["ca.key"]].concat(),
            vec!["req", "-x509", "-new", "-key", "ca.key", "-sha256", "-days", "3", "-subj", "/CN=Numera test CA", "-extensions", "ca", "-config", "ext.cnf", "-out", "ca.pem"],
            [&ec[..], &["other.key"]].concat(),
            vec!["req", "-x509", "-new", "-key", "other.key", "-sha256", "-days", "3", "-subj", "/CN=Other CA", "-extensions", "ca", "-config", "ext.cnf", "-out", "other.pem"],
            vec!["req", "-new", "-key", "srv.key", "-subj", "/CN=localhost", "-config", "ext.cnf", "-out", "srv.csr"],
            vec!["x509", "-req", "-in", "srv.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "2", "-sha256", "-extfile", "ext.cnf", "-extensions", "srv", "-out", "srv.pem"],
            vec!["x509", "-req", "-in", "srv.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "2", "-sha256", "-extfile", "ext.cnf", "-extensions", "wrong", "-out", "wrong.pem"],
            vec!["req", "-new", "-key", "cli.key", "-subj", "/CN=numera client", "-config", "ext.cnf", "-out", "cli.csr"],
            vec!["x509", "-req", "-in", "cli.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "2", "-sha256", "-extfile", "ext.cnf", "-extensions", "cli", "-out", "cli.pem"],
            // rustls wants PKCS#8 or SEC1; ecparam writes SEC1 ("EC PRIVATE KEY"), which it reads
        ]
        .iter()
        .all(|a| openssl(&dir, a));
        if !ok {
            eprintln!("note: the `openssl` program is missing or failed; the TLS tests are skipped");
            return None;
        }
        Some(certs)
    }

    /// A TLS server on 127.0.0.1 with a free port, in front of `serve` (one thread per
    /// connection); with `clients_from` it asks for a client certificate signed by that CA.
    pub fn server(certs: &Certs, clients_from: Option<&str>, serve: impl Fn(StreamOwned<rustls::ServerConnection, TcpStream>) + Send + Sync + 'static) -> u16 {
        server_with(certs, "srv.pem", clients_from, serve)
    }

    /// The same with another server certificate (`wrong.pem`: made for elsewhere.test).
    pub fn server_with(certs: &Certs, cert: &str, clients_from: Option<&str>, serve: impl Fn(StreamOwned<rustls::ServerConnection, TcpStream>) + Send + Sync + 'static) -> u16 {
        let chain = read_certs("srv", &certs.path(cert)).unwrap();
        let key = PrivateKeyDer::from_pem_file(certs.path("srv.key")).unwrap();
        let b = rustls::ServerConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap();
        let b = match clients_from {
            None => b.with_no_client_auth(),
            Some(ca) => {
                let mut roots = RootCertStore::empty();
                for c in read_certs("ca", ca).unwrap() {
                    roots.add(c).unwrap();
                }
                b.with_client_cert_verifier(rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider()).build().unwrap())
            }
        };
        let config = Arc::new(b.with_single_cert(chain, key).unwrap());
        let (listeners, port) = localhost_listeners();
        let serve = Arc::new(serve);
        for listener in listeners {
            let (config, serve) = (config.clone(), serve.clone());
            std::thread::spawn(move || accept(listener, config, serve));
        }
        port
    }

    /// Listeners on 127.0.0.1 and ::1 with the same free port. The tests dial `localhost`
    /// (the certificates are made for it), which resolves to ::1 first, and a port free on
    /// 127.0.0.1 may be another program's on ::1 (Android's emulator listens there): the client
    /// would then talk to it. Without IPv6, 127.0.0.1 alone.
    fn localhost_listeners() -> (Vec<std::net::TcpListener>, u16) {
        loop {
            let v4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = v4.local_addr().unwrap().port();
            match std::net::TcpListener::bind(("::1", port)) {
                Ok(v6) => return (vec![v4, v6], port),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
                Err(_) => return (vec![v4], port),
            }
        }
    }

    fn accept<F: Fn(StreamOwned<rustls::ServerConnection, TcpStream>) + Send + Sync + 'static>(listener: std::net::TcpListener, config: Arc<rustls::ServerConfig>, serve: Arc<F>) {
        for s in listener.incoming() {
            let Ok(s) = s else { continue };
            let (config, serve) = (config.clone(), serve.clone());
            std::thread::spawn(move || {
                let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                let mut conn = rustls::ServerConnection::new(config).unwrap();
                let mut s = s;
                while conn.is_handshaking() {
                    if conn.complete_io(&mut s).is_err() {
                        return;
                    }
                }
                serve(StreamOwned::new(conn, s));
            });
        }
    }

    fn conn(url: String, extra: serde_json::Value) -> Connection {
        let mut s = json!({ "url": url });
        for (k, v) in extra.as_object().unwrap() {
            s[k] = v.clone();
        }
        Connection { name: "t".into(), kind: "http".into(), settings: s }
    }

    fn try_connect(c: &Connection, now: Option<UnixTime>) -> Result<Stream, String> {
        let a = crate::connections::parse_address(c.str("url").unwrap(), "http")?;
        let config = config_with(c, now)?;
        connect(&a, Duration::from_secs(3), Some(&config), "the server")
    }

    #[test]
    fn certificates_are_checked() {
        let Some(certs) = make_certs("checks") else { return };
        let port = server(&certs, None, |mut s| {
            let mut b = [0u8; 5];
            if s.read_exact(&mut b).is_ok() {
                let _ = s.write_all(b"pong!");
                let _ = s.flush();
            }
        });
        let ca = json!({ "ca_file": certs.path("ca.pem") });
        // with its CA: works, by name and by number
        for host in ["localhost", "127.0.0.1"] {
            let mut s = try_connect(&conn(format!("https://{host}:{port}"), ca.clone()), None).unwrap();
            s.write_all(b"ping!").unwrap();
            let mut b = [0u8; 5];
            s.read_exact(&mut b).unwrap();
            assert_eq!(&b, b"pong!");
        }
        // the system's store does not know the test CA
        let e = try_connect(&conn(format!("https://localhost:{port}"), json!({})), None).err().unwrap();
        eprintln!("system store: {e}");
        assert!(e.contains("not signed by an authority this computer trusts") || e.contains("refused"), "{e}");
        // another CA
        let e = try_connect(&conn(format!("https://localhost:{port}"), json!({ "ca_file": certs.path("other.pem") })), None).err().unwrap();
        assert!(e.contains("not signed by an authority"), "{e}");
        // a certificate made for another name
        let wrong = server_with(&certs, "wrong.pem", None, |_| {});
        let e = try_connect(&conn(format!("https://localhost:{wrong}"), ca.clone()), None).err().unwrap();
        assert!(e.contains("another host name"), "{e}");
        // three days later the server's certificate has expired
        let later = UnixTime::since_unix_epoch(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap() + Duration::from_secs(3 * 86400 + 3600));
        let e = try_connect(&conn(format!("https://localhost:{port}"), ca.clone()), Some(later)).err().unwrap();
        assert!(e.contains("has expired"), "{e}");
        eprintln!("tls checks ran");
    }

    #[test]
    fn client_certificates() {
        let Some(certs) = make_certs("client") else { return };
        let port = server(&certs, Some(&certs.path("ca.pem")), |mut s| {
            let _ = s.write_all(b"hello");
            let _ = s.flush();
        });
        let url = format!("https://localhost:{port}");
        let with = json!({ "ca_file": certs.path("ca.pem"), "client_cert": certs.path("cli.pem"), "client_key": certs.path("cli.key") });
        let mut s = try_connect(&conn(url.clone(), with), None).unwrap();
        let mut b = [0u8; 5];
        s.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"hello");
        // without one: TLS 1.3 reports it at the first read
        let r = try_connect(&conn(url.clone(), json!({ "ca_file": certs.path("ca.pem") })), None).and_then(|mut s| {
            let mut b = [0u8; 5];
            s.read_exact(&mut b).map_err(|e| handshake_error(&e, &crate::connections::parse_address(&url, "http").unwrap(), "the server"))
        });
        assert!(r.unwrap_err().contains("client certificate"));
        // a key that is not a key: named by its path, its contents never shown
        std::fs::write(certs.dir.join("bad.key"), "-----BEGIN PRIVATE KEY-----\nc2VjcmV0LWtleS1ieXRlcw==\n-----END PRIVATE KEY-----\n").unwrap();
        let bad = json!({ "ca_file": certs.path("ca.pem"), "client_cert": certs.path("cli.pem"), "client_key": certs.path("bad.key") });
        let e = try_connect(&conn(url.clone(), bad), None).err().unwrap();
        assert!(e.contains("bad.key") && !e.contains("c2VjcmV0"), "{e}");
        // a P-256 key one byte short, as LibreSSL writes 1 key in 256 (made up here: 31 bytes of 0x11)
        std::fs::write(certs.dir.join("short.key"), "-----BEGIN EC PRIVATE KEY-----\nMDACAQEEHxERERERERERERERERERERERERERERERERERERERERGgCgYIKoZIzj0DAQc=\n-----END EC PRIVATE KEY-----\n").unwrap();
        let short = json!({ "ca_file": certs.path("ca.pem"), "client_cert": certs.path("cli.pem"), "client_key": certs.path("short.key") });
        let e = try_connect(&conn(url.clone(), short), None).err().unwrap();
        assert!(e.contains("short.key") && e.contains("one byte short") && !e.contains("ERERER"), "{e}");
        let e = try_connect(&conn(url.clone(), json!({ "client_cert": certs.path("cli.pem") })), None).err().unwrap();
        assert!(e.contains("both client_cert and client_key"), "{e}");
        let e = try_connect(&conn(url, json!({ "ca_file": certs.path("missing.pem") })), None).err().unwrap();
        assert!(e.contains("there is no file"), "{e}");
    }

    /// Copy bytes both ways between a TLS stream and a plain one, until either ends.
    fn relay(tls: StreamOwned<rustls::ServerConnection, TcpStream>, port: u16) {
        let plain = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let tls = Arc::new(std::sync::Mutex::new(tls));
        let _ = tls.lock().unwrap().sock.set_read_timeout(Some(Duration::from_millis(5)));
        let _ = plain.set_read_timeout(Some(Duration::from_millis(5)));
        let mut plain = plain;
        let mut b = [0u8; 8192];
        loop {
            let mut idle = true;
            {
                let mut t = tls.lock().unwrap();
                match t.read(&mut b) {
                    Ok(0) => return,
                    Ok(n) => {
                        idle = false;
                        if plain.write_all(&b[..n]).is_err() {
                            return;
                        }
                    }
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => return,
                }
            }
            match plain.read(&mut b) {
                Ok(0) => return,
                Ok(n) => {
                    idle = false;
                    let mut t = tls.lock().unwrap();
                    if t.write_all(&b[..n]).and_then(|_| t.flush()).is_err() {
                        return;
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return,
            }
            if idle {
                std::thread::yield_now();
            }
        }
    }

    #[test]
    fn mqtts_and_https_end_to_end() {
        let Some(certs) = make_certs("e2e") else { return };
        // MQTT: the test broker behind TLS, with a login
        let broker = crate::mqtt::broker::start(Some(("ada", "pw")));
        let bport = broker.port;
        let port = server(&certs, None, move |s| relay(s, bport));
        let c = Connection { name: "b".into(), kind: "mqtt".into(), settings: json!({ "url": format!("mqtts://localhost:{port}"), "username": "ada", "password": "pw", "ca_file": certs.path("ca.pem") }) };
        assert!(crate::connections::warnings(&c).is_empty(), "no warning over TLS");
        assert!(crate::mqtt::test(&c).unwrap().contains("mqtts://localhost"));
        let client = crate::mqtt::Client::connect(crate::mqtt::Options::from_connection(&c).unwrap()).unwrap();
        client.wait_connected(Duration::from_secs(5)).unwrap();
        client.subscribe("e/#", 1).unwrap();
        let start = std::time::Instant::now();
        while !client.subscribed("e/#") {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        client.publish("e/x", b"3.5", 1, false).unwrap();
        while client.latest("e/#").is_none() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(client.latest("e/#").unwrap().payload, b"3.5");
        // the system store refuses the test CA for MQTT too
        let sys = Connection { settings: json!({ "url": format!("mqtts://localhost:{port}") }), ..c.clone() };
        assert!(crate::mqtt::test(&sys).is_err());
        // HTTP: the test server behind TLS
        let srv = crate::http::tests::server(|_, p, h, _| (200, format!("{{\"path\":\"{p}\",\"auth\":{}}}", h.contains("Bearer tk"))));
        let sport = srv.port;
        let hport = server(&certs, None, move |s| relay(s, sport));
        let hc = Connection { name: "h".into(), kind: "http".into(), settings: json!({ "url": format!("https://localhost:{hport}/api"), "token": "tk", "ca_file": certs.path("ca.pem") }) };
        let t = crate::http::Target::from_connection(&hc).unwrap();
        let (status, body) = t.request("GET", &t.join("v").unwrap(), None).unwrap();
        assert_eq!((status, String::from_utf8(body).unwrap()), (200, r#"{"path":"/api/v","auth":true}"#.to_string()));
        assert!(srv.seen.lock().unwrap()[0].2.contains(&format!("Host: localhost:{hport}")));
    }
}
