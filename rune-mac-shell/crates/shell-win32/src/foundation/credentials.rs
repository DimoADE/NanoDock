//! Single-source-of-truth Windows Credential Manager & DPAPI protection primitives with
//! volatile memory zeroization on sensitive buffers.

use std::fmt;
use std::sync::atomic::{Ordering, compiler_fence};

use windows::Win32::Foundation::{ERROR_NOT_FOUND, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
    CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::{PCWSTR, PWSTR};

use super::utf16::to_wide_nul;

/// Maximum credential blob length enforced by Windows Credential Manager (`2,560` bytes).
pub const MAX_CREDENTIAL_BLOB_BYTES: usize = CRED_MAX_CREDENTIAL_BLOB_SIZE as usize;

/// Structured errors returned by [`WindowsCredentialVault`] and DPAPI helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialVaultError {
    InvalidTarget,
    SecretTooLarge { max_bytes: usize },
    InvalidUtf8,
    OsError(String),
}

impl fmt::Display for CredentialVaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTarget => write!(f, "credential target name must not be empty"),
            Self::SecretTooLarge { max_bytes } => {
                write!(f, "secret exceeds maximum allowed size ({max_bytes} bytes)")
            }
            Self::InvalidUtf8 => write!(f, "stored Windows credential is not valid UTF-8"),
            Self::OsError(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CredentialVaultError {}

/// Overwrites every byte of `buf` using volatile writes so the compiler cannot elide clearing
/// sensitive secrets before deallocation.
pub fn zeroize_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // SAFETY: `byte` is a valid mutable reference inside `buf`.
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

struct CredPointerGuard(*mut CREDENTIALW);

impl Drop for CredPointerGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `CredReadW` and has not been freed yet.
            unsafe {
                let cred = &*self.0;
                if !cred.CredentialBlob.is_null() && cred.CredentialBlobSize > 0 {
                    let slice = std::slice::from_raw_parts_mut(
                        cred.CredentialBlob,
                        cred.CredentialBlobSize as usize,
                    );
                    zeroize_bytes(slice);
                }
                CredFree(self.0.cast());
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

struct LocalAllocGuard {
    ptr: *mut u8,
    len: usize,
    zeroize_on_drop: bool,
}

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: `self.ptr` was allocated by DPAPI via `LocalAlloc` for `self.len` bytes.
            unsafe {
                if self.zeroize_on_drop && self.len > 0 {
                    let slice = std::slice::from_raw_parts_mut(self.ptr, self.len);
                    zeroize_bytes(slice);
                }
                let _ = LocalFree(Some(HLOCAL(self.ptr.cast())));
            }
            self.ptr = std::ptr::null_mut();
        }
    }
}

/// Unified production client for Windows Credential Manager (`CRED_TYPE_GENERIC`).
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsCredentialVault;

impl WindowsCredentialVault {
    /// Writes or overwrites a generic UTF-8 secret under `target_name`.
    pub fn write_generic(
        target_name: &str,
        username: &str,
        secret: &str,
    ) -> Result<(), CredentialVaultError> {
        let target = target_name.trim();
        if target.is_empty() {
            return Err(CredentialVaultError::InvalidTarget);
        }
        let mut secret_bytes = secret.as_bytes().to_vec();
        if secret_bytes.len() > MAX_CREDENTIAL_BLOB_BYTES {
            zeroize_bytes(&mut secret_bytes);
            return Err(CredentialVaultError::SecretTooLarge {
                max_bytes: MAX_CREDENTIAL_BLOB_BYTES,
            });
        }
        let blob_size = u32::try_from(secret_bytes.len()).map_err(|_| {
            zeroize_bytes(&mut secret_bytes);
            CredentialVaultError::SecretTooLarge {
                max_bytes: MAX_CREDENTIAL_BLOB_BYTES,
            }
        })?;
        let mut target_wide = to_wide_nul(target);
        let mut user_wide = to_wide_nul(username.trim());
        let blob_ptr = if secret_bytes.is_empty() {
            std::ptr::null_mut()
        } else {
            secret_bytes.as_mut_ptr()
        };

        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR::from_raw(target_wide.as_mut_ptr()),
            UserName: PWSTR::from_raw(user_wide.as_mut_ptr()),
            CredentialBlobSize: blob_size,
            CredentialBlob: blob_ptr,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };

        // SAFETY: All pointers in `credential` reference stack-owned buffers outliving the call.
        let res = unsafe { CredWriteW(&credential, 0) };
        zeroize_bytes(&mut secret_bytes);
        res.map_err(|err| CredentialVaultError::OsError(format!("CredWriteW failed: {err}")))
    }

    /// Reads a generic UTF-8 secret by `target_name`, returning `Ok(None)` when absent.
    pub fn read_generic(target_name: &str) -> Result<Option<String>, CredentialVaultError> {
        let target = target_name.trim();
        if target.is_empty() {
            return Err(CredentialVaultError::InvalidTarget);
        }
        let target_wide = to_wide_nul(target);
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();

        // SAFETY: `target_wide` is NUL-terminated UTF-16 and `cred_ptr` receives an owned pointer.
        let res = unsafe {
            CredReadW(
                PCWSTR::from_raw(target_wide.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &mut cred_ptr,
            )
        };
        if let Err(err) = res {
            if err.code() == ERROR_NOT_FOUND.to_hresult()
                || WIN32_ERROR::from_error(&err) == Some(ERROR_NOT_FOUND)
            {
                return Ok(None);
            }
            return Err(CredentialVaultError::OsError(format!(
                "CredReadW failed: {err}"
            )));
        }

        let _guard = CredPointerGuard(cred_ptr);
        if cred_ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: `cred_ptr` is valid until `_guard` drops.
        let cred = unsafe { &*cred_ptr };
        if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            return Ok(Some(String::new()));
        }
        // SAFETY: `CredentialBlob` is valid for `CredentialBlobSize` bytes per Win32 contract.
        let raw = unsafe {
            std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
        };
        let secret =
            String::from_utf8(raw.to_vec()).map_err(|_| CredentialVaultError::InvalidUtf8)?;
        Ok(Some(secret))
    }

    /// Deletes a generic entry from Windows Credential Manager (idempotent when absent).
    pub fn delete_generic(target_name: &str) -> Result<(), CredentialVaultError> {
        let target = target_name.trim();
        if target.is_empty() {
            return Err(CredentialVaultError::InvalidTarget);
        }
        let target_wide = to_wide_nul(target);
        // SAFETY: `target_wide` is NUL-terminated UTF-16 for the duration of `CredDeleteW`.
        let res = unsafe {
            CredDeleteW(
                PCWSTR::from_raw(target_wide.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
            )
        };
        match res {
            Ok(()) => Ok(()),
            Err(err)
                if err.code() == ERROR_NOT_FOUND.to_hresult()
                    || WIN32_ERROR::from_error(&err) == Some(ERROR_NOT_FOUND) =>
            {
                Ok(())
            }
            Err(err) => Err(CredentialVaultError::OsError(format!(
                "CredDeleteW failed: {err}"
            ))),
        }
    }
}

/// Encrypts `plaintext` with Windows DPAPI (`CryptProtectData`, current-user scope, no UI prompt)
/// and securely zeroizes temporary input/entropy buffers.
pub fn dpapi_protect(
    plaintext: &[u8],
    entropy: Option<&[u8]>,
) -> Result<Vec<u8>, CredentialVaultError> {
    let mut in_buf = plaintext.to_vec();
    let in_len = u32::try_from(in_buf.len()).map_err(|_| {
        zeroize_bytes(&mut in_buf);
        CredentialVaultError::OsError("DPAPI plaintext exceeds u32::MAX bytes".to_owned())
    })?;
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: in_len,
        pbData: if in_len == 0 {
            std::ptr::null_mut()
        } else {
            in_buf.as_mut_ptr()
        },
    };

    let mut entropy_buf = entropy.map(<[u8]>::to_vec);
    let entropy_blob = match entropy_buf.as_mut() {
        Some(buf) => {
            let len = u32::try_from(buf.len()).map_err(|_| {
                zeroize_bytes(&mut in_buf);
                zeroize_bytes(buf);
                CredentialVaultError::OsError("DPAPI entropy exceeds u32::MAX bytes".to_owned())
            })?;
            Some(CRYPT_INTEGER_BLOB {
                cbData: len,
                pbData: if len == 0 {
                    std::ptr::null_mut()
                } else {
                    buf.as_mut_ptr()
                },
            })
        }
        None => None,
    };

    let mut data_out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: All blobs reference valid stack buffers for the duration of `CryptProtectData`.
    let res = unsafe {
        CryptProtectData(
            &data_in,
            PCWSTR::null(),
            entropy_blob
                .as_ref()
                .map(|blob| blob as *const CRYPT_INTEGER_BLOB),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
    };
    zeroize_bytes(&mut in_buf);
    if let Some(buf) = entropy_buf.as_mut() {
        zeroize_bytes(buf);
    }
    res.map_err(|err| CredentialVaultError::OsError(format!("CryptProtectData failed: {err}")))?;

    let _guard = LocalAllocGuard {
        ptr: data_out.pbData,
        len: data_out.cbData as usize,
        zeroize_on_drop: false,
    };
    if data_out.pbData.is_null() || data_out.cbData == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: `data_out` is valid for `cbData` bytes until `_guard` drops.
    let out_bytes =
        unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) }.to_vec();
    Ok(out_bytes)
}

/// Decrypts bytes previously protected by [`dpapi_protect`] and zeroizes the OS plaintext buffer
/// before releasing it via `LocalFree`.
pub fn dpapi_unprotect(
    ciphertext: &[u8],
    entropy: Option<&[u8]>,
) -> Result<Vec<u8>, CredentialVaultError> {
    let mut in_buf = ciphertext.to_vec();
    let in_len = u32::try_from(in_buf.len()).map_err(|_| {
        CredentialVaultError::OsError("DPAPI ciphertext exceeds u32::MAX bytes".to_owned())
    })?;
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: in_len,
        pbData: if in_len == 0 {
            std::ptr::null_mut()
        } else {
            in_buf.as_mut_ptr()
        },
    };

    let mut entropy_buf = entropy.map(<[u8]>::to_vec);
    let entropy_blob = match entropy_buf.as_mut() {
        Some(buf) => {
            let len = u32::try_from(buf.len()).map_err(|_| {
                zeroize_bytes(buf);
                CredentialVaultError::OsError("DPAPI entropy exceeds u32::MAX bytes".to_owned())
            })?;
            Some(CRYPT_INTEGER_BLOB {
                cbData: len,
                pbData: if len == 0 {
                    std::ptr::null_mut()
                } else {
                    buf.as_mut_ptr()
                },
            })
        }
        None => None,
    };

    let mut data_out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: All blobs reference valid stack buffers for the duration of `CryptUnprotectData`.
    let res = unsafe {
        CryptUnprotectData(
            &data_in,
            None,
            entropy_blob
                .as_ref()
                .map(|blob| blob as *const CRYPT_INTEGER_BLOB),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
    };
    if let Some(buf) = entropy_buf.as_mut() {
        zeroize_bytes(buf);
    }
    res.map_err(|err| {
        CredentialVaultError::OsError(format!("CryptUnprotectData failed: {err}"))
    })?;

    let _guard = LocalAllocGuard {
        ptr: data_out.pbData,
        len: data_out.cbData as usize,
        zeroize_on_drop: true,
    };
    if data_out.pbData.is_null() || data_out.cbData == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: `data_out` is valid for `cbData` bytes; `_guard` zeroizes and frees it on drop.
    let out_bytes =
        unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) }.to_vec();
    Ok(out_bytes)
}
