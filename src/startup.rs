//! Запуск вместе с Windows: строка в разделе Run текущего пользователя.
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::*;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Сюда диспетчер задач записывает, что пользователь отключил автозапуск.
const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
/// Это же имя убирает установщик при удалении программы.
pub const NAME: &str = "MultiRDP";
pub const ARG: &str = "--tray";

pub fn enabled(name: &str) -> bool {
    let name = HSTRING::from(name);
    let there = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, &name, RRF_RT_REG_SZ, None, None, None) }.is_ok();
    let (mut flags, mut size) = ([0u8; 12], 12u32);
    let known = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, APPROVED, &name, RRF_RT_REG_BINARY, None, Some(flags.as_mut_ptr() as _), Some(&mut size))
    }
    .is_ok();
    // Нечётный первый байт: отключено в диспетчере задач.
    there && !(known && flags[0] & 1 == 1)
}

pub fn set(name: &str, on: bool) -> Result<()> {
    let name = HSTRING::from(name);
    let drop = |key: PCWSTR| match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &name) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        e => e.ok(),
    };
    drop(APPROVED)?;
    if !on {
        return drop(RUN);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let line: Vec<u16> = format!("\"{}\" {ARG}", exe.display()).encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &name, REG_SZ.0, Some(line.as_ptr() as _), line.len() as u32 * 2) }.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_on_and_off() {
        let name = "MultiRDP-test-startup";
        set(name, true).unwrap();
        assert!(enabled(name));
        set(name, false).unwrap();
        assert!(!enabled(name));
        set(name, false).unwrap();
    }
}
