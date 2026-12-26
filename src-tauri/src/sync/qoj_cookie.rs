//! Read the QOJ login cookies that Google Chrome keeps on this machine.
//!
//! Only the two QOJ session cookie names are read. Passwords, login forms,
//! Cloudflare clearance cookies and cookies for other sites are never touched.
use std::time::{SystemTime, UNIX_EPOCH};

use super::normalize_qoj_cookie;

const CHROME_EPOCH_OFFSET_SECONDS: i64 = 11_644_473_600;
const CHROME_SAFE_STORAGE_SERVICE: &str = "Chrome Safe Storage";
const CHROME_SAFE_STORAGE_ACCOUNT: &str = "Chrome";
const KEYCHAIN_SALT: &[u8] = b"saltysalt";
const KEYCHAIN_ITERATIONS: u32 = 1003;
const KEYCHAIN_IV: [u8; 16] = [b' '; 16];

/// Cookie names that carry a QOJ login session. Keep this an explicit allow-list:
/// locale preferences and the Cloudflare clearance cookie are not credentials
/// for the session we need to replay.
pub(crate) fn is_login_cookie(name: &str) -> bool {
    let bare = name
        .strip_prefix("__Host-")
        .or_else(|| name.strip_prefix("__Secure-"))
        .unwrap_or(name);
    bare.eq_ignore_ascii_case("UOJSESSID")
        || bare.eq_ignore_ascii_case("UOJREMEMBER")
        || bare.eq_ignore_ascii_case("uoj_remember_token")
}

pub(crate) fn chrome_time_to_unix(microseconds: i64) -> i64 {
    microseconds / 1_000_000 - CHROME_EPOCH_OFFSET_SECONDS
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0)
}

fn key_from_password(password: &[u8]) -> [u8; 16] {
    let mut key = [0u8; 16];
    ring::pbkdf2::derive(
        ring::pbkdf2::PBKDF2_HMAC_SHA1,
        std::num::NonZeroU32::new(KEYCHAIN_ITERATIONS).unwrap(),
        KEYCHAIN_SALT,
        password,
        &mut key,
    );
    key
}

fn decrypt_cookie(encrypted: &[u8], host: &str, key: &[u8; 16]) -> Result<String, String> {
    use aes::Aes128;
    use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
    type Aes128CbcDec = cbc::Decryptor<Aes128>;

    if !encrypted.starts_with(b"v10") {
        return Err("当前 Chrome 的 Cookie 加密方式暂不支持自动读取".into());
    }
    let mut ciphertext = encrypted[3..].to_vec();
    let plain = Aes128CbcDec::new(key.into(), &KEYCHAIN_IV.into())
        .decrypt_padded_mut::<Pkcs7>(&mut ciphertext)
        .map_err(|_| "无法解密 Chrome 中的 QOJ 登录 Cookie".to_string())?;

    // Chrome 130+ prefixes values with SHA-256(host_key). Older values have no prefix.
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    digest.update(host.as_bytes());
    let digest = digest.finish();
    let value = if plain.len() >= digest.as_ref().len()
        && &plain[..digest.as_ref().len()] == digest.as_ref()
    {
        &plain[digest.as_ref().len()..]
    } else {
        plain
    };
    String::from_utf8(value.to_vec())
        .map_err(|_| "Chrome 中的 QOJ 登录 Cookie 无法解码".to_string())
}

fn build_candidate(
    rows: Vec<(String, String, Vec<u8>, String, i64, i64)>,
    key: Option<&[u8; 16]>,
    now: i64,
) -> Result<Option<(String, i64)>, String> {
    // (name, plain value, encrypted value, host, expires_utc, last_access_us)
    let mut chosen: std::collections::BTreeMap<String, (String, i64)> =
        std::collections::BTreeMap::new();
    let mut access = 0i64;
    for (name, plain, encrypted, host, expires_utc, last_access_us) in rows {
        if !is_login_cookie(&name) || (host != "qoj.ac" && host != ".qoj.ac") {
            continue;
        }
        if expires_utc != 0 && chrome_time_to_unix(expires_utc) <= now {
            continue;
        }
        let value = if !plain.is_empty() {
            plain
        } else if !encrypted.is_empty() {
            let key = key.ok_or_else(|| "无法读取 Chrome 安全存储密钥".to_string())?;
            decrypt_cookie(&encrypted, &host, key)?
        } else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        access = access.max(last_access_us);
        let replace = chosen
            .get(&name)
            .is_none_or(|(_, previous)| last_access_us >= *previous);
        if replace {
            chosen.insert(name, (value, last_access_us));
        }
    }
    if chosen.is_empty() {
        return Ok(None);
    }
    let header = chosen
        .iter()
        .map(|(name, (value, _))| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ");
    let header = normalize_qoj_cookie(&header)?;
    Ok(Some((header, access)))
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
        thread::sleep,
        time::Duration,
    };

    fn chrome_base_dir() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        let path = PathBuf::from(home).join("Library/Application Support/Google/Chrome");
        path.is_dir().then_some(path)
    }

    fn cookie_databases() -> Vec<PathBuf> {
        let Some(base) = chrome_base_dir() else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(&base) else {
            return Vec::new();
        };
        let mut profiles: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_dir()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name == "Default" || name.starts_with("Profile "))
            })
            .collect();
        profiles.sort();
        let mut out = Vec::new();
        for profile in profiles {
            for relative in ["Cookies", "Network/Cookies"] {
                let path = profile.join(relative);
                if path.is_file() {
                    out.push(path);
                }
            }
        }
        out
    }

    fn safe_storage_password() -> Result<Vec<u8>, String> {
        let mut last_failed = false;
        for _ in 0..3 {
            let output = Command::new("/usr/bin/security")
                .args([
                    "find-generic-password",
                    "-w",
                    "-s",
                    CHROME_SAFE_STORAGE_SERVICE,
                    "-a",
                    CHROME_SAFE_STORAGE_ACCOUNT,
                ])
                .output();
            match output {
                Ok(output) if output.status.success() => {
                    let password = String::from_utf8(output.stdout)
                        .map_err(|_| "Chrome 安全存储密钥格式无效".to_string())?;
                    let password = password.trim_end_matches(['\r', '\n']);
                    if !password.is_empty() {
                        return Ok(password.as_bytes().to_vec());
                    }
                }
                _ => last_failed = true,
            }
            sleep(Duration::from_millis(180));
        }
        if last_failed {
            Err("无法读取 Chrome 的安全存储密钥，请确认钥匙串访问已允许后重试".into())
        } else {
            Err("Chrome 安全存储中没有可用的密钥".into())
        }
    }

    fn read_database(
        path: &Path,
    ) -> Result<Vec<(String, String, Vec<u8>, String, i64, i64)>, String> {
        use rusqlite::{Connection, OpenFlags};
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| "无法打开 Chrome 的登录数据".to_string())?;
        let _ = conn.busy_timeout(Duration::from_millis(250));
        let mut statement = conn
            .prepare("SELECT host_key, name, value, encrypted_value, expires_utc, last_access_utc FROM cookies WHERE host_key IN ('qoj.ac', '.qoj.ac')")
            .map_err(|_| "无法读取 Chrome 的登录数据".to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Vec<u8>>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(|_| "无法读取 Chrome 的登录数据".to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (host, name, value, encrypted, expires_utc, last_access_us) =
                row.map_err(|_| "Chrome 登录数据格式无效".to_string())?;
            if !is_login_cookie(&name) {
                continue;
            }
            out.push((name, value, encrypted, host, expires_utc, last_access_us));
        }
        Ok(out)
    }

    pub(super) fn login_cookie() -> Result<String, String> {
        let databases = cookie_databases();
        if databases.is_empty() {
            return Err(
                "未找到本机 Chrome 的登录数据，请确认已安装 Chrome 并在其中登录 QOJ。".into(),
            );
        }
        let now = now_unix();
        let mut key: Option<[u8; 16]> = None;
        let mut best: Option<(String, i64)> = None;
        let mut saw_database = false;
        let mut last_error: Option<String> = None;
        for database in databases {
            let rows = match read_database(&database) {
                Ok(rows) => {
                    saw_database = true;
                    rows
                }
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            if rows.iter().all(|row| row.2.is_empty()) {
                // No encrypted login cookie in this database; keep scanning.
                match build_candidate(rows, None, now) {
                    Ok(Some(candidate)) => {
                        if best
                            .as_ref()
                            .is_none_or(|(_, access)| candidate.1 > *access)
                        {
                            best = Some(candidate);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => last_error = Some(error),
                }
                continue;
            }
            if key.is_none() {
                let password = safe_storage_password()?;
                key = Some(key_from_password(&password));
            }
            match build_candidate(rows, key.as_ref(), now) {
                Ok(Some(candidate)) => {
                    if best
                        .as_ref()
                        .is_none_or(|(_, access)| candidate.1 > *access)
                    {
                        best = Some(candidate);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    if best.is_none() {
                        last_error = Some(error);
                    }
                }
            }
        }
        if let Some((header, _)) = best {
            return Ok(header);
        }
        if !saw_database {
            return Err(last_error.unwrap_or_else(|| {
                "无法读取 Chrome 的登录数据，请先打开一次 Chrome 后重试。".into()
            }));
        }
        Err(last_error.unwrap_or_else(|| {
            "Chrome 中未找到 QOJ 登录 Cookie，请先在 Chrome 打开 qoj.ac 并完成登录。".into()
        }))
    }
}

/// Return a normalized `name=value; ...` header with only QOJ session cookies.
pub(crate) fn login_cookie() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        platform::login_cookie()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("自动读取 QOJ 登录 Cookie 目前仅支持 macOS 上的 Chrome，请手动填写完整 Cookie。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypt_plain(plain: &[u8], key: &[u8; 16]) -> Vec<u8> {
        use aes::Aes128;
        use cbc::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
        type Aes128CbcEnc = cbc::Encryptor<Aes128>;
        let mut buffer = vec![0u8; plain.len() + 16];
        buffer[..plain.len()].copy_from_slice(plain);
        Aes128CbcEnc::new(key.into(), &KEYCHAIN_IV.into())
            .encrypt_padded_mut::<Pkcs7>(&mut buffer, plain.len())
            .unwrap()
            .to_vec()
    }

    fn encrypt_for_test(value: &str, host: &str, password: &[u8]) -> Vec<u8> {
        let key = key_from_password(password);
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        digest.update(host.as_bytes());
        let digest = digest.finish();
        let mut plain = digest.as_ref().to_vec();
        plain.extend_from_slice(value.as_bytes());
        let mut out = b"v10".to_vec();
        out.extend_from_slice(&encrypt_plain(&plain, &key));
        out
    }

    #[test]
    fn decrypts_current_chrome_cookies_with_host_hash_and_legacy_cookies() {
        let password = b"synthetic-key";
        let key = key_from_password(password);
        let encrypted = encrypt_for_test("session-value", "qoj.ac", password);
        assert_eq!(
            decrypt_cookie(&encrypted, "qoj.ac", &key).unwrap(),
            "session-value"
        );

        // Older Chrome versions did not prepend SHA-256(host_key).
        use aes::Aes128;
        use cbc::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
        type Aes128CbcEnc = cbc::Encryptor<Aes128>;
        let mut legacy = b"v10".to_vec();
        let mut buffer = [0u8; 32];
        buffer[..12].copy_from_slice(b"legacy-value");
        legacy.extend_from_slice(
            Aes128CbcEnc::new(&key.into(), &KEYCHAIN_IV.into())
                .encrypt_padded_mut::<Pkcs7>(&mut buffer, 12)
                .unwrap(),
        );
        assert_eq!(
            decrypt_cookie(&legacy, "qoj.ac", &key).unwrap(),
            "legacy-value"
        );
        assert!(decrypt_cookie(b"v20-not-supported", "qoj.ac", &key).is_err());
    }

    #[test]
    fn allow_list_keeps_only_qoj_login_cookies() {
        for name in [
            "__Host-UOJSESSID",
            "__Host-UOJREMEMBER",
            "UOJSESSID",
            "UOJREMEMBER",
            "uoj_remember_token",
        ] {
            assert!(is_login_cookie(name), "{name}");
        }
        for name in [
            "cf_clearance",
            "uoj_locale",
            "uoj_preferred_language",
            "__Host-other",
            "UOJ",
        ] {
            assert!(!is_login_cookie(name), "{name}");
        }
    }

    #[test]
    fn candidate_skips_expired_cookies_and_builds_a_normalized_header() {
        let now = 1_800_000_000;
        let future = (now + 3600 + CHROME_EPOCH_OFFSET_SECONDS) * 1_000_000;
        let past = (now - 1 + CHROME_EPOCH_OFFSET_SECONDS) * 1_000_000;
        let rows = vec![
            (
                "__Host-UOJSESSID".into(),
                "abc".into(),
                Vec::new(),
                "qoj.ac".into(),
                0,
                20,
            ),
            (
                "__Host-UOJREMEMBER".into(),
                "old".into(),
                Vec::new(),
                "qoj.ac".into(),
                past,
                10,
            ),
            (
                "__Host-UOJSESSID".into(),
                "older".into(),
                Vec::new(),
                "qoj.ac".into(),
                future,
                5,
            ),
            (
                "cf_clearance".into(),
                "cf".into(),
                Vec::new(),
                ".qoj.ac".into(),
                future,
                30,
            ),
            (
                "__Host-UOJSESSID".into(),
                "expired".into(),
                Vec::new(),
                "qoj.ac".into(),
                past,
                40,
            ),
        ];
        let (header, access) = build_candidate(rows, None, now).unwrap().unwrap();
        assert_eq!(header, "__Host-UOJSESSID=abc");
        assert_eq!(access, 20);
        assert!(build_candidate(Vec::new(), None, now).unwrap().is_none());
    }

    #[test]
    fn chrome_timestamp_conversion_matches_unix_epoch() {
        assert_eq!(chrome_time_to_unix(11_644_473_600_000_000), 0);
        assert_eq!(
            chrome_time_to_unix((1_800_000_000 + 11_644_473_600) * 1_000_000),
            1_800_000_000
        );
    }
}
