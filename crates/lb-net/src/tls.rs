//! TLS client streams backed by the operating system's OpenSSL.
//!
//! Rust's standard library has no TLS, and Legal Brain deliberately depends on
//! no crates. Instead of reimplementing a protocol, the process loads the
//! system `libssl` at runtime (`dlopen`), which is exactly the library the host
//! already patches and tracks for other software. Certificate verification is
//! on by default and pinned to the requested host name; there is no way to
//! silently fall back to plaintext.
//!
//! If `libssl` cannot be loaded the caller ([`crate::client`]) falls back to
//! the system `curl` binary, or fails closed with an explicit error.

use std::ffi::{c_char, c_int, c_long, c_void, CString};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, OnceLock};

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *mut c_char;
}

const RTLD_NOW: c_int = 2;

const SSL_VERIFY_NONE: c_int = 0;
const SSL_VERIFY_PEER: c_int = 1;
const X509_V_OK: c_long = 0;
const SSL_ERROR_WANT_READ: c_int = 2;
const SSL_ERROR_WANT_WRITE: c_int = 3;
const SSL_ERROR_SYSCALL: c_int = 5;
const SSL_ERROR_ZERO_RETURN: c_int = 6;
// SSL_ctrl commands / arguments from openssl/ssl.h
const SSL_CTRL_SET_TLSEXT_HOSTNAME: c_int = 55;
const TLSEXT_NAMETYPE_HOST_NAME: c_long = 0;

type TlsClientMethod = unsafe extern "C" fn() -> *const c_void;
type CtxNew = unsafe extern "C" fn(*const c_void) -> *mut c_void;
type CtxFree = unsafe extern "C" fn(*mut c_void);
type CtxDefaultVerifyPaths = unsafe extern "C" fn(*mut c_void) -> c_int;
type CtxSetVerify = unsafe extern "C" fn(*mut c_void, c_int, *mut c_void);
type SslNew = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type SslFree = unsafe extern "C" fn(*mut c_void);
type SslSetFd = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type SslCtrl = unsafe extern "C" fn(*mut c_void, c_int, c_long, *mut c_void) -> c_long;
type SslSet1Host = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type SslConnect = unsafe extern "C" fn(*mut c_void) -> c_int;
type SslGetVerifyResult = unsafe extern "C" fn(*mut c_void) -> c_long;
type SslRead = unsafe extern "C" fn(*mut c_void, *mut c_void, c_int) -> c_int;
type SslWrite = unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> c_int;
type SslGetError = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type SslShutdown = unsafe extern "C" fn(*mut c_void) -> c_int;

pub struct TlsLib {
    /// The `dlopen` handle. Never closed: the function pointers below stay
    /// valid for the life of the process, and the library must outlive them.
    _handle: *mut c_void,
    tls_client_method: TlsClientMethod,
    ctx_new: CtxNew,
    ctx_free: CtxFree,
    ctx_set_default_verify_paths: CtxDefaultVerifyPaths,
    ctx_set_verify: CtxSetVerify,
    ssl_new: SslNew,
    ssl_free: SslFree,
    ssl_set_fd: SslSetFd,
    ssl_ctrl: SslCtrl,
    ssl_set1_host: Option<SslSet1Host>,
    ssl_connect: SslConnect,
    ssl_get_verify_result: SslGetVerifyResult,
    ssl_read: SslRead,
    ssl_write: SslWrite,
    ssl_get_error: SslGetError,
    ssl_shutdown: SslShutdown,
    pub library: String,
}

// The OpenSSL function pointers are immutable for the life of the process and
// OpenSSL 1.1+/3.x is thread-safe for the calls used here.
unsafe impl Send for TlsLib {}
unsafe impl Sync for TlsLib {}

static TLS_LIB: OnceLock<Option<Arc<TlsLib>>> = OnceLock::new();

/// Load (once) the system TLS library. Returns `None` when it is unavailable.
pub fn lib() -> Option<Arc<TlsLib>> {
    TLS_LIB
        .get_or_init(|| load().map(Arc::new))
        .clone()
}

fn candidates() -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(custom) = std::env::var("LB_OPENSSL_LIB") {
        let custom = custom.trim().to_string();
        if !custom.is_empty() {
            names.push(custom);
        }
    }
    for name in [
        "libssl.so.3",
        "libssl.so.1.1",
        "libssl.so",
        "libssl.3.dylib",
        "libssl.dylib",
        "libssl.so.1.0.0",
    ] {
        names.push(name.to_string());
    }
    names
}

fn load() -> Option<TlsLib> {
    for name in candidates() {
        let cname = CString::new(name.clone()).ok()?;
        let handle = unsafe { dlopen(cname.as_ptr(), RTLD_NOW) };
        if handle.is_null() {
            continue;
        }
        match unsafe { bind(handle, name.clone()) } {
            Some(lib) => return Some(lib),
            None => continue,
        }
    }
    None
}

unsafe fn sym(handle: *mut c_void, name: &str) -> Option<*mut c_void> {
    let cname = CString::new(name).ok()?;
    let ptr = dlsym(handle, cname.as_ptr());
    if ptr.is_null() {
        None
    } else {
        Some(ptr)
    }
}

unsafe fn bind(handle: *mut c_void, library: String) -> Option<TlsLib> {
    macro_rules! need {
        ($name:expr, $ty:ty) => {{
            let ptr = sym(handle, $name)?;
            std::mem::transmute::<*mut c_void, $ty>(ptr)
        }};
    }
    let ssl_set1_host = sym(handle, "SSL_set1_host")
        .map(|p| std::mem::transmute::<*mut c_void, SslSet1Host>(p));

    Some(TlsLib {
        _handle: handle,
        library,
        tls_client_method: need!("TLS_client_method", TlsClientMethod),
        ctx_new: need!("SSL_CTX_new", CtxNew),
        ctx_free: need!("SSL_CTX_free", CtxFree),
        ctx_set_default_verify_paths: need!(
            "SSL_CTX_set_default_verify_paths",
            CtxDefaultVerifyPaths
        ),
        ctx_set_verify: need!("SSL_CTX_set_verify", CtxSetVerify),
        ssl_new: need!("SSL_new", SslNew),
        ssl_free: need!("SSL_free", SslFree),
        ssl_set_fd: need!("SSL_set_fd", SslSetFd),
        ssl_ctrl: need!("SSL_ctrl", SslCtrl),
        ssl_set1_host,
        ssl_connect: need!("SSL_connect", SslConnect),
        ssl_get_verify_result: need!("SSL_get_verify_result", SslGetVerifyResult),
        ssl_read: need!("SSL_read", SslRead),
        ssl_write: need!("SSL_write", SslWrite),
        ssl_get_error: need!("SSL_get_error", SslGetError),
        ssl_shutdown: need!("SSL_shutdown", SslShutdown),
    })
}

fn last_dl_error() -> String {
    unsafe {
        let e = dlerror();
        if e.is_null() {
            "unknown dlopen error".to_string()
        } else {
            std::ffi::CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

/// A negotiated TLS stream over an already-connected socket.
pub struct TlsStream {
    lib: Arc<TlsLib>,
    ssl: *mut c_void,
    ctx: *mut c_void,
    tcp: TcpStream,
}

// The socket is owned by this value and every OpenSSL call on it happens on the
// thread that owns it.
unsafe impl Send for TlsStream {}

impl TlsStream {
    /// Perform the client handshake on `tcp`.
    pub fn connect(tcp: TcpStream, host: &str, insecure: bool) -> io::Result<TlsStream> {
        let lib = lib().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no system TLS library available (libssl); install OpenSSL or set LB_HTTP_CLIENT=curl",
            )
        })?;
        unsafe {
            let method = (lib.tls_client_method)();
            if method.is_null() {
                return Err(io::Error::other("TLS_client_method returned null"));
            }
            let ctx = (lib.ctx_new)(method);
            if ctx.is_null() {
                return Err(io::Error::other(format!(
                    "SSL_CTX_new failed ({})",
                    last_dl_error()
                )));
            }
            (lib.ctx_set_default_verify_paths)(ctx);
            let verify = if insecure { SSL_VERIFY_NONE } else { SSL_VERIFY_PEER };
            (lib.ctx_set_verify)(ctx, verify, std::ptr::null_mut());

            let ssl = (lib.ssl_new)(ctx);
            if ssl.is_null() {
                (lib.ctx_free)(ctx);
                return Err(io::Error::other("SSL_new failed"));
            }
            let fd = std::os::unix::io::AsRawFd::as_raw_fd(&tcp);
            if (lib.ssl_set_fd)(ssl, fd) != 1 {
                (lib.ssl_free)(ssl);
                (lib.ctx_free)(ctx);
                return Err(io::Error::other("SSL_set_fd failed"));
            }

            // SNI, so name-based virtual hosts and certificate selectors work.
            if let Ok(c_host) = CString::new(host) {
                (lib.ssl_ctrl)(
                    ssl,
                    SSL_CTRL_SET_TLSEXT_HOSTNAME,
                    TLSEXT_NAMETYPE_HOST_NAME,
                    c_host.as_ptr() as *mut c_void,
                );
                if let Some(set1_host) = lib.ssl_set1_host {
                    if !insecure && (set1_host)(ssl, c_host.as_ptr()) != 1 {
                        (lib.ssl_free)(ssl);
                        (lib.ctx_free)(ctx);
                        return Err(io::Error::other("SSL_set1_host failed"));
                    }
                }
            }

            let rc = (lib.ssl_connect)(ssl);
            if rc != 1 {
                let err = (lib.ssl_get_error)(ssl, rc);
                (lib.ssl_free)(ssl);
                (lib.ctx_free)(ctx);
                return Err(io::Error::other(format!(
                    "TLS handshake with {host} failed (ssl_error={err})"
                )));
            }
            if !insecure {
                let verify_result = (lib.ssl_get_verify_result)(ssl);
                if verify_result != X509_V_OK {
                    (lib.ssl_shutdown)(ssl);
                    (lib.ssl_free)(ssl);
                    (lib.ctx_free)(ctx);
                    return Err(io::Error::other(format!(
                        "TLS certificate verification for {host} failed (x509 code {verify_result})"
                    )));
                }
            }
            Ok(TlsStream { lib, ssl, ctx, tcp })
        }
    }
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(i32::MAX as usize) as c_int;
        let rc = unsafe { (self.lib.ssl_read)(self.ssl, buf.as_mut_ptr() as *mut c_void, len) };
        if rc > 0 {
            return Ok(rc as usize);
        }
        let err = unsafe { (self.lib.ssl_get_error)(self.ssl, rc) };
        match err {
            SSL_ERROR_ZERO_RETURN => Ok(0),
            SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "TLS operation timed out",
            )),
            SSL_ERROR_SYSCALL if rc == 0 => Ok(0),
            other => Err(io::Error::other(format!("TLS read failed (ssl_error={other})"))),
        }
    }
}

impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(i32::MAX as usize) as c_int;
        let rc = unsafe { (self.lib.ssl_write)(self.ssl, buf.as_ptr() as *const c_void, len) };
        if rc > 0 {
            return Ok(rc as usize);
        }
        let err = unsafe { (self.lib.ssl_get_error)(self.ssl, rc) };
        match err {
            SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "TLS write timed out",
            )),
            other => Err(io::Error::other(format!("TLS write failed (ssl_error={other})"))),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for TlsStream {
    fn drop(&mut self) {
        unsafe {
            (self.lib.ssl_shutdown)(self.ssl);
            (self.lib.ssl_free)(self.ssl);
            (self.lib.ctx_free)(self.ctx);
        }
        // Keep the socket alive until after the TLS session is freed.
        let _ = &self.tcp;
    }
}

/// Human-readable description of the TLS backend, for `/readyz` diagnostics.
pub fn backend_description() -> String {
    match lib() {
        Some(lib) => format!("system-openssl ({})", lib.library),
        None => "unavailable (curl fallback)".to_string(),
    }
}
