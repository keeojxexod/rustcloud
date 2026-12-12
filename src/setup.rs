//! Первичная настройка: терминальный мастер, печать адресов, тихий режим.
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) struct Setup {
    pub(crate) username: String,
    pub(crate) pass_hash: String,
    /// None — использовать стандартный корень storage_root/<логин>.
    pub(crate) folder: Option<PathBuf>,
}

pub(crate) fn read_line(prompt: &str) -> String {    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).unwrap_or(0) == 0 {
        panic!("stdin закрыт — интерактивная настройка невозможна (используй config.json или --root/--user)");
    }
    line.trim().to_string()
}

pub(crate) fn read_password(prompt: &str) -> String {    loop {
        let p = rpassword::prompt_password(prompt).unwrap_or_default();
        if !p.is_empty() {
            return p;
        }
        println!("Пароль не может быть пустым.");
    }
}

/// Опрос данных нового пользователя (режим --adduser): имя, пароль, папка.
/// `existing` — уже занятые имена, чтобы сразу предупредить о перезаписи.
pub(crate) fn prompt_new_user(existing: &[String]) -> Setup {
    println!();
    println!("=== Новый пользователь Rustcloud ===");
    let username = loop {
        let u = read_line("Имя пользователя: ");
        if u.is_empty() || u.contains('/') || u.contains('\\') {
            println!("Имя не может быть пустым или содержать / \\");
            continue;
        }
        if existing.iter().any(|e| e.eq_ignore_ascii_case(&u)) {
            println!("Пользователь {u} уже существует — пароль и папка будут перезаписаны.");
        }
        break u;
    };
    let password = loop {
        let p = read_password("Пароль: ");
        let p2 = read_password("Повтор пароля: ");
        if p == p2 {
            break p;
        }
        println!("Пароли не совпадают, попробуйте ещё раз.");
    };
    let folder = loop {
        let raw = read_line("Папка, которую будем раздавать (Enter — по умолчанию): ");
        if raw.is_empty() {
            break None;
        }
        let f = PathBuf::from(raw);
        match std::fs::create_dir_all(&f) {
            Ok(_) => {
                let c = f.canonicalize().unwrap_or(f);
                // Срезаем префикс \\?\, который Windows добавляет при canonicalize.
                let s = c.display().to_string();
                break Some(std::path::PathBuf::from(
                    s.strip_prefix(r"\\?\").map(|s| s.to_string()).unwrap_or(s),
                ));
            }
            Err(e) => println!("Не удалось создать папку: {e}"),
        }
    };
    Setup {
        username,
        pass_hash: crate::users::hash_password(&password),
        folder,
    }
}

/// Терминальный мастер первого запуска.
pub(crate) fn run_wizard(default_root: &Path) -> Setup {
    println!();
    println!("=== Первый запуск Rustcloud ===");
    let username = loop {
        let u = read_line("Имя администратора: ");
        if !u.is_empty() && !u.contains('/') && !u.contains('\\') {
            break u;
        }
        println!("Имя не может быть пустым или содержать / \\");
    };
    let password = loop {
        let p = read_password("Пароль: ");
        let p2 = read_password("Повтор пароля: ");
        if p == p2 {
            break p;
        }
        println!("Пароли не совпадают, попробуйте ещё раз.");
    };
    let folder = loop {
        let raw = read_line(&format!(
            "Общая папка хранилища [{}]: ",
            default_root.display()
        ));
        if raw.is_empty() {
            break None;
        }
        let f = PathBuf::from(raw);
        match std::fs::create_dir_all(&f) {
            Ok(_) => {
                let f = f.canonicalize().unwrap_or(f);
                break Some(f);
            }
            Err(e) => println!("Не удалось создать папку: {e}"),
        }
    };
    println!(
        "Сканирую папку {} ...",
        folder.as_ref().unwrap_or(&default_root.to_path_buf()).display()
    );
    Setup {
        username,
        pass_hash: crate::users::hash_password(&password),
        folder,
    }
}

/// Печатает адреса, по которым можно подключаться клиентами.
pub(crate) fn print_addresses(port: u16) {
    let mut ips: Vec<String> = Vec::new();
    if let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0") {
        // Соединение никуда не отправляет пакет, только выбирает маршрут и локальный адрес.
        for host in ["8.8.8.8:80", "192.168.0.1:80"] {
            if s.connect(host).is_ok() {
                if let Ok(local) = s.local_addr() {
                    let ip = local.ip().to_string();
                    if !ips.contains(&ip) {
                        ips.push(ip);
                    }
                }
            }
        }
    }
    println!();
    println!("Теперь можно подключаться клиентами:");
    if ips.is_empty() {
        println!("  http://127.0.0.1:{port}/");
    } else {
        for ip in &ips {
            println!("  http://{ip}:{port}/");
        }
    }
    println!();
}

/// Предложить тихий режим после настройки. true — перезапуститься без окна.
pub(crate) fn offer_quiet() -> bool {
    matches!(
        read_line("Запустить в тихом режиме (без окна консоли, логи в rustcloud.log)? [Y/n]: ").as_str(),
        "" | "y" | "Y" | "д" | "Д"
    )
}

/// Перезапуск себя в фоне: окно консоли не создаётся, stdout/stderr -> rustcloud.log.
///
/// PID-файл и остановка: как в docker/nginx — при старте сервер пишет свой PID
/// в <data_dir>/rustcloud.pid, `rustcloud stop` читает его и посылает сигнал.
pub(crate) fn write_pid_file(data_dir: &Path) {
    let _ = std::fs::write(data_dir.join("rustcloud.pid"), std::process::id().to_string());
}

pub(crate) fn remove_pid_file(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join("rustcloud.pid"));
}

/// `rustcloud stop`: корректно завершить запущенный сервер.
pub(crate) fn stop_server(data_dir: &Path) {
    let pid_file = data_dir.join("rustcloud.pid");
    let parsed = std::fs::read_to_string(&pid_file).ok().map(|s| s.trim().to_string());
    let pid = match parsed.and_then(|s| s.parse::<u32>().ok()) {
        Some(p) => p,
        None => {
            println!("PID-файл не найден ({}). Сервер не запущен или запущен без него.", pid_file.display());
            return;
        }
    };
    #[cfg(windows)]
    {
        let status = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string()])
            .status();
        match status {
            Ok(s) if s.success() => println!("Сигнал остановки отправлен (PID {pid})."),
            _ => {
                // Без /F консольное приложение может проигнорировать WM_CLOSE.
                let _ = std::process::Command::new("taskkill")
                    .args(["/F", "/PID", &pid.to_string()])
                    .status();
                println!("Процесс PID {pid} остановлен.");
            }
        }
    }
    #[cfg(not(windows))]
    {
        // SIGTERM: сервер завершает работу штатно (graceful shutdown).
        let r = unsafe { libc_kill(pid as i32, 15) };
        if r == 0 {
            println!("SIGTERM отправлен (PID {pid}).");
        } else {
            println!("Не удалось отправить сигнал процессу {pid} (нет прав или уже завершён).");
        }
    }
    let _ = std::fs::remove_file(&pid_file);
}

#[cfg(not(windows))]
unsafe fn libc_kill(pid: i32, sig: i32) -> i32 {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    kill(pid, sig)
}

#[cfg(windows)]
pub(crate) fn relaunch_quiet(data_dir: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return false,
    };
    let log_path = data_dir.join("rustcloud.log");
    let log = match std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let log_err = match log.try_clone() {
        Ok(f) => f,
        Err(_) => return false,
    };
    Command::new(exe)
        .arg("--daemon")
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
pub(crate) fn relaunch_quiet(_data_dir: &Path) -> bool {
    // На не-Windows тихий режим не нужен: сервер и так запускают из терминала.
    false
}
