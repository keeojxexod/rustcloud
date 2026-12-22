//! Filesystem watcher (notify) -> index events and push.
use std::fs;
use std::path::Path;
use std::sync::Arc;


use crate::state::{AppState, FilePathEvent, PushPayload};
use crate::util::*;
use crate::index::*;
fn file_path_event(state: &AppState, path: &Path) -> Option<FilePathEvent> {
    let (user, root) = state
        .user_roots
        .iter()
        .filter(|(_, root)| path.starts_with(root))
        .max_by_key(|(_, root)| root.as_os_str().len())?;
    let relative = path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
    // Temporary upload/assembly files are dotfiles. Like the index, do not
    // expose them to clients or generate refresh events for them.
    if !relative.starts_with(".rustcloud/")
        && !relative.starts_with(".rc-")
        && path
            .file_name()
            .map(|name| name.to_string_lossy().starts_with('.'))
            .unwrap_or(false)
    {
        return None;
    }
    let (area, client_path) = if relative == ".rustcloud/trashbin"
        || relative.starts_with(".rustcloud/trashbin/")
        || relative == ".rc-trashbin"
        || relative.starts_with(".rc-trashbin/")
    {
        ("trash", String::new())
    } else if relative.starts_with(".rustcloud/") || relative.starts_with(".rc-") {
        ("system", String::new())
    } else {
        ("files", relative)
    };
    Some(FilePathEvent {
        user: user.clone(),
        path: client_path,
        area: area.to_string(),
    })
}

/// Storage watcher: once a second compares the file tree snapshot
/// Event-driven storage watcher: native FS events (notify crate),
/// no periodic walks. The index lives in SQLite on disk:
/// memory does not depend on the file count, updates are targeted.
pub(crate) async fn storage_watcher(state: AppState) {
    use notify::Watcher;
    crate::notes::init_folders(&state);
    db_init(&state);
    crate::shares::db_init(&state);
    crate::web_api::db_init(&state);
    crate::notes::db_init(&state);
    // One-time migrations of old directories: .trashbin -> .rc-trashbin ->
    // .rustcloud/trashbin; .rc-versions -> .rustcloud/versions.
    crate::trash::migrate_old_trash(&state);
    crate::versions::migrate_old_versions(&state);
    // The old global preview cache is no longer used (it moved to
    // <user>/.rustcloud/previews) — it is a pure cache, so delete it.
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

    // Bridge from the blocking notify channel into the async world.
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for res in rx {
            if ev_tx.send(res).is_err() {
                break;
            }
        }
    });

    // Notification debounce: at most once per 300 ms, ids accumulate in a set.
    let mut pending_ids: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut pending_paths: std::collections::HashSet<FilePathEvent> = std::collections::HashSet::new();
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
                    if let Some(path_event) = file_path_event(&state, p) {
                        pending_paths.insert(path_event);
                        // The id of the file/folder itself and all ancestors — a targeted
                        // list is enough for the client instead of a full rescan.
                        let mut cur = Some(p.as_path());
                        while let Some(path) = cur {
                            pending_ids.insert(file_id_of(&state, path));
                            cur = path.parent();
                        }
                    }
                }
                if deadline.is_none() {
                    deadline =
                        Some(tokio::time::Instant::now() + std::time::Duration::from_millis(300));
                }
            }
            Some(Err(e)) => eprintln!("watcher: ошибка события: {e}"),
            None => {
                if !pending_ids.is_empty() || !pending_paths.is_empty() {
                    let ids: Vec<u64> = pending_ids.drain().collect();
                    let paths: Vec<FilePathEvent> = pending_paths.drain().collect();
                    eprintln!("watcher: push ({} id, {} paths) WS-клиентам", ids.len(), paths.len());
                    if !ids.is_empty() {
                        let _ = state.push_tx.send(Arc::new(PushPayload::Ids(ids)));
                    }
                    if !paths.is_empty() {
                        let _ = state.push_tx.send(Arc::new(PushPayload::Paths(paths)));
                    }
                }
                deadline = None;
            }
        }
    }
}

// ------------------------------------------------------------------ index (SQLite)
