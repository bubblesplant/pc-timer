use std::ptr::{self, NonNull};

use windows_sys::Win32::{
    Foundation::{ERROR_NOT_FOUND, GetLastError},
    Security::Credentials::{
        CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
        CredDeleteW, CredFree, CredReadW, CredWriteW,
    },
};

use crate::toolbox_error::CommandError;

struct Credential(NonNull<CREDENTIALW>);

impl Drop for Credential {
    fn drop(&mut self) {
        unsafe { CredFree(self.0.as_ptr().cast()) };
    }
}

impl Credential {
    fn value(&self) -> Option<&str> {
        let value = unsafe { self.0.as_ref() };
        if value.CredentialBlob.is_null()
            || !(1..=CRED_MAX_CREDENTIAL_BLOB_SIZE).contains(&value.CredentialBlobSize)
        {
            return None;
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(value.CredentialBlob, value.CredentialBlobSize as usize)
        };
        std::str::from_utf8(bytes).ok().filter(|value| valid(value))
    }
}

fn valid(secret: &str) -> bool {
    !secret.is_empty()
        && secret.len() <= CRED_MAX_CREDENTIAL_BLOB_SIZE as usize
        && secret.bytes().all(|byte| byte.is_ascii_graphic())
}

fn target_name(target: &str) -> Vec<u16> {
    target.encode_utf16().chain([0]).collect()
}

fn read(target: &str) -> Result<Option<Credential>, CommandError> {
    let target = target_name(target);
    let mut result = ptr::null_mut();
    if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut result) } == 0 {
        return if unsafe { GetLastError() } == ERROR_NOT_FOUND {
            Ok(None)
        } else {
            Err(CommandError::io("无法读取 Windows 凭据管理器。"))
        };
    }
    NonNull::new(result)
        .map(|value| Some(Credential(value)))
        .ok_or_else(|| CommandError::io("Windows 凭据读取结果无效。"))
}

pub(super) fn configured(target: &str) -> Result<bool, CommandError> {
    Ok(read(target)?.is_some_and(|entry| entry.value().is_some()))
}

pub(super) fn load(target: &str) -> Result<Option<String>, CommandError> {
    read(target)?
        .map(|entry| {
            entry
                .value()
                .map(str::to_owned)
                .ok_or_else(|| CommandError::invalid("翻译凭据已损坏，请在设置中替换。"))
        })
        .transpose()
}

pub(super) fn save(target: &str, secret: &str) -> Result<(), CommandError> {
    let secret = secret.trim();
    if !valid(secret) {
        return Err(CommandError::invalid(
            "请输入有效的 Token 或 API Key，不含空格和换行。",
        ));
    }
    let mut target = target_name(target);
    let value = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    if unsafe { CredWriteW(&value, 0) } == 0 {
        return Err(CommandError::io("无法保存到 Windows 凭据管理器。"));
    }
    Ok(())
}

pub(super) fn remove(target: &str) -> Result<(), CommandError> {
    let target = target_name(target);
    if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
        && unsafe { GetLastError() } != ERROR_NOT_FOUND
    {
        return Err(CommandError::io("无法从 Windows 凭据管理器删除凭据。"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_bounded_opaque_tokens() {
        assert!(valid("example_api-token.1+/="));
        assert!(!valid(""));
        assert!(!valid("Bearer example"));
        assert!(!valid("example\nvalue"));
        assert!(!valid(
            &"x".repeat(CRED_MAX_CREDENTIAL_BLOB_SIZE as usize + 1)
        ));
    }
}
