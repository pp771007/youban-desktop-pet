//! 機密資料（目前只有氣象署的授權碼）存在 Windows 認證管理員，不放設定檔：
//! `config.json` 是一般文字檔，玩家會整份複製、貼給別人看設定；認證管理員只有這個 Windows 帳號讀得到，
//! 控制台的「認證管理員 → Windows 認證」裡也看得到、刪得掉。
//! 設定程式寫、核心讀。

use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
    CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

/// 認證管理員裡的名稱，跟視窗類別、登錄值一樣用 `YoubanDesktopPet` 開頭。
pub const CWA_KEY: &str = "YoubanDesktopPet/cwa-key";

pub fn read(name: &str) -> Option<String> {
    let target = HSTRING::from(name);
    let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        CredReadW(&target, CRED_TYPE_GENERIC, None, &mut cred).ok()?;
        let c = &*cred;
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let wide: Vec<u16> = blob
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        CredFree(cred as *const _);
        String::from_utf16(&wide).ok()
    }
}

/// 存進去；空字串 = 刪掉。
pub fn write(name: &str, value: &str) -> windows::core::Result<()> {
    if value.is_empty() {
        return delete(name);
    }
    let mut target: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut blob: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }
}

/// 刪掉；本來就沒有也算成功。
pub fn delete(name: &str) -> windows::core::Result<()> {
    match unsafe { CredDeleteW(&HSTRING::from(name), CRED_TYPE_GENERIC, None) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_read_delete_round_trip() {
        let name = "YoubanDesktopPet/test-secret";
        write(name, "abc-123").unwrap();
        assert_eq!(read(name).as_deref(), Some("abc-123"));
        write(name, "").unwrap();
        assert_eq!(read(name), None);
        delete(name).unwrap();
    }
}
