//! A blocking HTTP(S) request through Windows' own WinHTTP (`winhttp.dll`),
//! so the package manager carries no TLS stack of its own (the OS does the
//! TLS, certificates and proxy settings).

use std::io::{self, Read};
use std::time::Duration;

/// The parts of a URL WinHTTP asks for separately.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    /// Path and query, percent-encoded, starting with `/`.
    pub object: String,
}

/// Splits an `http`/`https` URL, dropping any `#fragment` and
/// percent-encoding what may not stand in a request line (non-ASCII as its
/// UTF-8 bytes, spaces, controls).
pub(crate) fn parse_url(url: &str) -> Result<Target, String> {
    let (secure, rest) = if let Some(rest) = strip_prefix_ci(url, "https://") {
        (true, rest)
    } else if let Some(rest) = strip_prefix_ci(url, "http://") {
        (false, rest)
    } else {
        return Err(format!("'{url}' is not an http(s) URL"));
    };
    let rest = rest.split('#').next().unwrap_or("");
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, object) = rest.split_at(split);
    // Drop any `user:pass@`.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = match authority.rfind(':') {
        Some(i) if !authority[i..].contains(']') => {
            let port = authority[i + 1..]
                .parse::<u16>()
                .map_err(|_| format!("'{url}' has a bad port"))?;
            (&authority[..i], port)
        }
        _ => (authority, if secure { 443 } else { 80 }),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(format!("'{url}' has no host"));
    }
    let mut encoded = String::with_capacity(object.len() + 1);
    if !object.starts_with('/') {
        encoded.push('/');
    }
    for &b in object.as_bytes() {
        if b <= b' ' || b >= 0x7F || b == b'"' || b == b'<' || b == b'>' {
            encoded.push_str(&format!("%{b:02X}"));
        } else {
            encoded.push(b as char);
        }
    }
    Ok(Target {
        secure,
        host: host.to_string(),
        port,
        object: encoded,
    })
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

#[cfg(windows)]
pub(crate) use imp::{request, Response};

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const FLAG_SECURE: u32 = 0x0080_0000;
    const FLAG_ESCAPE_DISABLE: u32 = 0x0000_0040;
    const OPTION_REDIRECT_POLICY: u32 = 88;
    const REDIRECT_POLICY_NEVER: u32 = 0;
    const REDIRECT_POLICY_ALWAYS: u32 = 2;
    const QUERY_STATUS_CODE: u32 = 19;
    const QUERY_CUSTOM: u32 = 65535;
    const QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access_type: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpConnect(session: Handle, host: *const u16, port: u16, reserved: u32) -> Handle;
        fn WinHttpOpenRequest(
            connect: Handle,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSetTimeouts(h: Handle, resolve: i32, connect: i32, send: i32, recv: i32) -> i32;
        fn WinHttpSetOption(h: Handle, option: u32, buffer: *const c_void, len: u32) -> i32;
        fn WinHttpSendRequest(
            request: Handle,
            headers: *const u16,
            headers_len: u32,
            optional: *const c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Handle, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: Handle,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            request: Handle,
            buffer: *mut c_void,
            to_read: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h: Handle) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn last_error(what: &str) -> String {
        // SAFETY: GetLastError takes no arguments.
        let code = unsafe { GetLastError() };
        let name = match code {
            12002 => " (timed out)",
            12007 => " (host not found)",
            12029 => " (cannot connect)",
            12030 => " (connection aborted)",
            12152 => " (bad response)",
            12175 => " (TLS/certificate failure)",
            _ => "",
        };
        format!("{what} failed: WinHTTP error {code}{name}")
    }

    /// A handle closed when dropped.
    struct Owned(Handle);
    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle came from WinHTTP and is closed only here.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
    // SAFETY: WinHTTP handles may be used from any thread, one at a time.
    unsafe impl Send for Owned {}

    /// An answered request: its status, its headers and its body to read.
    pub(crate) struct Response {
        // Field order is drop order: the request before its connection and
        // session.
        request: Owned,
        _connect: Owned,
        _session: Owned,
        status: u16,
    }

    impl Response {
        pub fn status(&self) -> u16 {
            self.status
        }

        /// The value of the response header `name`, if it has one.
        pub fn header(&self, name: &str) -> Option<String> {
            let name = wide(name);
            let mut len: u32 = 0;
            // SAFETY: a null buffer asks for the needed length in `len`.
            let ok = unsafe {
                WinHttpQueryHeaders(
                    self.request.0,
                    QUERY_CUSTOM,
                    name.as_ptr(),
                    null_mut(),
                    &mut len,
                    null_mut(),
                )
            };
            // SAFETY: GetLastError takes no arguments.
            if ok != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
                return None;
            }
            let mut buf = vec![0u16; (len as usize).div_ceil(2)];
            // SAFETY: `buf` holds `len` bytes.
            let ok = unsafe {
                WinHttpQueryHeaders(
                    self.request.0,
                    QUERY_CUSTOM,
                    name.as_ptr(),
                    buf.as_mut_ptr().cast(),
                    &mut len,
                    null_mut(),
                )
            };
            if ok == 0 {
                return None;
            }
            buf.truncate(len as usize / 2);
            Some(String::from_utf16_lossy(&buf).trim().to_string())
        }
    }

    impl Read for Response {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut read: u32 = 0;
            let want = buf.len().min(u32::MAX as usize) as u32;
            // SAFETY: `buf` holds at least `want` bytes.
            let ok = unsafe {
                WinHttpReadData(self.request.0, buf.as_mut_ptr().cast(), want, &mut read)
            };
            if ok == 0 {
                return Err(io::Error::other(last_error("reading the response")));
            }
            Ok(read as usize)
        }
    }

    fn open(handle: Handle, what: &str) -> Result<Owned, String> {
        if handle.is_null() {
            Err(last_error(what))
        } else {
            Ok(Owned(handle))
        }
    }

    /// Sends `verb` to `url` with the extra `headers` (`Name: value` lines)
    /// and waits for the response's headers. Redirects are followed unless
    /// `follow_redirects` is false; a non-2xx status is still a response.
    pub(crate) fn request(
        verb: &str,
        url: &str,
        user_agent: &str,
        headers: &[(&str, &str)],
        connect_timeout: Duration,
        read_timeout: Duration,
        follow_redirects: bool,
    ) -> Result<Response, String> {
        let target = parse_url(url)?;
        let agent = wide(user_agent);
        // SAFETY: every pointer is a NUL-terminated UTF-16 string or null and
        // outlives the call; handles are checked and owned before use.
        unsafe {
            let session = open(
                WinHttpOpen(
                    agent.as_ptr(),
                    ACCESS_TYPE_AUTOMATIC_PROXY,
                    null(),
                    null(),
                    0,
                ),
                "opening WinHTTP",
            )?;
            let ms = |d: Duration| d.as_millis().min(i32::MAX as u128) as i32;
            WinHttpSetTimeouts(
                session.0,
                ms(connect_timeout),
                ms(connect_timeout),
                ms(read_timeout),
                ms(read_timeout),
            );
            let host = wide(&target.host);
            let connect = open(
                WinHttpConnect(session.0, host.as_ptr(), target.port, 0),
                &format!("connecting to '{}'", target.host),
            )?;
            let verb_w = wide(verb);
            let object = wide(&target.object);
            let flags = FLAG_ESCAPE_DISABLE | if target.secure { FLAG_SECURE } else { 0 };
            let request = open(
                WinHttpOpenRequest(
                    connect.0,
                    verb_w.as_ptr(),
                    object.as_ptr(),
                    null(),
                    null(),
                    null(),
                    flags,
                ),
                &format!("opening a request to '{url}'"),
            )?;
            let policy = if follow_redirects {
                REDIRECT_POLICY_ALWAYS
            } else {
                REDIRECT_POLICY_NEVER
            };
            WinHttpSetOption(
                request.0,
                OPTION_REDIRECT_POLICY,
                (&policy as *const u32).cast(),
                4,
            );
            let header_text: String = headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}\r\n"))
                .collect();
            let header_w: Vec<u16> = header_text.encode_utf16().collect();
            let (header_ptr, header_len) = if header_w.is_empty() {
                (null(), 0)
            } else {
                (header_w.as_ptr(), header_w.len() as u32)
            };
            if WinHttpSendRequest(request.0, header_ptr, header_len, null(), 0, 0, 0) == 0 {
                return Err(last_error(&format!("HTTP request to '{url}'")));
            }
            if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
                return Err(last_error(&format!("HTTP request to '{url}'")));
            }
            let mut status: u32 = 0;
            let mut len: u32 = 4;
            if WinHttpQueryHeaders(
                request.0,
                QUERY_STATUS_CODE | QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                null_mut(),
            ) == 0
            {
                return Err(last_error(&format!("reading the status of '{url}'")));
            }
            Ok(Response {
                request,
                _connect: connect,
                _session: session,
                status: status as u16,
            })
        }
    }
}

#[cfg(not(windows))]
pub(crate) use stub::{request, Response};

#[cfg(not(windows))]
mod stub {
    use super::*;

    pub(crate) struct Response;
    impl Response {
        pub fn status(&self) -> u16 {
            0
        }
        pub fn header(&self, _name: &str) -> Option<String> {
            None
        }
    }
    impl Read for Response {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
    }
    pub(crate) fn request(
        _verb: &str,
        url: &str,
        _user_agent: &str,
        _headers: &[(&str, &str)],
        _connect_timeout: Duration,
        _read_timeout: Duration,
        _follow_redirects: bool,
    ) -> Result<Response, String> {
        Err(format!(
            "HTTP request to '{url}' failed: HTTP needs Windows"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_urls() {
        assert_eq!(
            parse_url("https://Example.com/a/b?c=d#frag").unwrap(),
            Target {
                secure: true,
                host: "Example.com".into(),
                port: 443,
                object: "/a/b?c=d".into(),
            }
        );
        let t = parse_url("HTTP://host:8080").unwrap();
        assert_eq!((t.secure, t.port, t.object.as_str()), (false, 8080, "/"));
        let t = parse_url("http://[::1]:9000/x").unwrap();
        assert_eq!((t.host.as_str(), t.port), ("::1", 9000));
        let t = parse_url("http://h?q=1").unwrap();
        assert_eq!(t.object, "/?q=1");
    }

    #[test]
    fn encodes_what_a_request_line_cannot_hold() {
        let t = parse_url("https://h/曲 1.zip?a=%20").unwrap();
        assert_eq!(t.object, "/%E6%9B%B2%201.zip?a=%20");
    }

    #[test]
    fn refuses_other_schemes() {
        assert!(parse_url("ftp://h/x").is_err());
        assert!(parse_url("https:///x").is_err());
        assert!(parse_url("http://h:port/").is_err());
    }
}
