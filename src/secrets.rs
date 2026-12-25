//! Сохранённые пароли: диспетчер учётных данных Windows.
use windows::core::{Result, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn target(id: &str) -> Vec<u16> {
    wide(&format!("MultiRDP/{id}"))
}

pub fn save(id: &str, user: &str, password: &str) -> Result<()> {
    let (mut target, mut user) = (target(id), wide(user));
    let mut blob = password.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        UserName: PWSTR(user.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }
}

pub fn load(id: &str) -> Option<String> {
    let mut cred = std::ptr::null_mut();
    unsafe {
        CredReadW(PCWSTR(target(id).as_ptr()), CRED_TYPE_GENERIC, None, &mut cred).ok()?;
        let c = &*cred;
        let blob = match c.CredentialBlobSize {
            0 => Vec::new(),
            n => std::slice::from_raw_parts(c.CredentialBlob, n as usize).to_vec(),
        };
        CredFree(cred as *const _);
        String::from_utf8(blob).ok()
    }
}

pub fn forget(id: &str) {
    let _ = unsafe { CredDeleteW(PCWSTR(target(id).as_ptr()), CRED_TYPE_GENERIC, None) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() {
        let id = "test-roundtrip";
        super::save(id, "юзер", "п@роль\"\\").unwrap();
        assert_eq!(super::load(id).as_deref(), Some("п@роль\"\\"));
        super::forget(id);
        assert_eq!(super::load(id), None);
    }
}
