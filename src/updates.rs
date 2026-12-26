//! Обновление с GitHub. Плагин проверяет подпись установщика ключом из tauri.conf.json.
use multirdp_core::{journal::Journal, profiles::Store};
use serde::Serialize;
use std::{sync::Mutex, time::{Duration, Instant}};
use tauri::{async_runtime::block_on, AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, Serialize)]
pub struct Found {
    version: String,
    notes: String,
}

async fn find(app: &AppHandle) -> Result<Option<Update>, String> {
    let fail = |e: tauri_plugin_updater::Error| format!("Не удалось проверить обновления: {e}");
    app.updater().map_err(fail)?.check().await.map_err(fail)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<Found>, String> {
    Ok(find(&app).await?.map(|u| Found { version: u.version, notes: u.body.unwrap_or_default() }))
}

/// Скачивает, проверяет подпись и запускает установщик. Он сам закроет программу и откроет
/// новую версию, а та вернёт прошлые подключения, если это включено в настройках.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let Some(update) = find(&app).await? else { return Ok(()) };
    let (mut got, progress) = (0u64, app.clone());
    let installer = update
        .download(
            move |chunk, total| {
                got += chunk as u64;
                let _ = progress.emit("update-progress", total.map(|t| got * 100 / t.max(1)));
            },
            || {},
        )
        .await
        .map_err(|e| format!("Не удалось скачать обновление: {e}"))?;
    // Установка сразу завершает программу.
    app.state::<Mutex<Journal>>().lock().unwrap().close();
    update.install(installer).map_err(|e| format!("Не удалось установить обновление: {e}"))
}

/// Проверяет обновления в фоне. Ставит само, только когда окно свёрнуто и ничего не открыто.
pub fn run(app: AppHandle) {
    let mut checked: Option<Instant> = None;
    let mut found = false;
    std::thread::sleep(Duration::from_secs(15));
    loop {
        let (enabled, idle) = {
            let state = app.state::<Mutex<Store>>();
            let db = state.lock().unwrap();
            (db.data.settings.auto_update, db.data.open.is_empty())
        };
        if enabled {
            if checked.is_none_or(|t| t.elapsed() > CHECK_EVERY) {
                // Нет сети: попробуем в следующий раз, пользователя не беспокоим.
                if let Ok(result) = block_on(check_update(app.clone())) {
                    checked = Some(Instant::now());
                    found = result.is_some();
                    if let Some(f) = result {
                        let _ = app.emit("update", f);
                    }
                }
            }
            let away = app.get_webview_window("main").is_some_and(|w| w.is_minimized().unwrap_or(false) || !w.is_visible().unwrap_or(true));
            if found && idle && away && block_on(install_update(app.clone())).is_err() {
                found = false;
            }
        }
        std::thread::sleep(Duration::from_secs(120));
    }
}
