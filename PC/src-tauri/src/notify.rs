//! Notifikasi bawaan Windows (toast): tampil di atas jendela apa pun, ikut Pusat Notifikasi dan
//! Focus Assist Windows, dan tidak memakai jendela WebView sendiri (jadi tanpa tambahan memori).
//!
//! Aplikasi yang tidak dipasang lewat Store perlu dikenal Windows lewat "AppUserModelID"; itu
//! didaftarkan di registry pengguna (HKCU) sekali saat mulai, tanpa hak administrator.

use serde_json::Value;
use tauri::AppHandle;

#[cfg(windows)]
pub const AUMID: &str = "XYZInstitut.DeckCraft";

/// Aman untuk disisipkan ke XML.
pub fn xml_esc(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(400)
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

pub fn toast_xml(title: &str, body: &str, sound: bool, long: bool) -> String {
    format!(
        "<toast{}><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>{}</toast>",
        if long { " duration=\"long\"" } else { "" },
        xml_esc(title),
        xml_esc(body),
        if sound { "<audio src=\"ms-winsoundevent:Notification.Default\"/>" } else { "<audio silent=\"true\"/>" },
    )
}

/// Daftarkan nama dan ikon DeckCraft untuk notifikasi (sekali saat mulai).
pub fn register(app: &AppHandle) {
    #[cfg(windows)]
    {
        use windows::core::{w, PCWSTR};
        use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let key = wide(&format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
        let set = |name: PCWSTR, val: &str| unsafe {
            let v = wide(val);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), name, REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32);
        };
        set(w!("DisplayName"), "DeckCraft");
        if let Some(ico) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("icon.ico"))).filter(|p| p.exists()) {
            set(w!("IconUri"), &ico.to_string_lossy());
        }
    }
    #[cfg(not(windows))]
    let _ = app;
    #[cfg(windows)]
    let _ = app;
}

/// Tampilkan notifikasi. `data` dikirim balik lewat event `notify-click` ke bilah saat diklik.
/// Mengembalikan `false` bila ditahan (layar penuh/presentasi) atau tidak didukung.
#[tauri::command(async)]
pub fn notify_show(app: AppHandle, title: String, body: String, sound: bool, long: bool, dnd: bool, data: Value) -> Result<bool, String> {
    #[cfg(windows)]
    {
        use tauri::Emitter;
        use windows::core::{IInspectable, HSTRING};
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::Foundation::TypedEventHandler;
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
        if dnd && crate::win::busy_fullscreen() {
            return Ok(false);
        }
        let e = |x: windows::core::Error| x.message().to_string();
        let doc = XmlDocument::new().map_err(e)?;
        doc.LoadXml(&HSTRING::from(toast_xml(&title, &body, sound, long))).map_err(e)?;
        let t = ToastNotification::CreateToastNotification(&doc).map_err(e)?;
        let a = app.clone();
        t.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            let _ = a.emit_to("main", "notify-click", data.clone());
            Ok(())
        }))
        .map_err(e)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID)).map_err(e)?.Show(&t).map_err(e)?;
        // pegangan disimpan sebentar supaya klik pada notifikasi masih sampai ke sini
        static KEEP: std::sync::Mutex<Vec<ToastNotification>> = std::sync::Mutex::new(Vec::new());
        let mut k = KEEP.lock().unwrap_or_else(|e| e.into_inner());
        k.push(t);
        if k.len() > 12 {
            k.remove(0);
        }
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, toast_xml(&title, &body, sound, long), dnd, data);
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_aman() {
        let x = toast_xml("<b>A & B</b>", "\"kutip\"\u{7}", false, true);
        assert!(x.contains("&lt;b&gt;A &amp; B") && x.contains("&quot;kutip&quot;<"));
        assert!(x.contains("duration=\"long\"") && x.contains("silent"));
    }
}
