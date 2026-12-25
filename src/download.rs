// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::ffi::c_void;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

use crate::installer::Error;

#[cfg(not(feature = "test-server"))]
mod server {
    pub const MANIFEST: &str = "updates.discord.com";
    pub const PACKAGE: &str = "development.dl2.discordapp.net";
    pub const PORT: u16 = 443;
    pub const SECURE: bool = true;
}
#[cfg(feature = "test-server")]
mod server {
    pub const MANIFEST: &str = "127.0.0.1";
    pub const PACKAGE: &str = "127.0.0.1";
    pub const PORT: u16 = 8099;
    pub const SECURE: bool = false;
}

const MANIFEST_PATH: &str = "/distributions/phoenix/manifests/latest?platform=win&arch=x64&channel=development";
const MAX_MANIFEST: usize = 32 << 20;
const ATTEMPTS: u32 = 5;

const UNEXPECTED: Error = Error::Message("Discord sent an unexpected response.");
const CHANGED: Error =
    Error::Message("Discord changed how Phoenix is downloaded. You need a newer version of this program.");

pub struct Package {
    path: String,
    sha256: String,
    pub version: String,
    pub size: u64,
}

#[derive(Deserialize)]
struct Manifest {
    full: Full,
}

#[derive(Deserialize)]
struct Full {
    host_version: Vec<u64>,
    package_sha256: String,
    package_size: u64,
    url: String,
}

pub fn latest_package(cancelled: &AtomicBool) -> Result<Package, Error> {
    let mut request = Request::get(server::MANIFEST, MANIFEST_PATH, 0)?;
    if request.status != 200 {
        return Err(Error::Http(request.status));
    }
    let mut body = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        check(cancelled)?;
        match request.read(&mut buffer)? {
            0 => break,
            count => body.extend_from_slice(&buffer[..count]),
        }
        if body.len() > MAX_MANIFEST {
            return Err(UNEXPECTED);
        }
    }

    let Manifest { full } = serde_json::from_slice(&body).map_err(|_| UNEXPECTED)?;
    let version = full.host_version.iter().map(u64::to_string).collect::<Vec<_>>().join(".");
    let path = format!("/distro/phoenix/development/win/x64/{version}/full.distro");
    if version.is_empty()
        || full.package_size == 0
        || full.url != format!("https://development.dl2.discordapp.net{path}")
    {
        return Err(CHANGED);
    }
    Ok(Package { path, sha256: full.package_sha256, version, size: full.package_size })
}

impl Package {
    pub fn download(
        &self,
        cancelled: &AtomicBool,
        mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut hash = Sha256::new();
        let mut received = 0;
        let mut failures = 0;
        while received < self.size {
            let before = received;
            let result = self.download_from(received, cancelled, |data| {
                received += data.len() as u64;
                if received > self.size {
                    return Err(UNEXPECTED);
                }
                hash.update(data);
                sink(data)
            });
            match result {
                Ok(()) if received == self.size => break,
                Ok(()) | Err(Error::Connection) => {}
                Err(error) => return Err(error),
            }
            failures = if received > before { 1 } else { failures + 1 };
            if failures >= ATTEMPTS {
                return Err(Error::Connection);
            }
            for _ in 0..failures * 10 {
                check(cancelled)?;
                thread::sleep(Duration::from_millis(100));
            }
        }

        let digest = hash.finalize().iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        if digest != self.sha256 {
            return Err(Error::Message("The download is corrupted. Please try again."));
        }
        Ok(())
    }

    fn download_from(
        &self,
        start: u64,
        cancelled: &AtomicBool,
        mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut request = Request::get(server::PACKAGE, &self.path, start)?;
        if request.status != if start == 0 { 200 } else { 206 } {
            return Err(Error::Http(request.status));
        }
        let mut buffer = vec![0; 256 * 1024];
        loop {
            check(cancelled)?;
            match request.read(&mut buffer)? {
                0 => return Ok(()),
                count => sink(&buffer[..count])?,
            }
        }
    }
}

fn check(cancelled: &AtomicBool) -> Result<(), Error> {
    if cancelled.load(Ordering::Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Error> {
        if raw.is_null() { Err(Error::Connection) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Request {
    request: Handle,
    _connection: Handle,
    _session: Handle,
    status: u32,
}

impl Request {
    fn get(host: &str, path: &str, start: u64) -> Result<Self, Error> {
        let connection_error = |_| Error::Connection;
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("PhoenixPacker/3.0"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 30_000).map_err(connection_error)?;
            let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), server::PORT, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                if server::SECURE { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) },
            ))?;
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&WINHTTP_DISABLE_REDIRECTS.to_le_bytes()),
            )
            .map_err(connection_error)?;

            let range: Vec<u16> = format!("Range: bytes={start}-").encode_utf16().collect();
            let headers = (start > 0).then_some(range.as_slice());
            WinHttpSendRequest(request.0, headers, None, 0, 0, 0).map_err(connection_error)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(connection_error)?;

            let mut status = 0u32;
            let mut size = size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
            .map_err(connection_error)?;
            Ok(Self { request, _connection: connection, _session: session, status })
        }
    }

    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        let mut count = 0;
        unsafe { WinHttpReadData(self.request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut count) }
            .map_err(|_| Error::Connection)?;
        Ok(count as usize)
    }
}
