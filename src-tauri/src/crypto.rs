//! Cross-platform secret protection at rest (Windows DPAPI) and secret redaction.
//!
//! Secrets stored in CloudLab's SQLite database (`secrets_vault` and secret rows in
//! `project_env_vars`) are encrypted using Windows DPAPI (`CryptProtectData`), bound
//! to the current Windows user account. Existing plaintext rows are transparently
//! decrypted and upgraded to DPAPI on startup.

use crate::error::{AppResult, CloudLabError};
use base64::Engine as _;
use regex::Regex;
use std::sync::OnceLock;
use zeroize::Zeroizing;

const DPAPI_PREFIX: &str = "dpapi:v1:";
const ENTROPY_BYTES: &[u8] = b"CloudLab-Local-Vault-v1";

pub fn is_encrypted(value: &str) -> bool {
    value.starts_with(DPAPI_PREFIX)
}

#[cfg(target_os = "windows")]
mod win_dpapi {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(hmem: *mut c_void) -> *mut c_void;
    }

    pub fn protect(plaintext: &[u8]) -> AppResult<Vec<u8>> {
        let mut input = plaintext.to_vec();
        let mut entropy = ENTROPY_BYTES.to_vec();
        let blob_in = DataBlob {
            cb_data: input.len() as u32,
            pb_data: if input.is_empty() {
                ptr::null_mut()
            } else {
                input.as_mut_ptr()
            },
        };
        let blob_entropy = DataBlob {
            cb_data: entropy.len() as u32,
            pb_data: entropy.as_mut_ptr(),
        };
        let mut blob_out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &blob_in,
                ptr::null(),
                &blob_entropy,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut blob_out,
            )
        };
        if ok == 0 || blob_out.pb_data.is_null() {
            return Err(CloudLabError::Io(
                "Windows DPAPI CryptProtectData failed while encrypting secret.".into(),
            ));
        }

        let result = unsafe {
            let slice = std::slice::from_raw_parts(blob_out.pb_data, blob_out.cb_data as usize);
            let out = slice.to_vec();
            LocalFree(blob_out.pb_data as *mut c_void);
            out
        };
        Ok(result)
    }

    pub fn unprotect(ciphertext: &[u8]) -> AppResult<Vec<u8>> {
        let mut input = ciphertext.to_vec();
        let mut entropy = ENTROPY_BYTES.to_vec();
        let blob_in = DataBlob {
            cb_data: input.len() as u32,
            pb_data: input.as_mut_ptr(),
        };
        let blob_entropy = DataBlob {
            cb_data: entropy.len() as u32,
            pb_data: entropy.as_mut_ptr(),
        };
        let mut blob_out = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &blob_in,
                ptr::null_mut(),
                &blob_entropy,
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut blob_out,
            )
        };
        if ok == 0 || blob_out.pb_data.is_null() {
            return Err(CloudLabError::Io(
                "Windows DPAPI CryptUnprotectData failed while decrypting secret.".into(),
            ));
        }

        let result = unsafe {
            let slice = std::slice::from_raw_parts(blob_out.pb_data, blob_out.cb_data as usize);
            let out = slice.to_vec();
            LocalFree(blob_out.pb_data as *mut c_void);
            out
        };
        Ok(result)
    }
}

/// Encrypt a secret value for local SQLite storage using Windows DPAPI.
pub fn encrypt_secret(plaintext: &str) -> AppResult<String> {
    if plaintext.is_empty() || is_encrypted(plaintext) {
        return Ok(plaintext.to_string());
    }
    #[cfg(target_os = "windows")]
    {
        let protected = win_dpapi::protect(plaintext.as_bytes())?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(protected);
        Ok(format!("{}{}", DPAPI_PREFIX, b64))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(plaintext.to_string())
    }
}

/// Decrypt a secret value read from SQLite. Legacy plaintext values pass through cleanly.
pub fn decrypt_secret(stored: &str) -> AppResult<String> {
    if let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) {
        #[cfg(target_os = "windows")]
        {
            let raw = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| CloudLabError::Io(format!("Invalid encrypted secret encoding: {}", e)))?;
            let plain = win_dpapi::unprotect(&raw)?;
            return String::from_utf8(plain)
                .map_err(|e| CloudLabError::Io(format!("Decrypted secret is not UTF-8: {}", e)));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = b64;
            return Err(CloudLabError::Io(
                "Cannot decrypt Windows DPAPI secret on non-Windows platform.".into(),
            ));
        }
    }
    Ok(stored.to_string())
}

/// Decrypt a secret into a `Zeroizing<String>` buffer so plaintext credentials
/// (such as BYOK AI API keys) are automatically wiped from RAM on drop.
pub fn decrypt_secret_zeroizing(stored: &str) -> AppResult<Zeroizing<String>> {
    Ok(Zeroizing::new(decrypt_secret(stored)?))
}

fn secret_pattern_regexes() -> &'static [(Regex, &'static str)] {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            (
                Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----")
                    .unwrap(),
                "[REDACTED_PRIVATE_KEY]",
            ),
            (
                Regex::new(r"\bsk-(?:proj-|ant-|live-|test-|or-v1-)?[A-Za-z0-9_-]{20,}\b").unwrap(),
                "[REDACTED_API_KEY]",
            ),
            (
                Regex::new(r"\bAIza[0-9A-Za-z_-]{30,}\b").unwrap(),
                "[REDACTED_GOOGLE_KEY]",
            ),
            (
                Regex::new(r"\b(?:gh[pousr]_[A-Za-z0-9]{24,}|github_pat_[A-Za-z0-9_]{30,})\b").unwrap(),
                "[REDACTED_GITHUB_TOKEN]",
            ),
            (
                Regex::new(r"\b(?:gsk_|pk1_|sk1_)[A-Za-z0-9_-]{20,}\b").unwrap(),
                "[REDACTED_PROVIDER_KEY]",
            ),
            (
                Regex::new(r"\bAKIA[0-9A-Z]{16}\b").unwrap(),
                "[REDACTED_AWS_KEY]",
            ),
            (
                Regex::new(r"\bxox[baprs]-[0-9A-Za-z-]{18,}\b").unwrap(),
                "[REDACTED_SLACK_TOKEN]",
            ),
            (
                Regex::new(r"\beyJ[A-Za-z0-9_-]{12,}\.eyJ[A-Za-z0-9_-]{12,}\.[A-Za-z0-9_-]{12,}\b")
                    .unwrap(),
                "[REDACTED_JWT]",
            ),
            (
                Regex::new(r"(?i)(authorization\s*:\s*bearer\s+)[A-Za-z0-9._~+/=-]{16,}").unwrap(),
                "${1}[REDACTED_TOKEN]",
            ),
            (
                Regex::new(r#"(?i)\b((?:api[_-]?key|secret[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret|private[_-]?key|db[_-]?pass(?:word)?|postgres[_-]?password|database[_-]?url|redis[_-]?url|jwt[_-]?secret|session[_-]?secret)\s*[=:]\s*['"]?)([^\s'"\r\n]{8,})"#)
                    .unwrap(),
                "${1}[REDACTED_SECRET]",
            ),
        ]
    })
}

/// Outbound secret firewall: scrubs both all stored CloudLab vault secrets AND
/// high-confidence credential/key patterns before any text leaves the machine to a cloud LLM
/// or enters logs/chat history.
pub fn redact_secrets_and_patterns(text: &str, secrets: &[String]) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = redact_secrets(text, secrets);
    for (re, replacement) in secret_pattern_regexes() {
        out = re.replace_all(&out, *replacement).into_owned();
    }
    out
}

/// Heuristic check to flag environment variable names that should never be passed
/// through an LLM chat conversation.
pub fn looks_like_secret_key_name(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    [
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "TOKEN",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "CREDENTIAL",
        "DATABASE_URL",
        "REDIS_URL",
        "AUTH",
        "SIGNING_KEY",
        "ACCESS_KEY",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
}

/// Scrub all known secrets (length >= 8) from logs, terminal output, or MCP tool responses.
pub fn redact_secrets(text: &str, secrets: &[String]) -> String {
    if text.is_empty() || secrets.is_empty() {
        return text.to_string();
    }
    let mut out = text.to_string();
    for secret in secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 8 && out.contains(trimmed) {
            out = out.replace(trimmed, "[REDACTED]");
        }
    }
    out
}

/// Produce a non-reversible masked preview string for UI display without exposing plaintext.
pub fn mask_secret_preview(value: &str) -> String {
    let len = value.chars().count();
    if len == 0 {
        return String::new();
    }
    if len <= 8 {
        return "••••••••".into();
    }
    let prefix: String = value.chars().take(3).collect();
    let suffix: String = value.chars().rev().take(3).collect::<String>().chars().rev().collect();
    format!("{}••••••{}", prefix, suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_decrypt() {
        let secret = "sk-live-super-secret-token-1234567890";
        let enc = encrypt_secret(secret).expect("encrypt should succeed");
        #[cfg(target_os = "windows")]
        {
            assert!(enc.starts_with(DPAPI_PREFIX));
            assert!(!enc.contains(secret));
        }
        let dec = decrypt_secret(&enc).expect("decrypt should succeed");
        assert_eq!(dec, secret);
    }

    #[test]
    fn redacts_secrets_from_output() {
        let secrets = vec!["my-super-secret-key-999".to_string(), "short".to_string()];
        let raw = "TOKEN=my-super-secret-key-999 and short ok";
        let clean = redact_secrets(raw, &secrets);
        assert_eq!(clean, "TOKEN=[REDACTED] and short ok");
    }

    #[test]
    fn redacts_patterns_for_outbound_llm_firewall() {
        let sample = "OpenAI sk-proj-abcdefghijklmnopqrstuvwxyz123456\n\
            Google AIzaSyAbCdEfGhIjKlMnOpQrStUvWxYz123456\n\
            DATABASE_URL=postgres://admin:supersecret@127.0.0.1/db\n\
            -----BEGIN OPENSSH PRIVATE KEY-----\nabc123\n-----END OPENSSH PRIVATE KEY-----";
        let scrubbed = redact_secrets_and_patterns(sample, &[]);
        assert!(!scrubbed.contains("sk-proj-"));
        assert!(!scrubbed.contains("AIzaSy"));
        assert!(!scrubbed.contains("supersecret"));
        assert!(!scrubbed.contains("abc123"));
        assert!(scrubbed.contains("[REDACTED_PRIVATE_KEY]"));
    }
}
