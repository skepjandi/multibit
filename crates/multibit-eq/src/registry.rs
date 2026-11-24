//! `readRegString` / `readRegDWORD` backing: the Windows registry, or an explanatory error.

use crate::expr::Registry;

#[cfg(not(windows))]
pub fn system() -> Box<dyn Registry> {
    Box::new(crate::expr::NoRegistry)
}

#[cfg(windows)]
pub fn system() -> Box<dyn Registry> {
    Box::new(windows_registry::WindowsRegistry)
}

#[cfg(windows)]
mod windows_registry {
    use crate::expr::{ExprError, Registry};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS,
        RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };

    pub struct WindowsRegistry;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn split(key: &str) -> Result<(HKEY, &str), ExprError> {
        let (root, sub) = key.split_once(['\\', '/']).unwrap_or((key, ""));
        let hive = match root.to_ascii_uppercase().as_str() {
            "HKEY_LOCAL_MACHINE" | "HKLM" => HKEY_LOCAL_MACHINE,
            "HKEY_CURRENT_USER" | "HKCU" => HKEY_CURRENT_USER,
            "HKEY_CLASSES_ROOT" | "HKCR" => HKEY_CLASSES_ROOT,
            "HKEY_USERS" | "HKU" => HKEY_USERS,
            other => return Err(ExprError(format!("unknown registry hive '{other}'"))),
        };
        Ok((hive, sub))
    }

    impl Registry for WindowsRegistry {
        fn read_string(&self, key: &str, value: &str) -> Result<String, ExprError> {
            let (hive, sub) = split(key)?;
            let (sub, name) = (wide(sub), wide(value));
            let mut bytes = 0u32;
            // SAFETY: both strings are NUL-terminated and outlive the calls; the buffer is sized
            // by the first call.
            unsafe {
                let size_call = RegGetValueW(
                    hive,
                    PCWSTR(sub.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    None,
                    Some(&mut bytes),
                );
                if size_call != ERROR_SUCCESS {
                    return Err(ExprError(format!(
                        "cannot read registry value {key}\\{value}"
                    )));
                }
                let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
                let read = RegGetValueW(
                    hive,
                    PCWSTR(sub.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&mut bytes),
                );
                if read != ERROR_SUCCESS {
                    return Err(ExprError(format!(
                        "cannot read registry value {key}\\{value}"
                    )));
                }
                let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
                Ok(String::from_utf16_lossy(&buffer[..end]))
            }
        }

        fn read_dword(&self, key: &str, value: &str) -> Result<i64, ExprError> {
            let (hive, sub) = split(key)?;
            let (sub, name) = (wide(sub), wide(value));
            let mut data = 0u32;
            let mut bytes = std::mem::size_of::<u32>() as u32;
            // SAFETY: `data` is a valid 4-byte destination for a REG_DWORD.
            let status = unsafe {
                RegGetValueW(
                    hive,
                    PCWSTR(sub.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&mut data as *mut u32).cast()),
                    Some(&mut bytes),
                )
            };
            if status != ERROR_SUCCESS {
                return Err(ExprError(format!(
                    "cannot read registry value {key}\\{value}"
                )));
            }
            Ok(i64::from(data))
        }
    }
}
