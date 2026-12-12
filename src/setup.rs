//! Первичная настройка: терминальный мастер, печать адресов, тихий режим.
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) struct Setup {
    pub(crate) username: String,
    pub(crate) pass_hash: String,
    pub(crate) folder: PathBuf,
}

fn read_line(prompt: &str) -> String {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).unwrap_or(0) == 0 {
        panic!("stdin закрыт — интерактивная настройка невозможна (используй config.json или --root/--user)");
    }
    line.trim().to_string()
}

fn read_password(prompt: &str) -> String {
    loop {
        let p = rpassword::prompt_password(prompt).unwrap_or_default();
        if !p.is_empty() {
            return p;
        }
        println!("Пароль не может быть пустым.");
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
            "Папка для синхронизации [{}]: ",
            default_root.display()
        ));
        let f = if raw.is_empty() {
            default_root.to_path_buf()
        } else {
            PathBuf::from(raw)
        };
        match std::fs::create_dir_all(&f) {
            Ok(_) => break f.canonicalize().unwrap_or(f),
            Err(e) => println!("Не удалось создать папку: {e}"),
        }
    };
    println!("Сканирую папку {} ...", folder.display());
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
#[cfg(windows)]
pub(crate) fn relaunch_quiet() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return false,
    };
    let log_path = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("rustcloud.log");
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
pub(crate) fn relaunch_quiet() -> bool {
    // На не-Windows тихий режим не нужен: сервер и так запускают из терминала.
    false
}
