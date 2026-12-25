use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Qorege/ATwatermark/releases/latest";
const MIN_VALID_EXE_BYTES: u64 = 1024 * 1024; // 1 MB

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub release_notes: String,
    pub download_url: String,
    pub asset_size: u64,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    // Strip any pre-release or build metadata suffix (e.g. "1.2.3-beta.1")
    let core = trimmed
        .split(['-', '+'])
        .next()
        .unwrap_or(trimmed);
    let mut parts = core.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u64 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn parse_release_update(json_bytes: &[u8], current_version: &str) -> Option<UpdateInfo> {
    let release: GithubRelease = serde_json::from_slice(json_bytes).ok()?;
    if !is_newer_version(current_version, &release.tag_name) {
        return None;
    }

    let asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("ATwatermark.exe"))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        })?;

    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    Some(UpdateInfo {
        current_version: current_version.to_string(),
        latest_version,
        release_notes: release.body.unwrap_or_default().trim().to_string(),
        download_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
    })
}

pub fn validate_downloaded_exe(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Failed reading downloaded file: {e}"))?;
    if meta.len() < MIN_VALID_EXE_BYTES {
        return Err(format!(
            "Downloaded file is unexpectedly small ({} bytes). Update aborted.",
            meta.len()
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("Failed verifying downloaded file: {e}"))?;
    if bytes.len() < 2 || bytes[0] != b'M' || bytes[1] != b'Z' {
        return Err("Downloaded file is not a valid Windows executable. Update aborted.".to_string());
    }
    Ok(())
}

pub fn cleanup_old_update_artifacts() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old_exe = old_exe_path(&exe);
    let update_exe = update_tmp_exe_path(&exe);
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }
    if update_exe.exists() {
        let _ = fs::remove_file(&update_exe);
    }
}

fn old_exe_path(current_exe: &Path) -> PathBuf {
    let mut name = current_exe
        .file_name()
        .unwrap_or_default()
        .to_os_string();
    name.push(".old");
    current_exe.with_file_name(name)
}

fn update_tmp_exe_path(current_exe: &Path) -> PathBuf {
    let parent = current_exe
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    parent.join("ATwatermark.update.exe")
}

#[cfg(target_os = "windows")]
mod winhttp {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::Write;
    use std::path::Path;

    use windows::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_REFRESH,
        WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_CONTENT_LENGTH,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts,
    };
    use windows::core::PCWSTR;

    struct WinHttpHandle(*mut c_void);

    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    struct ParsedUrl {
        host: String,
        port: u16,
        path_and_query: String,
        is_https: bool,
    }

    fn crack_url(url: &str) -> Result<ParsedUrl, String> {
        let wide_url = to_wide(url);
        let mut host_buf = vec![0u16; 256];
        let mut path_buf = vec![0u16; 2048];
        let mut extra_buf = vec![0u16; 2048];

        let mut comps = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: windows::core::PWSTR(host_buf.as_mut_ptr()),
            dwHostNameLength: host_buf.len() as u32,
            lpszUrlPath: windows::core::PWSTR(path_buf.as_mut_ptr()),
            dwUrlPathLength: path_buf.len() as u32,
            lpszExtraInfo: windows::core::PWSTR(extra_buf.as_mut_ptr()),
            dwExtraInfoLength: extra_buf.len() as u32,
            ..Default::default()
        };

        unsafe {
            WinHttpCrackUrl(&wide_url, 0, &mut comps)
                .map_err(|e| format!("Invalid URL ({url}): {e}"))?;
        }

        let host = String::from_utf16_lossy(&host_buf[..comps.dwHostNameLength as usize]);
        let path = String::from_utf16_lossy(&path_buf[..comps.dwUrlPathLength as usize]);
        let extra = String::from_utf16_lossy(&extra_buf[..comps.dwExtraInfoLength as usize]);
        let path_and_query = if path.is_empty() {
            format!("/{extra}")
        } else {
            format!("{path}{extra}")
        };
        let is_https = comps.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        let port = if comps.nPort == 0 {
            if is_https { 443 } else { 80 }
        } else {
            comps.nPort
        };

        Ok(ParsedUrl {
            host,
            port,
            path_and_query,
            is_https,
        })
    }

    fn open_request(
        url: &str,
        accept: &str,
        receive_timeout_ms: i32,
    ) -> Result<(WinHttpHandle, WinHttpHandle, WinHttpHandle), String> {
        let parsed = crack_url(url)?;
        let ua = to_wide_null(&format!("ATwatermark/{}", env!("CARGO_PKG_VERSION")));
        let session = unsafe {
            WinHttpOpen(
                PCWSTR(ua.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        if session.is_null() {
            return Err("Failed to initialize WinHTTP session.".to_string());
        }
        let session = WinHttpHandle(session);

        unsafe {
            let _ = WinHttpSetTimeouts(session.0, 5_000, 5_000, 10_000, receive_timeout_ms);
            let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
            let _ = WinHttpSetOption(
                Some(session.0),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&policy.to_ne_bytes()),
            );
        }

        let host_w = to_wide_null(&parsed.host);
        let connect = unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0) };
        if connect.is_null() {
            return Err(format!("Failed to connect to {}", parsed.host));
        }
        let connect = WinHttpHandle(connect);

        let verb_w = to_wide_null("GET");
        let path_w = to_wide_null(&parsed.path_and_query);
        let flags = if parsed.is_https {
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH
        } else {
            WINHTTP_FLAG_REFRESH
        };

        let request = unsafe {
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            )
        };
        if request.is_null() {
            return Err("Failed to open HTTP request.".to_string());
        }
        let request = WinHttpHandle(request);

        let headers_w = to_wide(&format!("Accept: {accept}\r\n"));
        unsafe {
            WinHttpSendRequest(request.0, Some(&headers_w), None, 0, 0, 0)
                .map_err(|e| format!("Network request failed: {e}"))?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())
                .map_err(|e| format!("Failed receiving response: {e}"))?;
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status_code as *mut u32 as *mut c_void),
                &mut status_len,
                std::ptr::null_mut(),
            )
            .map_err(|e| format!("Failed reading HTTP status: {e}"))?;
        }

        if !(200..300).contains(&status_code) {
            return Err(format!("HTTP error status: {status_code}"));
        }

        Ok((session, connect, request))
    }

    pub fn get_bytes(url: &str, accept: &str) -> Result<Vec<u8>, String> {
        let (_session, _connect, request) = open_request(url, accept, 8_000)?;
        let mut out = Vec::new();
        loop {
            let mut available: u32 = 0;
            unsafe {
                WinHttpQueryDataAvailable(request.0, &mut available)
                    .map_err(|e| format!("Failed querying response data: {e}"))?;
            }
            if available == 0 {
                break;
            }
            let chunk_size = available.min(64 * 1024) as usize;
            let mut buf = vec![0u8; chunk_size];
            let mut read: u32 = 0;
            unsafe {
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr() as *mut c_void,
                    chunk_size as u32,
                    &mut read,
                )
                .map_err(|e| format!("Failed reading response data: {e}"))?;
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }
        Ok(out)
    }

    pub fn download_to_file<F>(url: &str, dest: &Path, mut on_progress: F) -> Result<(), String>
    where
        F: FnMut(u64, u64),
    {
        let (_session, _connect, request) =
            open_request(url, "application/octet-stream", 60_000)?;

        // Read Content-Length header if present
        let mut total_bytes: u64 = 0;
        let mut cl_buf = [0u16; 64];
        let mut cl_len: u32 = (cl_buf.len() * std::mem::size_of::<u16>()) as u32;
        let cl_ok = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_CONTENT_LENGTH,
                PCWSTR::null(),
                Some(cl_buf.as_mut_ptr() as *mut c_void),
                &mut cl_len,
                std::ptr::null_mut(),
            )
            .is_ok()
        };
        if cl_ok {
            let chars = (cl_len as usize) / std::mem::size_of::<u16>();
            let text = String::from_utf16_lossy(&cl_buf[..chars]);
            total_bytes = text.trim().trim_matches('\0').parse::<u64>().unwrap_or(0);
        }

        let mut file =
            File::create(dest).map_err(|e| format!("Failed creating update file: {e}"))?;
        let mut downloaded: u64 = 0;
        let mut buf = vec![0u8; 64 * 1024];

        loop {
            let mut read: u32 = 0;
            unsafe {
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as u32,
                    &mut read,
                )
                .map_err(|e| format!("Download read failed: {e}"))?;
            }
            if read == 0 {
                break;
            }
            file.write_all(&buf[..read as usize])
                .map_err(|e| format!("Failed writing update file: {e}"))?;
            downloaded += read as u64;
            on_progress(downloaded, total_bytes);
        }
        file.flush()
            .map_err(|e| format!("Failed flushing update file: {e}"))?;
        Ok(())
    }
}

pub fn check_latest_release() -> Result<Option<UpdateInfo>, String> {
    #[cfg(target_os = "windows")]
    {
        let body = winhttp::get_bytes(GITHUB_LATEST_RELEASE_URL, "application/vnd.github+json")?;
        Ok(parse_release_update(&body, env!("CARGO_PKG_VERSION")))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(None)
    }
}

pub fn download_and_replace_exe<F>(download_url: &str, on_progress: F) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Could not locate current executable: {e}"))?;
        let update_exe = update_tmp_exe_path(&current_exe);
        let old_exe = old_exe_path(&current_exe);

        if update_exe.exists() {
            let _ = fs::remove_file(&update_exe);
        }

        if let Err(err) = winhttp::download_to_file(download_url, &update_exe, on_progress) {
            let _ = fs::remove_file(&update_exe);
            return Err(err);
        }

        if let Err(err) = validate_downloaded_exe(&update_exe) {
            let _ = fs::remove_file(&update_exe);
            return Err(err);
        }

        // Strategy 1: Atomic rename of the running executable (supported on Windows NTFS)
        if old_exe.exists() {
            let _ = fs::remove_file(&old_exe);
        }
        let rename_old = fs::rename(&current_exe, &old_exe);
        if rename_old.is_ok() {
            match fs::rename(&update_exe, &current_exe) {
                Ok(()) => {
                    let _ = Command::new(&current_exe).spawn();
                    return Ok(());
                }
                Err(err) => {
                    // Roll back the original exe immediately
                    let _ = fs::rename(&old_exe, &current_exe);
                    let _ = fs::remove_file(&update_exe);
                    return Err(format!("Failed moving updated executable into place: {err}"));
                }
            }
        }

        // Strategy 2 (fallback): Hidden batch script swaps exe after this process exits
        let script_path =
            std::env::temp_dir().join(format!("atwatermark_updater_{}.cmd", std::process::id()));
        let script = format!(
            "@echo off\r\n\
             setlocal\r\n\
             set \"SRC={}\"\r\n\
             set \"DST={}\"\r\n\
             for /l %%i in (1,1,20) do (\r\n\
               timeout /t 1 /nobreak >nul\r\n\
               move /y \"%SRC%\" \"%DST%\" >nul 2>&1\r\n\
               if not errorlevel 1 goto launch\r\n\
             )\r\n\
             :launch\r\n\
             start \"\" \"%DST%\"\r\n\
             del \"%~f0\" >nul 2>&1\r\n",
            update_exe.display(),
            current_exe.display()
        );
        let mut f = File::create(&script_path)
            .map_err(|e| format!("Failed creating update helper script: {e}"))?;
        f.write_all(script.as_bytes())
            .map_err(|e| format!("Failed writing update helper script: {e}"))?;
        drop(f);

        Command::new("cmd.exe")
            .args(["/C", &script_path.to_string_lossy()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed launching update helper script: {e}"))?;

        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (download_url, on_progress);
        Err("Auto-update is only supported on Windows.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("V2.0"), Some((2, 0, 0)));
        assert_eq!(parse_semver("1.4.2-beta.1"), Some((1, 4, 2)));
        assert_eq!(parse_semver("invalid"), None);

        assert!(is_newer_version("1.0.0", "v1.0.1"));
        assert!(is_newer_version("1.1.0", "1.2.0"));
        assert!(is_newer_version("1.9.9", "2.0.0"));
        assert!(!is_newer_version("1.1.0", "v1.1.0"));
        assert!(!is_newer_version("1.1.0", "v1.0.0"));
    }

    #[test]
    fn parses_github_release_json_and_picks_exe_asset() {
        let sample = r#"{
            "tag_name": "v1.2.0",
            "body": "Bug fixes and faster batch exports.",
            "assets": [
                {
                    "name": "checksums.txt",
                    "browser_download_url": "https://example.com/checksums.txt",
                    "size": 128
                },
                {
                    "name": "ATwatermark.exe",
                    "browser_download_url": "https://example.com/ATwatermark.exe",
                    "size": 15000000
                }
            ]
        }"#;

        let info = parse_release_update(sample.as_bytes(), "1.1.0").expect("should detect update");
        assert_eq!(info.latest_version, "1.2.0");
        assert_eq!(info.current_version, "1.1.0");
        assert_eq!(info.download_url, "https://example.com/ATwatermark.exe");
        assert_eq!(info.asset_size, 15_000_000);
        assert_eq!(info.release_notes, "Bug fixes and faster batch exports.");

        // Same or older version should return None
        assert!(parse_release_update(sample.as_bytes(), "1.2.0").is_none());
        assert!(parse_release_update(sample.as_bytes(), "2.0.0").is_none());
    }

    #[test]
    fn validate_downloaded_exe_rejects_bad_files() {
        let tmp = std::env::temp_dir().join(format!("atwm_upd_test_{}.exe", std::process::id()));
        fs::write(&tmp, b"not an exe").unwrap();
        assert!(validate_downloaded_exe(&tmp).is_err());

        let mut fake = vec![0u8; (MIN_VALID_EXE_BYTES + 16) as usize];
        fake[0] = b'M';
        fake[1] = b'Z';
        fs::write(&tmp, &fake).unwrap();
        assert!(validate_downloaded_exe(&tmp).is_ok());

        let _ = fs::remove_file(&tmp);
    }
}
