//! Исполнитель действий каталога: применяет одно действие к живой системе,
//! проверяет его текущее состояние и записывает данные для отката.

use serde::{Deserialize, Serialize};

use crate::catalog::{Action, ActionKind, When};
use crate::sys::ps_quote;
use crate::sys::reg::{self, Root, ValueData};

/// Состояние действия на системе (для предпросмотра).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Уже применено.
    Applied,
    /// Ещё не применено — будет изменено.
    Pending,
    /// Проверить дёшево нельзя (задача, пакет, команда).
    Unknown,
    /// Неприменимо на этой системе (например, такой службы нет).
    NotApplicable,
}

/// Запись для отката одного изменения.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Undo {
    Reg {
        root: Root,
        subpath: String,
        name: String,
        prev: Option<reg::RawValue>,
    },
    /// Ключ создан нами — при откате удаляется, если в нём не осталось чужих значений.
    KeyCreated {
        root: Root,
        subpath: String,
    },
    Task {
        task: String,
        enable: bool,
    },
    Feature {
        feature: String,
        enable: bool,
    },
    Run {
        cmd: String,
        shell: String,
    },
}

impl Undo {
    /// Компонент заново качается через Windows Update: это бывает и по 20 минут.
    pub fn downloads(&self) -> bool {
        matches!(self, Undo::Run { cmd, .. } if cmd.contains("Add-WindowsCapability"))
    }

    /// Что именно откатывается — для сообщений об ошибках.
    pub fn describe(&self, l: crate::i18n::Lang) -> String {
        match self {
            Undo::Reg { root, subpath, name, .. } => {
                let name = if name.is_empty() { "(Default)" } else { name.as_str() };
                format!("{root:?}\\{subpath}\\{name}")
            }
            Undo::KeyCreated { root, subpath } => format!("{root:?}\\{subpath}"),
            Undo::Task { task, .. } => format!("{} {task}", l.tr("Завдання", "Task")),
            Undo::Feature { feature, .. } => format!("{} {feature}", l.tr("Компонент", "Feature")),
            Undo::Run { cmd, .. } if self.downloads() => {
                // Имена возможностей стоят в кавычках: 'Media.WindowsMediaPlayer~~~~0.0.12.0'.
                let names: Vec<&str> = cmd
                    .split('\'')
                    .skip(1)
                    .step_by(2)
                    .map(|n| n.split('~').next().unwrap_or(n))
                    .collect();
                format!(
                    "{} {} — {}",
                    l.tr("Компонент", "Feature"),
                    names.join(", "),
                    l.tr("завантаження з Windows Update, буває до пів години", "downloading from Windows Update, can take up to half an hour")
                )
            }
            Undo::Run { cmd, .. } => {
                let short: String = cmd.chars().take(80).collect();
                format!("{} {short}", l.tr("Команда", "Command"))
            }
        }
    }
}

/// Относится ли действие к живой системе.
pub fn applies_live(a: &Action) -> bool {
    matches!(a.when(), When::Both | When::Live)
}

/// Относится ли действие к офлайн-образу.
pub fn applies_image(a: &Action) -> bool {
    matches!(a.when(), When::Both | When::Image)
}

/// Значение реестра из полей действия.
fn value_of(a: &Action) -> Option<ValueData> {
    if let Some(v) = a.dword {
        Some(ValueData::Dword(v as u32))
    } else if let Some(v) = a.qword {
        Some(ValueData::Qword(v as u64))
    } else if let Some(s) = &a.sz {
        Some(ValueData::Sz(s.clone()))
    } else if let Some(s) = &a.expand {
        Some(ValueData::Expand(s.clone()))
    } else if let Some(list) = &a.multi {
        Some(ValueData::Multi(list.clone()))
    } else {
        a.binary.as_ref().map(|h| ValueData::Binary(reg::parse_hex(h)))
    }
}

/// start = auto|delayed|manual|disabled → (Start, DelayedAutostart).
fn service_start(start: &str) -> (u32, u32) {
    match start.to_lowercase().as_str() {
        "auto" | "automatic" => (2, 0),
        "delayed" | "delayed-auto" => (2, 1),
        "manual" | "demand" => (3, 0),
        "boot" => (0, 0),
        "system" => (1, 0),
        _ => (4, 0), // disabled
    }
}

/// Текущее состояние действия (быстрые проверки — только реестр и службы).
pub fn status(a: &Action) -> Status {
    match a.kind() {
        ActionKind::Reg => {
            let Some((root, sub)) = a.reg.as_deref().and_then(reg::split) else {
                return Status::Unknown;
            };
            let name = a.name.clone().unwrap_or_default();
            if a.delete {
                let gone = if a.name.is_some() {
                    reg::read_raw(root, &sub, &name).is_none()
                } else {
                    !reg::key_exists(root, &sub)
                };
                return if gone { Status::Applied } else { Status::Pending };
            }
            match (value_of(a), reg::read_raw(root, &sub, &name)) {
                (Some(target), Some(cur)) => {
                    let t = target.raw();
                    if t.vtype == cur.vtype && t.bytes == cur.bytes {
                        Status::Applied
                    } else {
                        Status::Pending
                    }
                }
                (Some(_), None) => Status::Pending,
                _ => Status::Unknown,
            }
        }
        ActionKind::Service => {
            let Some(svc) = &a.service else { return Status::Unknown };
            let (want, _) = service_start(a.start.as_deref().unwrap_or("disabled"));
            let sub = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
            if !reg::key_exists(Root::Hklm, &sub) {
                return Status::NotApplicable;
            }
            match reg::read_raw(Root::Hklm, &sub, "Start") {
                Some(raw) if raw.bytes.len() >= 4 => {
                    let cur = u32::from_le_bytes([raw.bytes[0], raw.bytes[1], raw.bytes[2], raw.bytes[3]]);
                    if cur == want {
                        Status::Applied
                    } else {
                        Status::Pending
                    }
                }
                _ => Status::Unknown,
            }
        }
        // Команда с проверкой: проверка только читает систему.
        ActionKind::Run => {
            let Some(check) = &a.check else { return Status::Unknown };
            match os::run(a.shell.as_deref().unwrap_or("cmd"), check) {
                Ok(out) if check_says_applied(&out) => Status::Applied,
                Ok(_) => Status::Pending,
                Err(_) => Status::Unknown,
            }
        }
        _ => Status::Unknown,
    }
}

/// Применяет действие к живой системе. Записи отката добавляются в `undos` по мере
/// изменений: если действие упало на полпути, уже сделанное всё равно можно откатить.
pub fn apply(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    match a.kind() {
        ActionKind::Reg => apply_reg(a, undos),
        ActionKind::Service => apply_service(a, undos),
        ActionKind::Task => apply_task(a, undos),
        ActionKind::Feature => apply_feature(a, undos),
        ActionKind::Appx => remove_appx(&[a.appx.clone().ok_or("немає назви пакета")?]),
        ActionKind::Capability => apply_capability(a, undos),
        ActionKind::Run => apply_run(a, undos),
        ActionKind::Unknown => Err("невідома дія".into()),
    }
}

fn apply_reg(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    let (root, sub) = a
        .reg
        .as_deref()
        .and_then(reg::split)
        .ok_or_else(|| format!("поганий шлях реєстру: {:?}", a.reg))?;
    let name = a.name.clone().unwrap_or_default();

    // Уже так, как нужно, — ничего не пишем и в журнал не добавляем. Так уже
    // применённый твик не падает на защищённом ключе (например, политика виджетов
    // Dsh, которую установщик записал от SYSTEM), а журнал отката хранит только
    // настоящие изменения.
    if status(a) == Status::Applied {
        return Ok(());
    }

    if a.delete && a.name.is_none() {
        // Целый ключ сначала сохраняем в .reg рядом с журналом: не сохранился — не удаляем.
        let backup = export_key(root, &sub)?;
        undos.push(Undo::Run {
            cmd: format!("reg import \"{backup}\""),
            shell: "cmd".into(),
        });
        return reg::delete_key(root, &sub).map_err(|e| e.to_string());
    }

    let prev = reg::read_raw(root, &sub, &name);
    if a.delete {
        reg::delete_value(root, &sub, &name).map_err(|e| e.to_string())?;
    } else {
        let data = value_of(a).ok_or("у реєстрового запису немає значення")?;
        // Запоминаем самый верхний ключ, которого ещё нет: при откате удалим его.
        let created = topmost_missing(root, &sub);
        if let Err(e) = reg::write(root, &sub, &name, &data) {
            if let Some(created) = created {
                let _ = reg::delete_key_if_empty(root, &created);
            }
            return Err(e.to_string());
        }
        if let Some(subpath) = created {
            undos.push(Undo::KeyCreated { root, subpath });
        }
    }
    undos.push(Undo::Reg {
        root,
        subpath: sub,
        name,
        prev,
    });
    Ok(())
}

/// Сохраняет ключ со всем содержимым в .reg в папке журналов. Возвращает путь к файлу.
fn export_key(root: Root, sub: &str) -> Result<String, String> {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = crate::sys::backup_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = dir.join(format!("key-{stamp}-{n}.reg"));
    let root = match root {
        Root::Hklm => "HKLM",
        Root::Hkcu => "HKCU",
        Root::Hkcr => "HKCR",
        Root::Hku => "HKU",
    };
    os::run("cmd", &format!("reg export \"{root}\\{sub}\" \"{}\" /y", file.display()))
        .map_err(|e| format!("не вдалося зберегти копію ключа, тому його не видалено: {e}"))?;
    Ok(file.display().to_string())
}

/// Самый верхний отсутствующий ключ на пути (тот, что создаст запись).
fn topmost_missing(root: Root, sub: &str) -> Option<String> {
    let parts: Vec<&str> = sub.split('\\').filter(|p| !p.is_empty()).collect();
    for i in 1..=parts.len() {
        let prefix = parts[..i].join("\\");
        if !reg::key_exists(root, &prefix) {
            return Some(prefix);
        }
    }
    None
}

fn apply_service(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    let svc = a.service.clone().ok_or("немає назви служби")?;
    let (start, delayed) = service_start(a.start.as_deref().unwrap_or("disabled"));
    let sub = format!(r"SYSTEM\CurrentControlSet\Services\{svc}");
    // Такой службы нет — не создаём ключ, просто пропускаем.
    if !reg::key_exists(Root::Hklm, &sub) {
        return Ok(());
    }
    for (name, val) in [("Start", start), ("DelayedAutostart", delayed)] {
        let prev = reg::read_raw(Root::Hklm, &sub, name);
        // Уже нужное значение (отсутствующий DelayedAutostart — это 0) — не трогаем.
        let current = match &prev {
            Some(raw) if raw.bytes.len() >= 4 => Some(u32::from_le_bytes([raw.bytes[0], raw.bytes[1], raw.bytes[2], raw.bytes[3]])),
            None if name == "DelayedAutostart" => Some(0),
            _ => None,
        };
        if current == Some(val) {
            continue;
        }
        reg::write(Root::Hklm, &sub, name, &ValueData::Dword(val)).map_err(|e| e.to_string())?;
        undos.push(Undo::Reg {
            root: Root::Hklm,
            subpath: sub.clone(),
            name: name.into(),
            prev,
        });
    }
    // Попытаться остановить службу сейчас (без отката; можно запустить обратно).
    if start >= 3 {
        let _ = os::run("cmd", &format!("sc stop \"{svc}\""));
    }
    Ok(())
}

/// Останавливает работающую службу и ждёт остановки (до 15 секунд).
/// true — служба работала и остановлена нами, её нужно потом запустить снова.
/// Состояние sc печатает словами RUNNING / STOPPED при любом языке системы.
pub fn stop_service(svc: &str) -> bool {
    let stopped = || os::run("cmd", &format!("sc query \"{svc}\"")).map_or(true, |out| out.contains("STOPPED"));
    if stopped() || os::run("cmd", &format!("sc stop \"{svc}\"")).is_err() {
        return false;
    }
    for _ in 0..30 {
        if stopped() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    true
}

/// Включена ли задача планировщика (Ok(None) — такой задачи нет).
/// schtasks отвечает кодом 1 и на «нет такой задачи», и на «отказано в доступе»,
/// поэтому наличие задачи смотрим в реестре планировщика.
/// XML задачи не зависит от языка системы: `<Settings>…<Enabled>false</Enabled>`.
fn task_enabled(task: &str) -> Result<Option<bool>, String> {
    let key = format!(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\{}",
        task.trim_start_matches('\\')
    );
    if reg::key_known(Root::Hklm, &key) == Some(false) {
        return Ok(None);
    }
    match os::run("cmd", &format!("schtasks /Query /TN \"{task}\" /XML")) {
        Ok(xml) => Ok(Some(task_xml_enabled(&xml))),
        // Windows удаляет старые задачи не до конца: ключ остаётся, а самой задачи уже нет.
        Err(_) if task_file_missing(task) => Ok(None),
        Err(e) => Err(format!("{task}: {e}")),
    }
}

/// Точно ли нет файла задачи в System32\Tasks (нет доступа — не считается).
fn task_file_missing(task: &str) -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let file = format!(r"{root}\System32\Tasks\{}", task.trim_start_matches('\\'));
    matches!(std::fs::metadata(file), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn task_xml_enabled(xml: &str) -> bool {
    let settings = match (xml.find("<Settings>"), xml.find("</Settings>")) {
        (Some(s), Some(e)) if s < e => &xml[s..e],
        _ => xml,
    };
    !settings.contains("<Enabled>false</Enabled>")
}

fn apply_task(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    let task = a.task.clone().ok_or("немає назви завдання")?;
    let enable = a.enabled.unwrap_or(false);
    // Задачи нет или она уже в нужном состоянии — ничего не меняем и в журнал не пишем:
    // иначе откат «вернул» бы то, чего до WinForge не было (например, включил телеметрию).
    match task_enabled(&task)? {
        None => return Ok(()),
        Some(state) if state == enable => return Ok(()),
        Some(_) => {}
    }
    change_task(&task, enable)?;
    undos.push(Undo::Task { task, enable: !enable });
    Ok(())
}

fn change_task(task: &str, enable: bool) -> Result<(), String> {
    let flag = if enable { "/Enable" } else { "/Disable" };
    os::run("cmd", &format!("schtasks /Change /TN \"{task}\" {flag}"))
        .map(|_| ())
        .map_err(|e| format!("{task}: {e}"))
}

/// Состояние компонента Windows по `dism /English /Get-FeatureInfo`:
/// Some(true) — включён (или включится после перезагрузки), Some(false) — выключен,
/// None — такого компонента нет или узнать не удалось.
fn feature_enabled(feature: &str) -> Option<bool> {
    let out = os::run(
        "cmd",
        &format!("dism /English /Online /Get-FeatureInfo /FeatureName:{feature}"),
    )
    .ok()?;
    feature_info_enabled(&out)
}

fn feature_info_enabled(out: &str) -> Option<bool> {
    let state = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("State :").or_else(|| l.trim().strip_prefix("State:")))?
        .trim()
        .to_lowercase();
    Some(state.starts_with("enable"))
}

/// Итог dism: 3010 — «готово, нужна перезагрузка», это успех.
fn dism_result(result: Result<String, String>) -> Result<(), String> {
    match result {
        Err(e) if !e.starts_with("код 3010") => Err(e),
        _ => Ok(()),
    }
}

fn apply_feature(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    let feature = a.feature.clone().ok_or("немає назви компонента")?;
    let enable = a.enabled.unwrap_or(false);
    // Уже в нужном состоянии — ничего не делаем и в журнал не пишем (иначе откат
    // включил бы, например, SMB1, который был выключен ещё до WinForge).
    if feature_enabled(&feature) == Some(enable) {
        return Ok(());
    }
    let (verb, all) = if enable { ("/Enable-Feature", " /All") } else { ("/Disable-Feature", "") };
    match dism_result(os::run(
        "cmd",
        &format!("dism /English /Online {verb} /FeatureName:{feature}{all} /NoRestart /Quiet"),
    )) {
        Ok(()) => {}
        // Такого компонента в этой версии Windows нет (например, PowerShell 2.0 в 24H2).
        Err(e) if !enable && e.to_lowercase().contains("0x800f080c") => return Ok(()),
        Err(e) => return Err(e),
    }
    undos.push(Undo::Feature {
        feature,
        enable: !enable,
    });
    Ok(())
}

/// Удаляет пакеты Appx у всех пользователей и из образа подготовки — одним
/// запуском PowerShell (по пакету на запуск выходило бы по секунде на каждый).
/// Имена можно с масками: `*CandyCrush*`. Откат невозможен.
/// В конце проверяет, что осталось: Windows может отказать в удалении.
pub fn remove_appx(packages: &[String]) -> Result<(), String> {
    if packages.is_empty() {
        return Ok(());
    }
    os::run("powershell", &remove_appx_script(packages)).map(|_| ())
}

/// Оставшимся считается пакет, который у кого-то ещё «Installed» («pending removal» и
/// «Staged» — уже удалённый, файлы уберёт сама Windows) или остался для новых пользователей.
pub fn remove_appx_script(packages: &[String]) -> String {
    let list = packages.iter().map(|p| ps_quote(p)).collect::<Vec<_>>().join(", ");
    format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $names = @({list}); $why = @(); \
         $prov = @(Get-AppxProvisionedPackage -Online); \
         foreach ($name in $names) {{ \
         Get-AppxPackage -AllUsers -Name $name | Remove-AppxPackage -AllUsers -ErrorAction SilentlyContinue -ErrorVariable +why; \
         $prov | Where-Object {{ $_.DisplayName -like $name }} | \
         ForEach-Object {{ Remove-AppxProvisionedPackage -Online -PackageName $_.PackageName -ErrorAction SilentlyContinue -ErrorVariable +why | Out-Null }} }}; \
         try {{ $prov = @(Get-AppxProvisionedPackage -Online -ErrorAction Stop); \
         $left = @(foreach ($name in $names) {{ \
         Get-AppxPackage -AllUsers -Name $name -ErrorAction Stop | Where-Object {{ @($_.PackageUserInformation | Where-Object {{ \"$($_.InstallState)\" -eq 'Installed' }}).Count -gt 0 }} | ForEach-Object {{ $_.Name }}; \
         $prov | Where-Object {{ $_.DisplayName -like $name }} | ForEach-Object {{ $_.DisplayName }} }}) | Select-Object -Unique }} \
         catch {{ [Console]::Error.WriteLine('не вдалося перевірити, чи видалено: ' + $_.Exception.Message); exit 1 }}; \
         if ($left) {{ $m = 'Windows не видалила: ' + (@($left) -join ', '); \
         if ($why.Count -gt 0) {{ $m += ' (' + (\"$($why[0])\".Trim() -split '[\\r\\n]+')[0] + ')' }}; \
         [Console]::Error.WriteLine($m); exit 1 }}; exit 0"
    )
}

/// Удаляет возможность Windows (все её версии и языки). Откат — вернуть именно
/// удалённые (Add-WindowsCapability скачает их из Windows Update).
fn apply_capability(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    let cap = a.capability.clone().ok_or("немає назви можливості")?;
    let pattern = ps_quote(&format!("{cap}~*"));
    let out = os::run(
        "powershell",
        &format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; $ErrorActionPreference = 'Stop'; \
             foreach ($c in @(Get-WindowsCapability -Online | Where-Object {{ $_.Name -like {pattern} -and $_.State -eq 'Installed' }})) {{ \
             try {{ Remove-WindowsCapability -Online -Name $c.Name | Out-Null; 'OK ' + $c.Name }} \
             catch {{ 'ERR ' + $c.Name + ': ' + ($_.Exception.Message -replace '\\s+', ' ') }} }}"
        ),
    )?;
    // Одна версия могла удалиться, а другая нет: удалённое попадает в откат в любом случае.
    let lines = |prefix: &str| -> Vec<String> {
        out.lines().filter_map(|l| l.trim().strip_prefix(prefix).map(str::to_owned)).collect()
    };
    let removed: Vec<String> = lines("OK ").iter().map(|n| ps_quote(n)).collect();
    if !removed.is_empty() {
        undos.push(Undo::Run { cmd: capability_undo(&removed.join(", ")), shell: "powershell".into() });
    }
    match lines("ERR ") {
        errors if errors.is_empty() => Ok(()),
        errors => Err(errors.join("; ")),
    }
}

/// Команда, которая ставит возможности заново. Пробует каждую и сообщает о каждой
/// неудаче: код выхода PowerShell сам по себе говорит только о последней.
/// В одинарных кавычках — только имена: по ним `describe` узнаёт, что возвращается.
fn capability_undo(names: &str) -> String {
    format!(
        "$bad = 0; foreach ($n in @({names})) {{ \
         try {{ Add-WindowsCapability -Online -Name $n -ErrorAction Stop | Out-Null }} \
         catch {{ $bad = 1; [Console]::Error.WriteLine(\"${{n}}: $($_.Exception.Message)\") }} }}; exit $bad"
    )
}

fn apply_run(a: &Action, undos: &mut Vec<Undo>) -> Result<(), String> {
    let cmd = a.run.clone().ok_or("немає команди")?;
    let shell = a.shell.clone().unwrap_or_else(|| "cmd".into());
    // Уже применено — ничего не делаем, иначе откат «вернул» бы то, чего не было
    // (например, сбросил бы план питания, выбранный ещё до WinForge).
    if let Some(check) = &a.check {
        if check_says_applied(&os::run(&shell, check).unwrap_or_default()) {
            return Ok(());
        }
    }
    // Прежнее состояние узнаём до изменения: undo_script печатает команду, которая его вернёт.
    let previous = a
        .undo_script
        .as_ref()
        .and_then(|s| os::run(&shell, s).ok())
        .map(|out| out.trim().to_owned())
        .filter(|out| !out.is_empty());
    os::run(&shell, &cmd)?;
    if let Some(cmd) = previous.or_else(|| a.undo.clone()) {
        undos.push(Undo::Run { cmd, shell });
    }
    Ok(())
}

/// Вывод проверки `check`: последняя непустая строка — `True`.
fn check_says_applied(out: &str) -> bool {
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .last()
        .map(|l| l.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// Откатывает одну запись.
pub fn revert(u: &Undo) -> Result<(), String> {
    match u {
        Undo::Reg {
            root,
            subpath,
            name,
            prev,
        } => reg::restore(*root, subpath, name, prev).map_err(|e| e.to_string()),
        // Значения, которые появились в ключе позже (другой твик, политика), не теряем.
        Undo::KeyCreated { root, subpath } => {
            reg::delete_key_if_empty(*root, subpath).map(|_| ()).map_err(|e| e.to_string())
        }
        Undo::Task { task, enable } => change_task(task, *enable),
        Undo::Feature { feature, enable } => {
            let verb = if *enable { "/Enable-Feature" } else { "/Disable-Feature" };
            dism_result(os::run(
                "cmd",
                &format!("dism /Online {verb} /FeatureName:{feature} /NoRestart /Quiet"),
            ))
        }
        Undo::Run { cmd, shell } => os::run(shell, cmd).map(|_| ()),
    }
}

// ---------------------------------------------------------------------------
// Запуск внешних команд без окна консоли
// ---------------------------------------------------------------------------

pub mod os {
    #[cfg(windows)]
    const NO_WINDOW: u32 = 0x0800_0000; // CREATE_NO_WINDOW

    /// Запускает команду в cmd или powershell, возвращает stdout либо текст ошибки.
    #[cfg(windows)]
    pub fn run(shell: &str, command: &str) -> Result<String, String> {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        let mut c = if shell.eq_ignore_ascii_case("powershell") {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", command]);
            c
        } else {
            // Строку передаём как есть: обычное экранирование Rust превращает `"` в `\"`,
            // а cmd этого не понимает — «файл не найден» на любой команде с кавычками.
            // /S: cmd снимает ровно внешнюю пару кавычек.
            let mut c = Command::new("cmd");
            c.raw_arg(format!("/S /C \"{command}\""));
            c
        };
        c.creation_flags(NO_WINDOW);
        // Не из папки WinForge: если exe лежит на сетевом пути (\\server\share),
        // cmd.exe ругается на UNC-путь в качестве текущей папки.
        if let Some(root) = std::env::var_os("SystemRoot") {
            c.current_dir(std::path::PathBuf::from(root).join("System32"));
        }
        let out = c.output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(decode(&out.stdout))
        } else {
            let err = decode(&out.stderr);
            let msg = if err.trim().is_empty() { decode(&out.stdout) } else { err };
            Err(format!("код {}: {}", out.status.code().unwrap_or(-1), msg.trim()))
        }
    }

    /// Вывод консольных программ: UTF-8, а если это не он — кодировка консоли (OEM):
    /// в ней schtasks, sc и dism пишут ошибки на языке системы.
    #[cfg(windows)]
    fn decode(bytes: &[u8]) -> String {
        use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
        if let Ok(s) = std::str::from_utf8(bytes) {
            return s.to_owned();
        }
        let len = bytes.len() as i32;
        // Однобайтовая или двухбайтовая кодировка: символов не больше, чем байтов.
        let mut wide = vec![0u16; bytes.len()];
        let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), len) };
        if n <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        String::from_utf16_lossy(&wide[..n as usize])
    }

    #[cfg(not(windows))]
    pub fn run(_shell: &str, _command: &str) -> Result<String, String> {
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_start_mapping() {
        assert_eq!(service_start("disabled"), (4, 0));
        assert_eq!(service_start("delayed"), (2, 1));
        assert_eq!(service_start("auto"), (2, 0));
        assert_eq!(service_start("manual"), (3, 0));
    }

    /// Не вернулась хотя бы одна возможность — это ошибка, и остальные всё равно ставятся.
    #[cfg(windows)]
    #[test]
    #[ignore = "запускает powershell.exe"]
    fn capability_undo_reports_every_failure() {
        let run = |names: &str| {
            let mock = "function Add-WindowsCapability { param([switch]$Online, $Name) \
                        if ($Name -like \"bad*\") { throw \"no $Name\" } }; ";
            os::run("powershell", &format!("{mock}{}", capability_undo(names)))
        };
        assert!(run("'good1', 'good2'").is_ok());
        let e = run("'bad1', 'good', 'bad2'").unwrap_err();
        assert!(e.contains("bad1: no bad1") && e.contains("bad2: no bad2"), "{e}");
        let u = Undo::Run { cmd: capability_undo("'A.B~~~~0.0.1.0', 'C~~~~1'"), shell: "powershell".into() };
        assert!(u.downloads() && u.describe(crate::i18n::Lang::En).starts_with("Feature A.B, C — "));
    }

    /// Команды с кавычками доходят до cmd как написаны (только чтение и echo).
    #[cfg(windows)]
    #[test]
    #[ignore = "запускает cmd.exe"]
    fn cmd_gets_quotes_unchanged() {
        assert!(os::run("cmd", r#"sc query "EventLog""#).unwrap().contains("RUNNING"));
        assert_eq!(os::run("cmd", r#"echo "a b" & echo c"#).unwrap().trim(), "\"a b\" \r\nc");
        // Программа в кавычках в начале и ещё одни кавычки в конце (свой установщик).
        let sys = std::env::var("SystemRoot").unwrap();
        let out = os::run("cmd", &format!(r#""{sys}\System32\where.exe" "cmd.exe""#)).unwrap();
        assert!(out.to_lowercase().contains("cmd.exe"), "{out}");
        assert!(os::run("cmd", "exit 7").unwrap_err().starts_with("код 7"));
        // Твик HPET: значения нет — это не ошибка.
        assert!(os::run("cmd", "cmd /c exit 1 >nul 2>&1 || ver >nul").is_ok());
    }

    /// Скрипт удаления приложений с подставными командлетами: что осталось — то и ошибка.
    #[test]
    #[ignore = "запускает powershell.exe"]
    fn leftover_apps_are_reported() {
        let mocks = "$global:pk = @{ 'A.Gone' = 'Installed'; 'B.Stuck’’s' = 'Installed'; 'C.Pending' = 'Installed' }; \
            $global:pr = @('A.Gone', 'D.Prov'); \
            function Get-AppxPackage { [CmdletBinding()] param([switch]$AllUsers, $Name) foreach ($k in @($global:pk.Keys)) { if ($k -like $Name) { \
              [pscustomobject]@{ Name = $k; PackageUserInformation = @([pscustomobject]@{ InstallState = $global:pk[$k] }) } } } }; \
            function Remove-AppxPackage { [CmdletBinding()] param([Parameter(ValueFromPipeline)]$p, [switch]$AllUsers) process { \
              if ($p.Name -like 'B.*') { Write-Error 'part of Windows' } elseif ($p.Name -eq 'C.Pending') { $global:pk[$p.Name] = 'Installed(pending removal)' } \
              else { $global:pk.Remove($p.Name) } } }; \
            function Get-AppxProvisionedPackage { [CmdletBinding()] param([switch]$Online) if ($global:busy) { Write-Error 'servicing stack is busy' }; $global:pr | ForEach-Object { [pscustomobject]@{ DisplayName = $_; PackageName = $_ } } }; \
            function Remove-AppxProvisionedPackage { [CmdletBinding()] param([switch]$Online, $PackageName) \
              if ($PackageName -ne 'D.Prov') { $global:pr = @($global:pr | Where-Object { $_ -ne $PackageName }) } }; ";
        let run = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
            os::run("powershell", &format!("{mocks}{}", remove_appx_script(&names)))
        };
        let gone = run(&["A.Gone", "C.Pending", "*NoSuch*"]);
        assert!(gone.is_ok(), "{gone:?}");
        let e = run(&["A.Gone", "B.Stuck’s"]).unwrap_err();
        assert!(e.contains("B.Stuck’s") && e.contains("part of Windows") && !e.contains("A.Gone"), "{e}");
        assert!(run(&["D.Prov"]).unwrap_err().contains("D.Prov"));
        // Проверить не дали — это не «готово».
        let script = format!("$global:busy = $true; {mocks}{}", remove_appx_script(&["A.Gone".into()]));
        assert!(os::run("powershell", &script).unwrap_err().contains("servicing stack is busy"));
    }

    /// Команда отката с прежним состоянием получается на этой Windows (только чтение).
    #[test]
    #[ignore = "запускает powershell.exe"]
    fn previous_state_scripts_print_a_command() {
        let cat = crate::catalog::Catalogs::load().0;
        let scripts: Vec<(&str, &str)> = cat
            .tweak_catalogs()
            .into_iter()
            .flat_map(|c| c.group.iter().flat_map(|g| g.tweak.iter()))
            .flat_map(|t| t.actions.iter().filter_map(|a| Some((t.id.as_str(), a.undo_script.as_deref()?))))
            .collect();
        assert_eq!(scripts.len(), 3);
        let get = |id: &str| os::run("powershell", scripts.iter().find(|s| s.0 == id).unwrap().1).unwrap().trim().to_owned();
        let plan = get("perf-powerplan");
        assert!(plan.starts_with("powercfg /setactive ") && plan.len() == 20 + 36, "{plan}");
        let tray = get("ui-trayicons");
        assert!(tray.starts_with("$p = @{") && tray.lines().count() == 1, "{tray}");
        let parse = format!(
            "$e = $null; [void][Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); 'COUNT=' + $e.Count",
            ps_quote(&tray)
        );
        assert!(os::run("powershell", &parse).unwrap().contains("COUNT=0"), "{tray}");
    }

    /// Нет такой задачи — не ошибка (только чтение).
    #[cfg(windows)]
    #[test]
    #[ignore = "запускает schtasks.exe"]
    fn absent_task_is_skipped() {
        assert_eq!(task_enabled(r"\Microsoft\Windows\WinForge No Such Task"), Ok(None));
        assert!(task_file_missing(r"\Microsoft\Windows\WinForge No Such Task"));
        // Ключ после удалённой задачи: есть ли он, зависит от ПК, но ошибкой быть не должен.
        for t in ["KernelCeipTask", "Consolidator", "UsbCeip"] {
            let task = format!(r"\Microsoft\Windows\Customer Experience Improvement Program\{t}");
            if task_file_missing(&task) {
                assert_eq!(task_enabled(&task), Ok(None), "{task}");
            }
        }
    }

    #[test]
    fn reboot_needed_is_success() {
        assert!(dism_result(Err("код 3010: ".into())).is_ok());
        assert!(dism_result(Ok(String::new())).is_ok());
        assert!(dism_result(Err("код 87: bad".into())).is_err());
    }

    /// Прежнее состояние узнаётся до команды и попадает в откат вместо общего `undo`.
    #[cfg(windows)]
    #[test]
    #[ignore = "запускает cmd.exe"]
    fn undo_script_wins_over_static_undo() {
        let mut a = Action {
            run: Some("ver >nul".into()),
            undo: Some("static".into()),
            undo_script: Some("echo previous state".into()),
            ..Default::default()
        };
        let mut undos = Vec::new();
        apply(&a, &mut undos).unwrap();
        a.undo_script = Some("ver >nul".into()); // ничего не напечатал — берём undo
        apply(&a, &mut undos).unwrap();
        a.run = Some("exit 1".into()); // не выполнилось — откатывать нечего
        assert!(apply(&a, &mut undos).is_err());
        let cmds: Vec<&str> = undos.iter().map(|u| match u { Undo::Run { cmd, .. } => cmd.as_str(), _ => "?" }).collect();
        assert_eq!(cmds, ["previous state", "static"]);
    }

    /// Удаление целого ключа откатывается (свой временный ключ HKCU).
    #[cfg(windows)]
    #[test]
    #[ignore = "пишет во временный ключ HKCU, запускает reg.exe"]
    fn deleted_key_comes_back() {
        let base = format!(r"Software\WinForge-test-del-{}", std::process::id());
        let sub = format!(r"{base}\Sub key");
        reg::write(Root::Hkcu, &sub, "", &ValueData::Sz("\"%1\" %* Привіт’".into())).unwrap();
        reg::write(Root::Hkcu, &sub, "n", &ValueData::Dword(5)).unwrap();
        let a = Action { reg: Some(format!(r"HKCU\{base}")), delete: true, ..Default::default() };
        let before = reg::read_raw(Root::Hkcu, &sub, "").unwrap().bytes;
        let mut undos = Vec::new();
        apply(&a, &mut undos).unwrap();
        assert!(!reg::key_exists(Root::Hkcu, &base));
        assert_eq!(undos.len(), 1);
        revert(&undos[0]).unwrap();
        assert_eq!(reg::read_raw(Root::Hkcu, &sub, "").unwrap().bytes, before);
        assert_eq!(reg::read_raw(Root::Hkcu, &sub, "n").unwrap().bytes, vec![5, 0, 0, 0]);
        reg::delete_key(Root::Hkcu, &base).unwrap();
        if let Undo::Run { cmd, .. } = &undos[0] {
            let _ = std::fs::remove_file(cmd.split('"').nth(1).unwrap());
        }
    }

    #[test]
    fn check_output_is_read_from_last_line() {
        assert!(check_says_applied("True\r\n"));
        assert!(check_says_applied("warning\r\nTrue\r\n\r\n"));
        assert!(!check_says_applied("False"));
        assert!(!check_says_applied(""));
    }

    #[test]
    fn capability_undo_is_described_by_name() {
        let u = Undo::Run {
            cmd: "foreach ($n in @('Media.WindowsMediaPlayer~~~~0.0.12.0')) { Add-WindowsCapability -Online -Name $n | Out-Null }".into(),
            shell: "powershell".into(),
        };
        assert!(u.describe(crate::i18n::Lang::Uk).starts_with("Компонент Media.WindowsMediaPlayer — завантаження з Windows Update"));
        assert!(u.describe(crate::i18n::Lang::En).starts_with("Feature Media.WindowsMediaPlayer — downloading"));
    }

    #[test]
    fn task_state_comes_from_settings_only() {
        let disabled = "<Task><Triggers><BootTrigger><Enabled>true</Enabled></BootTrigger></Triggers>\
                        <Settings><Enabled>false</Enabled><Hidden>true</Hidden></Settings></Task>";
        assert!(!task_xml_enabled(disabled));
        // Выключенный триггер не значит выключенную задачу.
        let enabled = "<Task><Triggers><TimeTrigger><Enabled>false</Enabled></TimeTrigger></Triggers>\
                       <Settings><Hidden>true</Hidden></Settings></Task>";
        assert!(task_xml_enabled(enabled));
    }

    #[test]
    fn feature_state_is_parsed() {
        let info = "Deployment Image Servicing and Management tool\r\n\r\nFeature Name : SMB1Protocol\r\nDisplay Name : SMB 1.0\r\nState : Disabled\r\n";
        assert_eq!(feature_info_enabled(info), Some(false));
        assert_eq!(feature_info_enabled("State : Enable Pending"), Some(true));
        assert_eq!(feature_info_enabled("State : Disabled with Payload Removed"), Some(false));
        assert_eq!(feature_info_enabled("Error: 0x800f080c"), None);
    }

    #[test]
    fn value_of_reads_each_kind() {
        let mut a = Action::default();
        a.dword = Some(1);
        assert!(matches!(value_of(&a), Some(ValueData::Dword(1))));
        let mut a = Action::default();
        a.binary = Some("aa bb".into());
        assert!(matches!(value_of(&a), Some(ValueData::Binary(_))));
    }
}
