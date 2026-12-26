//! Уведомления Windows об обрыве связи, пока программа не на виду.
use crate::tray;
use std::sync::Mutex;
use tauri::AppHandle;
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// Под этим именем установщик регистрирует программу. Чужим именам Windows уведомления не показывает.
const APP: &str = "io.github.evhenkorolov.multirdp";
/// Нажатие приходит, только пока жив сам объект уведомления.
static LAST: Mutex<Option<ToastNotification>> = Mutex::new(None);

fn escape(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).flat_map(|c| match c {
        '&' => "&amp;".chars().collect::<Vec<_>>(),
        '<' => "&lt;".chars().collect(),
        '>' => "&gt;".chars().collect(),
        '"' => "&quot;".chars().collect(),
        c => vec![c],
    }).collect()
}

/// Новое уведомление заменяет прежнее. `id`: какой стол открыть по нажатию, иначе просто окно.
pub fn show(app: &AppHandle, title: &str, text: &str, id: Option<String>) {
    let xml = format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><audio silent="true"/></toast>"#,
        escape(title), escape(text)
    );
    let app = app.clone();
    std::thread::spawn(move || {
        let run = || -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            toast.SetTag(&HSTRING::from("link"))?;
            toast.Activated(&TypedEventHandler::new(move |_, _| {
                match &id {
                    Some(id) => tray::go(&app, id),
                    None => tray::show(&app),
                }
                Ok(())
            }))?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&toast)?;
            *LAST.lock().unwrap() = Some(toast);
            Ok(())
        };
        let _ = run();
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_do_not_break_markup() {
        assert_eq!(super::escape("Склад <1> & \"2\"\n"), "Склад &lt;1&gt; &amp; &quot;2&quot;");
    }
}
