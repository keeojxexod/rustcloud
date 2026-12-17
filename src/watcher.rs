//! Наблюдатель файловой системы (notify) -> события индекса и push.
use std::fs;
use std::sync::Arc;


use crate::state::{AppState, PushPayload};
use crate::util::*;
use crate::index::*;
/// Наблюдатель хранилища: раз в секунду сравнивает снимок дерева файлов
/// Событийный наблюдатель хранилища: нативные события ФС (notify crate),
/// никаких периодических обходов. Индекс живёт в SQLite на диске:
/// память не зависит от числа файлов, обновления точечные.
pub(crate) async fn storage_watcher(state: AppState) {
    use notify::Watcher;
    db_init(&state);
    crate::shares::db_init(&state);
    // Разовые миграции старых каталогов: .trashbin -> .rc-trashbin ->
    // .rustcloud/trashbin; .rc-versions -> .rustcloud/versions.
    crate::trash::migrate_old_trash(&state);
    crate::versions::migrate_old_versions(&state);
    // Старый глобальный кэш превью больше не используется (переехал
    // в <user>/.rustcloud/previews) — это чистый кэш, удаляем.
    let _ = fs::remove_dir_all(state.data_dir.join("previews"));
    let (tx, rx) = std::sync::mpsc::channel();
    let mut watcher = match notify::recommended_watcher(move |res| {
        let _ = tx.send(res);
    }) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("watcher: не удалось запустить наблюдение ФС: {e}");
            return;
        }
    };
    for root in state.all_roots() {
        if let Err(e) = watcher.watch(&root, notify::RecursiveMode::Recursive) {
            eprintln!("watcher: не удалось наблюдать {}: {e}", root.display());
        }
    }

    // Мост из блокирующего канала notify в async-мир.
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for res in rx {
            if ev_tx.send(res).is_err() {
                break;
            }
        }
    });

    // Дебаунс уведомлений: не чаще раза в 300 мс, id копятся в набор.
    let mut pending_ids: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut deadline: Option<tokio::time::Instant> = None;
    loop {
        let ev = match deadline {
            Some(dl) => tokio::time::timeout_at(dl, ev_rx.recv()).await.ok().flatten(),
            None => ev_rx.recv().await,
        };
        match ev {
            Some(Ok(event)) => {
                apply_event(&state, &event);
                for p in &event.paths {
                    // id самого файла/папки и всех предков — клиенту достаточно
                    // точечного списка вместо полного рескана.
                    let mut cur = Some(p.as_path());
                    while let Some(path) = cur {
                        pending_ids.insert(file_id_of(&state, path));
                        cur = path.parent();
                    }
                }
                if deadline.is_none() {
                    deadline =
                        Some(tokio::time::Instant::now() + std::time::Duration::from_millis(300));
                }
            }
            Some(Err(e)) => eprintln!("watcher: ошибка события: {e}"),
            None => {
                if !pending_ids.is_empty() {
                    let ids: Vec<u64> = pending_ids.drain().collect();
                    eprintln!("watcher: push ({} id) WS-клиентам", ids.len());
                    let payload = Arc::new(PushPayload::Ids(ids));
                    let n = state.push_tx.send(payload).unwrap_or(0);
                    let _ = n;
                }
                deadline = None;
            }
        }
    }
}

// ------------------------------------------------------------------ индекс (SQLite)

