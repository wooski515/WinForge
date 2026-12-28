//! Состояние приложения, боковое меню, нижняя панель и диалоги.
//! Содержимое вкладок — в модуле `ui`.

use std::collections::HashSet;

use eframe::egui::{self, vec2, Align, Align2, Color32, FontId, Layout, Margin, RichText, Stroke};

use crate::catalog::{Action, Catalogs, HwTrait, Risk, TweakCatalog};
use crate::i18n::{self, Lang};
use crate::run;
use crate::sys;
use crate::theme::{self, *};
use crate::tools::{CustomApp, CustomKind, InstallSettings, ToolsState};
use crate::widgets;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Home,
    // Сборка своей Windows
    Image,
    Apps,
    Privacy,
    System,
    Removal,
    Build,
    // Уже установленная Windows
    Apply,
    Cleanup,
    Registry,
    Startup,
    Network,
    Hosts,
    Integrator,
    Activation,
    DiskMonitor,
    EnvVars,
    Hardware,
    Backups,
}

/// Режим программы: собрать новую Windows или настроить уже установленную.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Build,
    Live,
}

impl Tab {
    /// Шаги мастера сборки (по ним ходят кнопки «Назад» / «Далее»).
    pub const BUILD_STEPS: [Tab; 7] = [
        Tab::Home,
        Tab::Image,
        Tab::Apps,
        Tab::Privacy,
        Tab::System,
        Tab::Removal,
        Tab::Build,
    ];

    /// Шаги для уже установленной системы: те же отметки, но применяются к этому ПК.
    pub const LIVE_STEPS: [Tab; 6] = [
        Tab::Home,
        Tab::Apps,
        Tab::Privacy,
        Tab::System,
        Tab::Removal,
        Tab::Apply,
    ];

    /// Инструменты для уже установленной системы.
    pub const TOOLS: [Tab; 11] = [
        Tab::Cleanup,
        Tab::Registry,
        Tab::Startup,
        Tab::Network,
        Tab::Hosts,
        Tab::Integrator,
        Tab::Activation,
        Tab::DiskMonitor,
        Tab::EnvVars,
        Tab::Hardware,
        Tab::Backups,
    ];

    pub fn steps(mode: Mode) -> &'static [Tab] {
        match mode {
            Mode::Build => &Tab::BUILD_STEPS,
            Mode::Live => &Tab::LIVE_STEPS,
        }
    }

    /// Есть ли вкладка в меню этого режима.
    pub fn in_mode(self, mode: Mode) -> bool {
        Tab::steps(mode).contains(&self) || (mode == Mode::Live && Tab::TOOLS.contains(&self))
    }

    pub fn icon(self) -> &'static str {
        match self {
            Tab::Home => "🏠",
            Tab::Image => "💿",
            Tab::Apps => "📦",
            Tab::Privacy => "🛡",
            Tab::System => "⚙",
            Tab::Removal => "🗑",
            Tab::Build => "🔨",
            Tab::Apply => "⚡",
            Tab::Cleanup => "✨",
            Tab::Registry => "🔧",
            Tab::Startup => "🚀",
            Tab::Network => "📶",
            Tab::Hosts => "📝",
            Tab::Integrator => "🖱",
            Tab::Activation => "🔑",
            Tab::DiskMonitor => "📈",
            Tab::EnvVars => "📁",
            Tab::Hardware => "🖥",
            Tab::Backups => "↺",
        }
    }

    pub fn title(self, lang: Lang) -> &'static str {
        match self {
            Tab::Home => lang.tr("Головна", "Home"),
            Tab::Image => lang.tr("Образ Windows", "Windows image"),
            Tab::Apps => lang.tr("Програми", "Apps"),
            Tab::Privacy => lang.tr("Приватність", "Privacy"),
            Tab::System => lang.tr("Оптимізація", "Optimization"),
            Tab::Removal => lang.tr("Видалення", "Removal"),
            Tab::Build => lang.tr("Збірка", "Build"),
            Tab::Apply => lang.tr("Застосувати", "Apply"),
            Tab::Cleanup => lang.tr("Очищення", "Cleanup"),
            Tab::Registry => lang.tr("Реєстр", "Registry"),
            Tab::Startup => lang.tr("Автозапуск", "Startup"),
            Tab::Network => lang.tr("Мережа", "Network"),
            Tab::Hosts => lang.tr("Файл hosts", "Hosts file"),
            Tab::Integrator => lang.tr("Контекстне меню", "Context menu"),
            Tab::Activation => lang.tr("Активація", "Activation"),
            Tab::DiskMonitor => lang.tr("Монітор дисків", "Disk monitor"),
            Tab::EnvVars => lang.tr("Змінні PATH", "PATH variables"),
            Tab::Hardware => lang.tr("Обладнання", "Hardware"),
            Tab::Backups => lang.tr("Відкат змін", "Undo changes"),
        }
    }

    /// Уникальный номер вкладки (для отдельной прокрутки каждой).
    fn index(self) -> usize {
        self as usize
    }

    fn step_index(self, mode: Mode) -> Option<usize> {
        Tab::steps(mode).iter().position(|t| *t == self)
    }
}

/// Разделы с переключателями.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Privacy,
    System,
    Removal,
    Cleanup,
    Registry,
    Integrator,
}

/// Совпадает ли выбор со сборкой: ничего лишнего, и есть всё, кроме пунктов,
/// снятых советами по железу (`discouraged`).
fn matches_build(enabled: &HashSet<String>, target: &HashSet<String>, discouraged: &HashSet<&str>) -> bool {
    enabled.iter().all(|id| target.contains(id))
        && target.iter().all(|id| discouraged.contains(id.as_str()) || enabled.contains(id))
}

/// Пара строк (украинский, английский).
pub type Pair = (&'static str, &'static str);

pub const EDITIONS: &[Pair] = &[
    ("Windows 11 Pro", "Windows 11 Pro"),
    ("Windows 11 Home", "Windows 11 Home"),
    ("Windows 11 Pro для робочих станцій", "Windows 11 Pro for Workstations"),
    ("Windows 11 для освітніх закладів", "Windows 11 Education"),
    ("Windows 10 Pro", "Windows 10 Pro"),
    ("Windows 10 Home", "Windows 10 Home"),
];
/// Язык самой устанавливаемой Windows.
pub const LANGUAGES: &[Pair] = &[
    ("Українська", "Ukrainian"),
    ("Англійська (США)", "English (US)"),
];
pub const KEYBOARDS: &[Pair] = &[
    (
        "Українська + Російська + Англійська (США)",
        "Ukrainian + Russian + English (US)",
    ),
    ("Українська + Англійська (США)", "Ukrainian + English (US)"),
    ("Англійська (США)", "English (US)"),
];
pub const TIMEZONES: &[Pair] = &[
    ("(UTC+02:00) Київ", "(UTC+02:00) Kyiv"),
    ("(UTC+01:00) Варшава, Берлін", "(UTC+01:00) Warsaw, Berlin"),
    ("(UTC+00:00) Лондон", "(UTC+00:00) London"),
    ("(UTC+05:00) Астана", "(UTC+05:00) Astana"),
    ("(UTC+00:00) Всесвітній координований час", "(UTC+00:00) Coordinated Universal Time"),
];
/// Коды раскладок клавиатуры для autounattend (InputLocale), в порядке KEYBOARDS.
pub const KEYBOARD_LOCALES: &[&str] = &[
    "0422:00000422;0419:00000419;0409:00000409",
    "0422:00000422;0409:00000409",
    "0409:00000409",
];
/// Идентификаторы часовых поясов Windows, в порядке TIMEZONES.
pub const TIMEZONE_IDS: &[&str] = &[
    "FLE Standard Time",
    "Central European Standard Time",
    "GMT Standard Time",
    // Астана с 2024 года — UTC+5; «Central Asia Standard Time» — это UTC+6 (Бишкек).
    "Qyzylorda Standard Time",
    "UTC",
];

/// Переводит список пар в строки выбранного языка.
pub fn localized(list: &[Pair], lang: Lang) -> Vec<&'static str> {
    list.iter().map(|p| lang.pick(*p)).collect()
}

pub struct ImageSettings {
    pub iso_path: String,
    pub edition: usize,
    pub language: usize,
    pub keyboard: usize,
    pub timezone: usize,
    pub username: String,
    pub password: String,
    pub computer_name: String,
    pub local_account: bool,
    pub auto_login: bool,
    pub bypass_tpm: bool,
    pub no_network: bool,
    pub cleanup: bool,
    pub drivers_path: String,
    /// Добавить в образ сторонние драйверы этого ПК (Export-WindowsDriver).
    pub export_drivers: bool,
    /// Сеть Wi-Fi, к которой система подключится сама (пусто — не настраивать).
    pub wifi_ssid: String,
    /// Пароль Wi-Fi (в профиль WinForge не сохраняется).
    pub wifi_password: String,
    /// Поставить гостевые дополнения VirtualBox / VMware с подключённого диска.
    pub guest_tools: bool,
    /// Сжать систему (CompactOS).
    pub compact_os: bool,
    /// Свой ключ продукта (в профиль не сохраняется).
    pub product_key: String,
    /// KMS-сервер организации (пусто — не задавать).
    pub kms_host: String,
    pub output_path: String,
    /// Где build.ps1 распаковывает образ (нужно ~40 ГБ). Скрипт работает только
    /// в своей подпапке `WinForge-work` внутри неё.
    pub work_dir: String,
    /// Куда записать результат: ISO-файл или флешка.
    pub output: OutputKind,
    /// Выбранная флешка (для OutputKind::Usb).
    pub usb: Option<crate::sys::probe::UsbDisk>,
}

/// Результат сборки.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OutputKind {
    /// Загрузочная флешка — для настоящей установки.
    Usb,
    /// ISO-файл — для виртуалки или записи другой программой.
    Iso,
}

impl ImageSettings {
    /// Имена, которые попадут в файл ответов: (пользователь, компьютер).
    /// Пустые поля заменяются именами по умолчанию.
    pub fn names(&self) -> (&str, &str) {
        (
            if self.username.trim().is_empty() { "User" } else { self.username.trim() },
            if self.computer_name.trim().is_empty() { "MY-PC" } else { self.computer_name.trim() },
        )
    }
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            iso_path: String::new(),
            edition: 0,
            language: 0,
            keyboard: 0,
            timezone: 0,
            username: "User".into(),
            password: String::new(),
            computer_name: "MY-PC".into(),
            local_account: true,
            auto_login: false,
            bypass_tpm: false,
            no_network: true,
            cleanup: true,
            drivers_path: String::new(),
            export_drivers: false,
            wifi_ssid: String::new(),
            wifi_password: String::new(),
            guest_tools: false,
            compact_os: false,
            product_key: String::new(),
            kms_host: String::new(),
            output_path: format!(r"{}\WinForge_Windows.iso", default_build_base()),
            work_dir: default_build_base(),
            output: OutputKind::Usb,
            usb: None,
        }
    }
}

/// Папка для сборки по умолчанию: на диске с наибольшим свободным местом,
/// по возможности не на системном (там обычно тесно). USB-диски не предлагаем:
/// такой диск могут выбрать для записи, и он будет стёрт вместе с папкой.
fn default_build_base() -> String {
    let mut drives = crate::tools::list_drives();
    drives.retain(|d| d.system || !sys::probe::is_usb_volume(&d.letter));
    let best = drives
        .iter()
        .filter(|d| !d.system)
        .max_by_key(|d| d.free_gb)
        .filter(|d| d.free_gb >= crate::sys::image::BUILD_SPACE_GB)
        .or_else(|| drives.iter().max_by_key(|d| d.free_gb));
    match best {
        Some(d) => format!(r"{}\WinForge", d.letter),
        None => r"C:\WinForge".into(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    BuildIso,
    ApplyLive,
    Clean,
    RegistryFix,
    ContextMenu,
    /// Обновить все программы через winget.
    UpdateApps,
}

impl JobKind {
    /// Меняет ли задача систему настолько, что перед ней стоит сделать точку восстановления.
    pub fn makes_restore_point(self) -> bool {
        matches!(self, JobKind::ApplyLive | JobKind::RegistryFix | JobKind::ContextMenu)
    }
}

/// Один и тот же ли это файл (регистр букв и вид записи пути не важны).
fn same_file(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.replace('/', r"\").eq_ignore_ascii_case(&b.replace('/', r"\")),
    }
}

/// Объяснение, чем не подходит имя компьютера или пользователя.
pub fn name_error_text(e: sys::image::NameError, computer: bool, l: Lang) -> String {
    use sys::image::NameError as E;
    match e {
        E::TooLong if computer => l
            .tr("до 15 латинських літер або до 7 українських", "up to 15 characters (Latin letters, digits, hyphen)")
            .into(),
        E::TooLong => l.tr("до 20 символів", "up to 20 characters").into(),
        E::BadChar(' ') => l.tr("без пробілів", "no spaces").into(),
        E::BadChar(c) => match (computer, l) {
            (true, Lang::Uk) => format!("знак «{c}» не можна, лише літери, цифри й дефіс"),
            (true, Lang::En) => format!("\"{c}\" is not allowed, only letters, digits and hyphens"),
            (false, Lang::Uk) => format!("знак «{c}» не можна"),
            (false, Lang::En) => format!("\"{c}\" is not allowed"),
        },
        E::OnlyDigits => l.tr("не може складатися лише з цифр", "cannot be only digits").into(),
        E::EndsWithDot => l.tr("не може закінчуватися крапкою", "cannot end with a period").into(),
        E::Reserved => l.tr("це ім'я зайняте самою Windows", "Windows already uses this name").into(),
        E::SameAsComputer => l.tr("має відрізнятися від імені комп'ютера", "must differ from the computer name").into(),
    }
}

/// Есть ли у пункта что делать в этой Windows (не только `when = "image"`).
fn has_live_actions(actions: &[Action]) -> bool {
    actions.iter().any(sys::engine::applies_live)
}

/// Точка восстановления. Если «Защита системы» для диска C: выключена — включает
/// её (иначе точку не создать). Windows создаёт не больше одной точки в сутки:
/// если сегодня уже была, Checkpoint-Computer молча пропускает — откатиться можно к ней.
/// Ошибка — одной строкой в stderr, без простыни PowerShell.
const RESTORE_POINT_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'; try { if ((Get-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore' -Name DisableSR -ErrorAction SilentlyContinue).DisableSR -eq 1) { throw 'System Restore is turned off by policy (the Disable System Restore tweak)' }; try { Checkpoint-Computer -Description 'WinForge' -RestorePointType MODIFY_SETTINGS -WarningAction SilentlyContinue } catch { Enable-ComputerRestore -Drive "$env:SystemDrive\"; Checkpoint-Computer -Description 'WinForge' -RestorePointType MODIFY_SETTINGS -WarningAction SilentlyContinue } } catch { [Console]::Error.WriteLine('Restore point not created: ' + $_.Exception.Message); exit 1 }"#;

/// Коды winget, которые для «поставить программу» означают успех:
/// уже установлена и обновлять нечего, уже установлена, нужна перезагрузка.
const WINGET_OK_CODES: [i64; 4] = [0, -1978335189, -1978335135, -1978334967];

/// Установка программы через winget на этой системе (PowerShell). С папкой — сначала
/// с `--location`, при неудаче — в папку по умолчанию (не все установщики её понимают).
/// `--no-upgrade`: уже установленную программу не трогаем — обновление запущенной
/// программы (например, открытого Firefox) прерывается и выглядело бы как ошибка.
pub fn winget_live_script(id: &str, dir: Option<&str>) -> String {
    let ok = WINGET_OK_CODES.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ");
    let quote = sys::ps_quote;
    let base = format!(
        "winget install --id {} -e --silent --no-upgrade --accept-package-agreements --accept-source-agreements --disable-interactivity",
        quote(id)
    );
    let first = match dir {
        Some(dir) => format!("{base} --location {}", quote(dir)),
        None => base.clone(),
    };
    let retry = if dir.is_some() {
        format!("if ($LASTEXITCODE -notin @({ok})) {{ {base} }}; ")
    } else {
        String::new()
    };
    format!(
        "{first}; {retry}if ($LASTEXITCODE -in @({ok})) {{ exit 0 }} else {{ [Console]::Error.WriteLine('winget exit code ' + $LASTEXITCODE); exit 1 }}"
    )
}

/// Обновление всех программ из источника winget (Store обновляет свои сам).
/// winget сообщает только код последней ошибки: «часть не обновилась» и «не
/// обновилось ничего» не различить, поэтому любая ошибка — красный шаг с подсказкой.
/// Текст winget переведён на язык системы — судим только по коду выхода.
pub fn winget_upgrade_all_script(l: Lang) -> String {
    let ok = WINGET_OK_CODES.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ");
    let missing = l.tr(
        "winget не знайдено: встанови «Інсталятор застосунків» з Microsoft Store",
        "winget not found: install App Installer from Microsoft Store",
    );
    let failed = l.tr(
        "не всі програми оновилися (код winget ' + $code + '). Часто — бо вони відкриті: закрий їх і повтори",
        "not every app was updated (winget code ' + $code + '). Often because they are open: close them and try again",
    );
    [
        // Сообщения с кириллицей — в UTF-8, иначе WinForge получит кракозябры.
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8".to_string(),
        format!("if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {{ [Console]::Error.WriteLine('{missing}'); exit 1 }}"),
        "winget upgrade --all --source winget --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null; $code = $LASTEXITCODE".to_string(),
        format!("if ($code -in @({ok})) {{ exit 0 }}"),
        format!("[Console]::Error.WriteLine('{failed}'); exit 1"),
    ]
    .join("; ")
}

/// Результат генерации файлов сборки образа.
pub struct BuildResult {
    pub ok: bool,
    /// Папка, куда записаны файлы.
    pub dir: std::path::PathBuf,
    pub lines: Vec<String>,
}

/// Идущая сборка: build.ps1 работает скрыто от имени администратора,
/// WinForge читает его файл прогресса и показывает шаги и проценты.
pub struct BuildRun {
    pub process: sys::AdminProcess,
    pub progress_file: std::path::PathBuf,
    pub cancel_file: std::path::PathBuf,
    pub to_usb: bool,
    pub started: std::time::Instant,
    pub progress: sys::image::BuildProgress,
    pub last_read: Option<std::time::Instant>,
    /// Код выхода, если процесс завершился.
    pub exit: Option<u32>,
    pub cancel_requested: bool,
}

impl BuildRun {
    /// Перечитывает файл прогресса (не чаще 3 раз в секунду) и проверяет процесс.
    fn refresh(&mut self) {
        if self.progress.finished() || self.exit.is_some() {
            return;
        }
        if self.last_read.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300)) {
            return;
        }
        self.last_read = Some(std::time::Instant::now());
        // Код выхода — до чтения файла: последние строки скрипт пишет перед выходом.
        let exit = self.process.exit_code();
        if let Ok(text) = std::fs::read_to_string(&self.progress_file) {
            self.progress = sys::image::BuildProgress::parse(&text);
        }
        if exit.is_some() {
            self.exit = exit;
        }
    }

    /// Причина, если процесс закончился, ничего не сообщив (окно убили, сбой PowerShell).
    fn silent_exit(&self) -> Option<u32> {
        match self.exit {
            Some(code) if !self.progress.finished() => Some(code),
            _ => None,
        }
    }

    fn running(&self) -> bool {
        !self.progress.finished() && self.exit.is_none()
    }
}

/// Текущая операция: фоновое выполнение, готовые файлы сборки или сама сборка.
pub enum JobState {
    Run { kind: JobKind, runner: run::Runner },
    Build(BuildResult),
    Building(BuildRun),
}

impl JobKind {
    /// Нужны ли права администратора (изменения в HKLM / системных службах).
    pub fn needs_admin(self) -> bool {
        matches!(self, JobKind::ApplyLive | JobKind::RegistryFix)
    }
}

pub struct WinForgeApp {
    pub lang: Lang,
    pub tab: Tab,
    /// Собрать новую Windows или настроить эту.
    pub mode: Mode,
    pub cat: Catalogs,
    pub catalog_errors: Vec<String>,
    pub selected_apps: HashSet<String>,
    /// Включённые твики и отмеченные пункты всех разделов (по id).
    pub enabled: HashSet<String>,
    pub search: String,
    pub image: ImageSettings,
    /// Куда ставить программы и свои программы.
    pub install: InstallSettings,
    pub tools: ToolsState,
    pub profile_name: String,
    /// id опасного пункта, ожидающего подтверждения.
    pub confirm: Option<String>,
    pub job: Option<JobState>,
    /// Что введено в поле «YES» перед записью флешки.
    usb_confirm: String,
    toast: Option<(String, f64)>,
    /// Короткие фоновые задачи: по завершении их текст показывается уведомлением.
    bg_tasks: Vec<std::sync::mpsc::Receiver<String>>,
    /// Что применяли к этой системе раньше и на какой сборке Windows.
    pub applied: sys::applied::AppliedState,
    /// Сборка этой Windows сейчас.
    pub windows_build: String,
    /// Windows обновилась после применения: предложить проверить, что вернулось.
    pub reapply_due: bool,
    /// Идущее настоящее применение: подпись шага → id пункта. По окончании
    /// успешные пункты записываются в applied.toml.
    pending_applied: Option<std::collections::HashMap<String, String>>,
    /// Режим группы, ждущий подтверждения опасного пункта: (все пункты группы, пункты режима).
    pending_preset: Option<(Vec<String>, Vec<String>)>,
    /// Готовая сборка, ждущая подтверждения замены своего выбора.
    pub pending_build: Option<String>,
    /// Что даёт каждая готовая сборка: (id, отмеченные пункты, программы).
    /// Каталоги не меняются, поэтому считается один раз.
    build_targets: Vec<(String, HashSet<String>, HashSet<String>)>,
    /// Советы по железу уже учтены для выбора по умолчанию.
    pub(crate) hw_checked: bool,
}

impl WinForgeApp {
    pub fn new() -> Self {
        let (cat, catalog_errors) = Catalogs::load();
        let mut app = Self {
            lang: Lang::Uk,
            tab: Tab::Home,
            mode: Mode::Build,
            cat,
            catalog_errors,
            selected_apps: HashSet::new(),
            enabled: HashSet::new(),
            search: String::new(),
            image: ImageSettings::default(),
            install: InstallSettings::default(),
            tools: ToolsState::default(),
            profile_name: "my-profile".into(),
            confirm: None,
            job: None,
            usb_confirm: String::new(),
            toast: None,
            bg_tasks: Vec::new(),
            applied: sys::applied::load(),
            windows_build: sys::applied::windows_build(),
            reapply_due: false,
            pending_applied: None,
            pending_preset: None,
            pending_build: None,
            build_targets: Vec::new(),
            hw_checked: false,
        };
        // Заранее: к переходу в «Цей Windows» особенности ПК уже будут известны.
        sys::probe::detect_traits_in_background();
        app.reapply_due = app.applied.build_changed(&app.windows_build);
        app.select_defaults();
        app.build_targets = app
            .cat
            .builds
            .build
            .iter()
            .map(|b| {
                let (enabled, apps) = app.build_target(b);
                (b.id.clone(), enabled, apps)
            })
            .collect();
        app
    }

    /// Выбор при запуске: программы набора «base» и рекомендованные пункты.
    fn select_defaults(&mut self) {
        self.apply_preset("base");
        // Реестр и контекстное меню стартуют пустыми: это разовые действия по желанию.
        for section in [Section::Privacy, Section::System, Section::Removal, Section::Cleanup] {
            self.set_recommended(section);
        }
    }

    /// Что отметит готовая сборка: (пункты, программы), без учёта советов по
    /// железу. Если советы уже сработали (был заход в «Налаштувати цю Windows»),
    /// снятое ими убирает `apply_build`.
    fn build_target(&self, b: &crate::catalog::BuildPreset) -> (HashSet<String>, HashSet<String>) {
        let mut enabled = HashSet::new();
        let mut apps = HashSet::new();
        let preset_apps = |name: &str| -> Vec<String> {
            self.cat
                .apps
                .category
                .iter()
                .flat_map(|c| c.app.iter())
                .filter(|a| a.presets.iter().any(|p| p == name))
                .map(|a| a.id.clone())
                .collect()
        };
        if b.base == crate::catalog::BuildBase::Recommended {
            apps.extend(preset_apps("base"));
            for section in [Section::Privacy, Section::System, Section::Removal, Section::Cleanup] {
                enabled.extend(self.section_items(section).into_iter().filter(|(_, r)| *r).map(|(id, _)| id));
            }
        }
        // Опасное, защита и отключение обновлений — только своим кликом с
        // подтверждением, даже если такой id окажется в builds.toml с диска.
        enabled.extend(b.add.iter().filter(|id| Self::build_may_add(self.find_item(id), id)).cloned());
        for id in &b.remove {
            enabled.remove(id);
        }
        if !b.apps.is_empty() {
            apps.extend(preset_apps(&b.apps));
        }
        (enabled, apps)
    }

    /// Можно ли готовой сборке включить этот пункт сразу, без подтверждения.
    fn build_may_add(item: Option<(String, Risk, String)>, id: &str) -> bool {
        matches!(item, Some((_, risk, _)) if risk != Risk::Danger)
            && !id.starts_with("sec-")
            && !id.starts_with("upd-")
    }

    /// id пунктов, которые советы по железу уже сняли с выбора (в любом режиме:
    /// снятое в «Налаштувати цю Windows» остаётся снятым и после возврата).
    fn hw_removed_ids(&self) -> HashSet<&str> {
        let found = match sys::probe::traits() {
            Some(found) if self.hw_checked => found,
            _ => return HashSet::new(),
        };
        // Те же пункты, что снимает apply_hw_hints_once: рекомендованные из
        // приватности и системы.
        [&self.cat.privacy, &self.cat.system]
            .into_iter()
            .flat_map(|c| c.group.iter())
            .flat_map(|g| g.tweak.iter())
            .filter(|t| t.recommended && t.avoid.iter().any(|a| found.contains(a)))
            .map(|t| t.id.as_str())
            .collect()
    }

    /// Готовая сборка, которой совпадает текущий выбор. Пункты, снятые советами
    /// по железу, сравнению не мешают.
    pub fn active_build(&self) -> Option<&str> {
        let discouraged = self.hw_removed_ids();
        self.build_targets
            .iter()
            .find(|(_, enabled, apps)| *apps == self.selected_apps && matches_build(&self.enabled, enabled, &discouraged))
            .map(|(id, _, _)| id.as_str())
    }

    /// Ставит выбор готовой сборки целиком и переключает в «Зібрати нову Windows».
    /// Язык, настройки образа и учётная запись не меняются.
    pub fn apply_build(&mut self, id: &str) -> bool {
        let Some((_, enabled, apps)) = self.build_targets.iter().find(|(b, _, _)| b == id) else {
            return false;
        };
        let (enabled, apps) = (enabled.clone(), apps.clone());
        // Советы по железу срабатывают один раз; если уже сработали, сборка не
        // возвращает снятое (иначе оно применилось бы и к этому ПК).
        let removed: HashSet<String> = self.hw_removed_ids().into_iter().map(str::to_owned).collect();
        self.enabled = enabled.into_iter().filter(|id| !removed.contains(id)).collect();
        self.selected_apps = apps;
        self.set_mode(Mode::Build);
        true
    }

    /// Клик по готовой сборке. Если сейчас отмечен свой набор (не совпадает ни с
    /// одной сборкой), сначала спрашиваем: замена сотрёт его.
    pub fn request_build(&mut self, id: &str) -> bool {
        let empty = self.enabled.is_empty() && self.selected_apps.is_empty();
        if empty || self.active_build().is_some() {
            return self.apply_build(id);
        }
        self.pending_build = Some(id.to_owned());
        false
    }

    /// Название готовой сборки на текущем языке.
    pub fn build_name(&self, id: &str) -> String {
        self.cat
            .builds
            .build
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.name.get(self.lang).to_owned())
            .unwrap_or_default()
    }

    /// Короткая запись для перевода: `self.tr("укр", "eng")`.
    pub fn tr<'a>(&self, uk: &'a str, en: &'a str) -> &'a str {
        self.lang.tr(uk, en)
    }

    pub fn notify(&mut self, ctx: &egui::Context, message: impl Into<String>) {
        let until = ctx.input(|i| i.time) + 2.8;
        self.toast = Some((message.into(), until));
    }

    /// Запускает короткую задачу в фоне; её результат покажется уведомлением.
    pub fn spawn_task(&mut self, task: impl FnOnce() -> String + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
        self.bg_tasks.push(rx);
    }

    /// Забирает результаты завершившихся фоновых задач.
    fn poll_tasks(&mut self, ctx: &egui::Context) {
        let mut done = Vec::new();
        self.bg_tasks.retain(|rx| match rx.try_recv() {
            Ok(msg) => {
                done.push(msg);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        if let Some(msg) = done.pop() {
            self.notify(ctx, msg);
        }
        if !self.bg_tasks.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    /// Каталог твиков раздела (для «Удаления» — None, у него свой формат).
    pub fn section_catalog(&self, section: Section) -> Option<&TweakCatalog> {
        match section {
            Section::Privacy => Some(&self.cat.privacy),
            Section::System => Some(&self.cat.system),
            Section::Cleanup => Some(&self.cat.cleaner),
            Section::Registry => Some(&self.cat.registry),
            Section::Integrator => Some(&self.cat.integrator),
            Section::Removal => None,
        }
    }

    /// Все пункты раздела: (id, рекомендуется ли).
    pub fn section_items(&self, section: Section) -> Vec<(String, bool)> {
        match self.section_catalog(section) {
            Some(catalog) => catalog
                .group
                .iter()
                .flat_map(|g| g.tweak.iter().map(|t| (t.id.clone(), t.recommended)))
                .collect(),
            None => self
                .cat
                .bloat
                .app
                .iter()
                .map(|a| (a.id.clone(), a.recommended))
                .collect(),
        }
    }

    /// Почему пункт не советуется для этого ПК (только в режиме «Цей Windows»:
    /// образ может ставиться на другой компьютер). None — советов нет.
    pub fn hw_warning(&self, avoid: &[HwTrait]) -> Option<&'static str> {
        if self.mode != Mode::Live || avoid.is_empty() {
            return None;
        }
        let found = sys::probe::traits()?;
        let t = avoid.iter().find(|t| found.contains(t))?;
        Some(match t {
            HwTrait::Laptop => self.tr("Не радимо: цей ПК — ноутбук", "Not advised: this PC is a laptop"),
            HwTrait::Hdd => self.tr("Не радимо: Windows стоїть на HDD", "Not advised: Windows is on a hard drive"),
            HwTrait::Ssd => self.tr("Не радимо: Windows стоїть на SSD", "Not advised: Windows is on an SSD"),
        })
    }

    /// Не советуется ли пункт с этим id для этого ПК.
    pub fn hw_discouraged(&self, id: &str) -> bool {
        self.cat
            .tweak_catalogs()
            .into_iter()
            .flat_map(|c| c.group.iter())
            .flat_map(|g| g.tweak.iter())
            .find(|t| t.id == id)
            .is_some_and(|t| self.hw_warning(&t.avoid).is_some())
    }

    pub fn set_recommended(&mut self, section: Section) {
        for (id, recommended) in self.section_items(section) {
            if recommended && !self.hw_discouraged(&id) {
                self.enabled.insert(id);
            } else {
                self.enabled.remove(&id);
            }
        }
    }

    pub fn clear_section(&mut self, section: Section) {
        for (id, _) in self.section_items(section) {
            self.enabled.remove(&id);
        }
    }

    /// (включено, всего)
    pub fn count_enabled(&self, section: Section) -> (usize, usize) {
        let items = self.section_items(section);
        let on = items.iter().filter(|(id, _)| self.enabled.contains(id)).count();
        (on, items.len())
    }

    /// Включённые id раздела в порядке каталога.
    pub fn enabled_in(&self, section: Section) -> Vec<String> {
        self.section_items(section)
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| self.enabled.contains(id))
            .collect()
    }

    /// Название, риск и предупреждение пункта на текущем языке.
    pub fn find_item(&self, id: &str) -> Option<(String, Risk, String)> {
        let l = self.lang;
        for catalog in self.cat.tweak_catalogs() {
            for group in &catalog.group {
                if let Some(t) = group.tweak.iter().find(|t| t.id == id) {
                    let warning = t.warning.as_ref().map(|w| w.get(l).to_owned()).unwrap_or_default();
                    return Some((t.name.get(l).to_owned(), t.risk, warning));
                }
            }
        }
        self.cat.bloat.app.iter().find(|a| a.id == id).map(|a| {
            let warning = a.warning.as_ref().map(|w| w.get(l).to_owned()).unwrap_or_default();
            (a.name.get(l).to_owned(), a.risk, warning)
        })
    }

    /// Клик по переключателю/карточке. Опасные пункты сначала спрашивают подтверждение.
    pub fn click_item(&mut self, id: &str) {
        if self.enabled.remove(id) {
            return;
        }
        if let Some((_, risk, _)) = self.find_item(id) {
            if risk == Risk::Danger {
                self.confirm = Some(id.to_owned());
            } else {
                self.enabled.insert(id.to_owned());
            }
        }
    }

    /// Режим группы: включает ровно `chosen` из `all`. Опасный пункт, как и при
    /// обычном клике, включается только после подтверждения.
    /// Если в режиме есть опасный пункт, ничего не меняется до подтверждения
    /// (отмена оставляет прежний выбор).
    pub fn select_preset(&mut self, all: &[String], chosen: &[String]) {
        let danger = chosen
            .iter()
            .find(|id| matches!(self.find_item(id), Some((_, Risk::Danger, _))));
        if let Some(id) = danger {
            self.confirm = Some(id.clone());
            self.pending_preset = Some((all.to_vec(), chosen.to_vec()));
            return;
        }
        self.set_group_selection(all, chosen);
    }

    fn set_group_selection(&mut self, all: &[String], chosen: &[String]) {
        for id in all {
            self.enabled.remove(id);
        }
        for id in chosen {
            if self.find_item(id).is_some() {
                self.enabled.insert(id.clone());
            }
        }
    }

    pub fn toggle_app(&mut self, id: &str) {
        if !self.selected_apps.remove(id) {
            self.selected_apps.insert(id.to_owned());
        }
    }

    /// Добавляет программы пресета к уже выбранным. Возвращает, сколько добавилось.
    pub fn apply_preset(&mut self, preset: &str) -> usize {
        let ids: Vec<String> = self
            .cat
            .apps
            .category
            .iter()
            .flat_map(|c| c.app.iter())
            .filter(|a| a.presets.iter().any(|p| p == preset))
            .map(|a| a.id.clone())
            .collect();
        let before = self.selected_apps.len();
        self.selected_apps.extend(ids);
        self.selected_apps.len() - before
    }

    fn tab_badge(&self, tab: Tab) -> Option<usize> {
        match tab {
            Tab::Apps => Some(self.selected_apps.len()),
            Tab::Privacy => Some(self.count_enabled(Section::Privacy).0),
            Tab::System => Some(self.count_enabled(Section::System).0),
            Tab::Removal => Some(self.count_enabled(Section::Removal).0),
            Tab::Cleanup => Some(self.count_enabled(Section::Cleanup).0),
            Tab::Registry => Some(self.count_enabled(Section::Registry).0),
            Tab::Integrator => Some(self.count_enabled(Section::Integrator).0),
            _ => None,
        }
    }

    pub fn iso_file_name(&self) -> Option<String> {
        let path = self.image.iso_path.trim();
        if path.is_empty() {
            return None;
        }
        Some(
            std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_owned()),
        )
    }

    /// Запускает операцию. `preview = true` — только чтение состояния.
    pub fn start_job(&mut self, _ctx: &egui::Context, kind: JobKind, preview: bool) {
        if kind == JobKind::BuildIso {
            self.usb_confirm.clear();
            self.job = Some(JobState::Build(self.generate_build()));
            return;
        }
        self.pending_applied = (kind == JobKind::ApplyLive && !preview).then(|| self.applied_labels());
        let mut work = self.build_work(kind);
        // Перед настоящими изменениями — точка восстановления Windows.
        if !preview && self.tools.restore_point && kind.makes_restore_point() {
            if let run::Work::Apply { units, guard, .. } = &mut work {
                if !units.is_empty() {
                    units.insert(0, self.restore_point_unit());
                    // Без точки восстановления дальше не идём: её просили ради безопасности.
                    *guard = true;
                }
            }
        }
        self.job = Some(JobState::Run {
            kind,
            runner: run::Runner::start(preview, work, self.lang),
        });
    }

    /// Подписи шагов применения (как в tweak_units / removal_units) → id пунктов.
    fn applied_labels(&self) -> std::collections::HashMap<String, String> {
        let l = self.lang;
        let mut map = std::collections::HashMap::new();
        for section in [Section::Privacy, Section::System] {
            if let Some(cat) = self.section_catalog(section) {
                for t in cat.group.iter().flat_map(|g| g.tweak.iter()) {
                    if self.enabled.contains(&t.id) && has_live_actions(&t.actions) {
                        map.insert(t.name.get(l).to_owned(), t.id.clone());
                    }
                }
            }
        }
        for a in self.cat.bloat.app.iter().filter(|a| self.enabled.contains(&a.id) && has_live_actions(&a.actions)) {
            map.insert(a.name.get(l).to_owned(), a.id.clone());
        }
        map
    }

    /// Когда настоящее применение закончилось: записывает пункты, которые прошли
    /// без ошибок, и текущую сборку Windows. Ничего не прошло — ничего не пишем.
    fn record_applied(&mut self) {
        let Some(JobState::Run { kind: JobKind::ApplyLive, runner }) = &self.job else { return };
        let snap = runner.snapshot();
        if snap.preview || !snap.finished {
            return;
        }
        let Some(labels) = self.pending_applied.take() else { return };
        let ids: Vec<String> = snap
            .steps
            .iter()
            .filter(|s| matches!(s.outcome, run::Outcome::Good(_)))
            .filter_map(|s| labels.get(&s.label).cloned())
            .collect();
        if !ids.is_empty() {
            self.applied.merge(ids, &self.windows_build);
            self.reapply_due = false;
            let _ = sys::applied::save(&self.applied);
        }
    }

    /// После успешного отката: убирает из списка применённого пункты, чьи
    /// изменения реестра и служб больше не действуют. Иначе после следующего
    /// обновления Windows отменённое выглядело бы «вернувшимся».
    pub fn prune_applied_after_undo(&mut self) {
        let before = self.applied.ids.len();
        let mut keep = Vec::new();
        for id in std::mem::take(&mut self.applied.ids) {
            let actions: Vec<&Action> = self
                .cat
                .tweak_catalogs()
                .into_iter()
                .flat_map(|c| c.group.iter())
                .flat_map(|g| g.tweak.iter())
                .filter(|t| t.id == id)
                .flat_map(|t| t.actions.iter())
                .filter(|a| matches!(a.kind(), crate::catalog::ActionKind::Reg | crate::catalog::ActionKind::Service))
                .collect();
            // Без проверяемых действий (удаление приложений, задачи) — оставляем.
            let still = actions.is_empty()
                || actions.iter().any(|a| sys::engine::status(a) == sys::engine::Status::Applied);
            if still {
                keep.push(id);
            }
        }
        self.applied.ids = keep;
        if self.applied.ids.len() != before {
            let _ = sys::applied::save(&self.applied);
        }
    }

    /// Применённые раньше пункты, которые ещё есть в каталогах.
    pub fn applied_known_ids(&self) -> Vec<String> {
        let known: HashSet<String> = [Section::Privacy, Section::System, Section::Removal]
            .into_iter()
            .flat_map(|s| self.section_items(s))
            .map(|(id, _)| id)
            .collect();
        self.applied.ids.iter().filter(|id| known.contains(*id)).cloned().collect()
    }

    /// Выбирает ровно то, что применяли раньше: остальной выбор твиков, удалений
    /// и программ снимается, чтобы предпросмотр показал только это.
    pub fn reselect_applied(&mut self) -> usize {
        let ids = self.applied_known_ids();
        for section in [Section::Privacy, Section::System, Section::Removal] {
            self.clear_section(section);
        }
        self.selected_apps.clear();
        let n = ids.len();
        self.enabled.extend(ids);
        n
    }

    /// Один раз в режиме «Цей Windows», когда особенности ПК известны: снимает
    /// рекомендованные пункты, которые для этого ПК не советуются (они могли
    /// включиться при запуске, ещё в режиме сборки).
    fn apply_hw_hints_once(&mut self, ctx: &egui::Context) {
        if self.hw_checked || self.mode != Mode::Live {
            return;
        }
        if sys::probe::traits().is_none() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
            return;
        }
        self.hw_checked = true;
        let off: Vec<String> = [Section::Privacy, Section::System]
            .into_iter()
            .flat_map(|s| self.section_items(s))
            .filter(|(id, recommended)| *recommended && self.enabled.contains(id) && self.hw_discouraged(id))
            .map(|(id, _)| id)
            .collect();
        if !off.is_empty() {
            for id in &off {
                self.enabled.remove(id);
            }
            let msg = match self.lang {
                Lang::Uk => format!("Знято пунктів, які не радимо для цього ПК: {}", off.len()),
                Lang::En => format!("Unselected items not advised for this PC: {}", off.len()),
            };
            self.notify(ctx, msg);
        }
    }

    /// «Не нагадувати»: эта сборка считается проверенной.
    pub fn dismiss_reapply(&mut self) {
        self.applied.build = self.windows_build.clone();
        self.reapply_due = false;
        let _ = sys::applied::save(&self.applied);
    }

    /// Точка восстановления. Windows создаёт не больше одной в сутки: если сегодня
    /// уже была, Checkpoint-Computer молча пропускает — откатиться можно к ней.
    fn restore_point_unit(&self) -> run::Unit {
        run::Unit {
            label: self.tr("Точка відновлення Windows", "Windows restore point").into(),
            actions: vec![Action {
                run: Some(RESTORE_POINT_SCRIPT.into()),
                shell: Some("powershell".into()),
                when: Some("live".into()),
                ..Default::default()
            }],
        }
    }

    fn build_work(&self, kind: JobKind) -> run::Work {
        match kind {
            JobKind::Clean => run::Work::Clean {
                units: self.clean_units(),
            },
            JobKind::RegistryFix => {
                let mut units = self.tweak_units(Section::Registry);
                if self.tools.restart_explorer {
                    units.push(run::Unit {
                        label: self.tr("Перезапуск Провідника", "Restart Explorer").into(),
                        actions: vec![Action {
                            run: Some("taskkill /f /im explorer.exe & start explorer.exe".into()),
                            shell: Some("cmd".into()),
                            when: Some("live".into()),
                            ..Default::default()
                        }],
                    });
                }
                run::Work::Apply {
                    label: self.tr("Виправлення реєстру", "Registry fixes").into(),
                    units,
                    guard: false,
                }
            }
            JobKind::ContextMenu => run::Work::Apply {
                label: self.tr("Контекстне меню", "Context menu").into(),
                units: self.integrator_units(),
                guard: false,
            },
            JobKind::UpdateApps => run::Work::Apply {
                label: self.tr("Оновлення програм", "Updating apps").into(),
                units: vec![run::Unit {
                    label: self.tr("Оновити всі програми (winget)", "Update all apps (winget)").into(),
                    actions: vec![Action {
                        run: Some(winget_upgrade_all_script(self.lang)),
                        shell: Some("powershell".into()),
                        when: Some("live".into()),
                        ..Default::default()
                    }],
                }],
                guard: false,
            },
            JobKind::ApplyLive => {
                // Сначала программы: твики могут остановить службы (BITS и т.п.),
                // нужные winget для скачивания.
                let mut units = self.app_install_units();
                units.extend(self.removal_units());
                units.extend(self.tweak_units(Section::Privacy));
                units.extend(self.tweak_units(Section::System));
                run::Work::Apply {
                    label: self.tr("Застосування до системи", "Applying to system").into(),
                    units,
                    guard: false,
                }
            }
            JobKind::BuildIso => run::Work::Apply {
                label: String::new(),
                units: Vec::new(),
                guard: false,
            },
        }
    }

    /// Единицы работы для раздела твиков (только пункты, которым есть что делать
    /// в этой Windows: пункт «лише для образу» здесь ничего не меняет).
    fn tweak_units(&self, section: Section) -> Vec<run::Unit> {
        let l = self.lang;
        let Some(catalog) = self.section_catalog(section) else {
            return Vec::new();
        };
        catalog
            .group
            .iter()
            .flat_map(|g| g.tweak.iter())
            .filter(|t| self.enabled.contains(&t.id) && has_live_actions(&t.actions))
            .map(|t| run::Unit {
                label: t.name.get(l).to_owned(),
                actions: t.actions.clone(),
            })
            .collect()
    }

    fn removal_units(&self) -> Vec<run::Unit> {
        let l = self.lang;
        self.cat
            .bloat
            .app
            .iter()
            .filter(|a| self.enabled.contains(&a.id) && has_live_actions(&a.actions))
            .map(|a| run::Unit {
                label: a.name.get(l).to_owned(),
                actions: a.actions.clone(),
            })
            .collect()
    }

    /// Пункты контекстного меню + команды Win+R (как записи App Paths).
    fn integrator_units(&self) -> Vec<run::Unit> {
        let mut units = self.tweak_units(Section::Integrator);
        for (alias, target) in &self.tools.run_commands {
            let alias = alias.trim();
            let target = target.trim();
            if alias.is_empty() || target.is_empty() {
                continue;
            }
            units.push(run::Unit {
                label: format!("Win+R: {alias}"),
                actions: vec![Action {
                    reg: Some(format!(
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\{alias}.exe"
                    )),
                    name: Some(String::new()),
                    sz: Some(target.to_owned()),
                    ..Default::default()
                }],
            });
        }
        units
    }

    /// Установка выбранных программ (winget-команды и свои установщики).
    fn app_install_units(&self) -> Vec<run::Unit> {
        let l = self.lang;
        let folder = self.install.folder.clone();
        let mut units = Vec::new();
        for cat in &self.cat.apps.category {
            for a in &cat.app {
                if self.selected_apps.contains(&a.id) && !a.winget.is_empty() {
                    units.push(run::Unit {
                        label: a.name.get(l).to_owned(),
                        actions: vec![Action {
                            run: Some(winget_live_script(
                                &a.winget,
                                sys::image::app_install_dir(&folder, a.name.get(Lang::En)).as_deref(),
                            )),
                            shell: Some("powershell".into()),
                            when: Some("live".into()),
                            ..Default::default()
                        }],
                    });
                }
            }
        }
        for c in &self.install.custom {
            if !self.selected_apps.contains(&c.id) {
                continue;
            }
            let cmd = match c.kind {
                CustomKind::Winget => winget_live_script(&c.value, None),
                CustomKind::Installer => sys::image::live_installer_script(&c.value, &c.args),
            };
            units.push(run::Unit {
                label: c.name.clone(),
                actions: vec![Action {
                    run: Some(cmd),
                    shell: Some("powershell".into()),
                    when: Some("live".into()),
                    ..Default::default()
                }],
            });
        }
        units
    }

    fn clean_units(&self) -> Vec<run::CleanUnit> {
        let l = self.lang;
        let mut out = Vec::new();
        for g in &self.cat.cleaner.group {
            for t in &g.tweak {
                if self.enabled.contains(&t.id) && (!t.paths.is_empty() || t.recycle) {
                    out.push(run::CleanUnit {
                        label: format!("{} — {}", g.name.get(l), t.name.get(l)),
                        paths: t.paths.clone(),
                        recycle: t.recycle,
                        stop_services: t.stop_services.clone(),
                    });
                }
            }
        }
        out
    }

    /// Что мешает собрать образ: с этими настройками установка остановилась бы с
    /// ошибкой или сборка стёрла бы нужные файлы. Пусто — можно готовить.
    fn build_problems(&self) -> Vec<String> {
        let l = self.lang;
        let img = &self.image;
        let mut out = Vec::new();
        let (username, computer_name) = img.names();
        if let Some(e) = sys::image::computer_name_error(computer_name) {
            out.push(format!("{}: {}", l.tr("Ім'я комп'ютера", "Computer name"), name_error_text(e, true, l)));
        }
        if img.local_account {
            if let Some(e) = sys::image::user_name_error(username, computer_name) {
                out.push(format!("{}: {}", l.tr("Ім'я користувача", "User name"), name_error_text(e, false, l)));
            }
        }
        let work = img.work_dir.trim();
        if work.is_empty() {
            out.push(l.tr("Вкажи робочу папку збірки", "Choose a build work folder").into());
        } else if work.contains(['[', ']']) {
            // Командлеты DISM могут принять скобки за маску, и сборка упала бы на полпути.
            out.push(
                l.tr(
                    "Робоча папка збірки: вибери шлях без квадратних дужок [ ]",
                    "Build work folder: pick a path without square brackets [ ]",
                )
                .into(),
            );
        }
        match img.output {
            OutputKind::Iso => {
                if img.output_path.trim().is_empty() {
                    out.push(l.tr("Вкажи, куди зберегти ISO", "Choose where to save the ISO").into());
                } else if same_file(&img.output_path, &img.iso_path) {
                    out.push(
                        l.tr(
                            "Готовий ISO збігається з вихідним образом — вибери іншу назву, інакше оригінал буде перезаписано",
                            "The output ISO is the same file as the source image. Pick another name, or the original would be overwritten",
                        )
                        .into(),
                    );
                }
            }
            OutputKind::Usb => {
                if let Some(usb) = &img.usb {
                    let installers = self
                        .install
                        .custom
                        .iter()
                        .filter(|c| self.selected_apps.contains(&c.id) && c.kind == CustomKind::Installer)
                        .map(|c| c.value.as_str());
                    let lost: Vec<&str> = [work, img.iso_path.trim(), img.drivers_path.trim()]
                        .into_iter()
                        .chain(installers)
                        .filter(|p| usb.holds(p))
                        .collect();
                    if !lost.is_empty() {
                        out.push(format!(
                            "{}: {}",
                            l.tr(
                                "На вибраній флешці лежать файли, потрібні для збірки, а її буде стерто. Перенеси їх на інший диск",
                                "The selected USB drive holds files the build needs, and it will be erased. Move them to another drive",
                            ),
                            lost.join("; ")
                        ));
                    }
                }
            }
        }
        out
    }

    /// Генерирует файлы сборки образа в папке данных: autounattend.xml,
    /// first-logon.cmd, setup-apps.ps1 и build.ps1.
    fn generate_build(&self) -> BuildResult {
        let l = self.lang;
        let dir = sys::data_dir().join("build");
        let problems = self.build_problems();
        if !problems.is_empty() {
            return BuildResult { ok: false, dir, lines: problems.iter().map(|p| format!("✖  {p}")).collect() };
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return BuildResult {
                ok: false,
                dir,
                lines: vec![format!("{}: {e}", l.tr("Не вдалося створити папку", "Could not create folder"))],
            };
        }

        // Действия выбранных твиков (приватность, система) и удаления, применимые к образу.
        let mut actions: Vec<&Action> = Vec::new();
        for section in [Section::Privacy, Section::System] {
            if let Some(cat) = self.section_catalog(section) {
                for t in cat.group.iter().flat_map(|g| g.tweak.iter()) {
                    if self.enabled.contains(&t.id) {
                        actions.extend(t.actions.iter());
                    }
                }
            }
        }
        for a in self.cat.bloat.app.iter().filter(|a| self.enabled.contains(&a.id)) {
            actions.extend(a.actions.iter());
        }
        actions.retain(|a| sys::engine::applies_image(a));

        let reg_lines: Vec<String> = actions.iter().filter_map(|a| sys::image::setup_reg_line(a)).collect();
        let feature_lines: Vec<String> =
            actions.iter().filter_map(|a| sys::image::setup_feature_line(a)).collect();
        let mut logon_lines: Vec<String> = actions.iter().filter_map(|a| sys::image::first_logon_line(a)).collect();
        let appx: Vec<String> = actions.iter().filter_map(|a| a.appx.clone()).collect();

        let folder = self.install.folder.as_str();
        let winget_ids: Vec<sys::image::WingetInstall> = self
            .cat
            .apps
            .category
            .iter()
            .flat_map(|c| c.app.iter())
            .filter(|a| self.selected_apps.contains(&a.id) && !a.winget.is_empty())
            .map(|a| sys::image::WingetInstall {
                id: a.winget.clone(),
                dir: sys::image::app_install_dir(folder, a.name.get(Lang::En)),
            })
            .chain(
                self.install
                    .custom
                    .iter()
                    .filter(|c| self.selected_apps.contains(&c.id) && c.kind == CustomKind::Winget)
                    .map(|c| sys::image::WingetInstall {
                        id: c.value.clone(),
                        dir: sys::image::app_install_dir(folder, &c.name),
                    }),
            )
            .collect();
        // Свои установщики: файлы с этого ПК едут на носителе в WinForge\Installers,
        // в новой системе их путь — C:\WinForge\Installers\<имя>. Ссылки качаются при входе.
        let chosen: Vec<&CustomApp> = self
            .install
            .custom
            .iter()
            .filter(|c| self.selected_apps.contains(&c.id) && c.kind == CustomKind::Installer)
            .collect();
        let local: Vec<&str> = chosen
            .iter()
            .filter(|c| !sys::installer::is_url(&c.value))
            .map(|c| c.value.trim())
            .collect();
        let staged = sys::installer::staged_names(&local);
        let installers: Vec<(String, String)> =
            local.iter().zip(&staged).map(|(from, name)| (from.to_string(), name.clone())).collect();
        let mut staged_iter = staged.iter();
        let custom: Vec<sys::image::CustomInstall> = chosen
            .iter()
            .map(|c| sys::image::CustomInstall {
                name: c.name.clone(),
                value: if sys::installer::is_url(&c.value) {
                    c.value.trim().to_owned()
                } else {
                    format!(
                        "{}\\Installers\\{}",
                        sys::image::SETUP_DIR,
                        staged_iter.next().map(String::as_str).unwrap_or("setup.exe")
                    )
                },
                args: c.args.clone(),
            })
            .collect();

        let build_ps1 = sys::image::build_script(&sys::image::BuildInput {
            source_iso: self.image.iso_path.trim(),
            output_iso: self.image.output_path.trim(),
            edition: EDITIONS[self.image.edition].1,
            drivers: &self.image.drivers_path,
            export_drivers: self.image.export_drivers,
            work_dir: self.image.work_dir.trim(),
            cleanup: self.image.cleanup,
            installers: &installers,
            usb: match (self.image.output, &self.image.usb) {
                (OutputKind::Usb, Some(u)) => Some(sys::image::UsbTarget {
                    number: u.number,
                    serial: &u.serial,
                    size: u.size,
                }),
                _ => None,
            },
        });

        // Скрипты установки вшиваются в autounattend.xml; копии рядом — чтобы их можно было прочитать.
        let ssid = self.image.wifi_ssid.trim();
        let product_key = sys::activation::normalize_key(&self.image.product_key);
        let specialize = sys::image::specialize_script_with(
            &appx,
            &reg_lines,
            &feature_lines,
            &sys::image::SpecializeOptions {
                copy_installers: !installers.is_empty(),
                wifi: !ssid.is_empty(),
                compact_os: self.image.compact_os,
                guest_tools: self.image.guest_tools,
                product_key: product_key.is_some(),
                kms: sys::activation::parse_kms_host(&self.image.kms_host),
                this_pc_drivers: self.image.export_drivers,
            },
        );
        if !ssid.is_empty() || product_key.is_some() {
            // Установщик переписывает копии файла ответов в конце установки — чистим ещё раз.
            // Первой строкой: что бы ни случилось с твиками ниже, пароль и ключ не останутся.
            logon_lines.insert(0, sys::image::secrets_scrub_logon_line());
        }
        if self.image.local_account && !self.image.password.is_empty() {
            logon_lines.insert(0, sys::image::account_scrub_logon_line());
            if self.image.auto_login {
                logon_lines.insert(0, sys::image::autologon_off_line());
            }
        }
        let first_logon = sys::image::first_logon_script(&logon_lines);
        let setup_apps = sys::image::setup_apps_script(&winget_ids, &custom, self.install.delete_installers);
        let mut embedded = vec![
            (format!("{}\\specialize.ps1", sys::image::SETUP_DIR), specialize.clone()),
            (format!("{}\\first-logon.cmd", sys::image::SETUP_DIR), first_logon.clone()),
            (format!("{}\\setup-apps.ps1", sys::image::SETUP_DIR), setup_apps.clone()),
        ];
        if !ssid.is_empty() {
            embedded.push((
                sys::image::WIFI_PROFILE.to_owned(),
                sys::image::wifi_profile_xml(ssid, &self.image.wifi_password),
            ));
        }
        if let Some(key) = &product_key {
            embedded.push((sys::image::PRODUCT_KEY_FILE.to_owned(), key.clone()));
        }

        let files: [(&str, String); 5] = [
            ("autounattend.xml", self.make_unattend(embedded)),
            ("specialize.ps1", specialize),
            ("first-logon.cmd", first_logon),
            ("setup-apps.ps1", setup_apps),
            ("build.ps1", build_ps1),
        ];
        let mut lines = Vec::new();
        let mut ok = true;
        for (name, content) in files {
            let path = dir.join(name);
            // PowerShell 5 читает скрипты без BOM в кодировке ANSI — добавляем BOM.
            let bytes = if name.ends_with(".ps1") {
                let mut b = vec![0xEF, 0xBB, 0xBF];
                b.extend_from_slice(content.as_bytes());
                b
            } else {
                content.into_bytes()
            };
            match std::fs::write(&path, bytes) {
                Ok(()) => lines.push(format!("✔  {name}")),
                Err(e) => {
                    ok = false;
                    lines.push(format!("✖  {name}: {e}"));
                }
            }
        }
        lines.push(String::new());
        lines.push(match l {
            Lang::Uk => format!(
                "Реєстр: {}, компоненти: {}, при першому вході: {}, застосунків до видалення: {}, програм: {}",
                reg_lines.len(),
                feature_lines.len(),
                logon_lines.len(),
                appx.len(),
                winget_ids.len() + custom.len()
            ),
            Lang::En => format!(
                "Registry: {}, features: {}, at first sign-in: {}, apps to remove: {}, apps to install: {}",
                reg_lines.len(),
                feature_lines.len(),
                logon_lines.len(),
                appx.len(),
                winget_ids.len() + custom.len()
            ),
        });
        BuildResult { ok, dir, lines }
    }

    /// autounattend.xml из настроек образа; `files` вшиваются в него и
    /// распаковываются установщиком в новой системе.
    fn make_unattend(&self, files: Vec<(String, String)>) -> String {
        let img = &self.image;
        let ui_lang = if img.language == 0 { "uk-UA" } else { "en-US" };
        let locales = KEYBOARD_LOCALES[img.keyboard.min(KEYBOARD_LOCALES.len() - 1)];
        let tz = TIMEZONE_IDS[img.timezone.min(TIMEZONE_IDS.len() - 1)];
        let (username, computer_name) = img.names();
        sys::image::Unattend {
            ui_language: ui_lang.into(),
            input_locales: locales.into(),
            timezone: tz.into(),
            username: username.into(),
            password: img.password.clone(),
            computer_name: computer_name.into(),
            local_account: img.local_account,
            auto_login: img.auto_login,
            bypass_tpm: img.bypass_tpm,
            no_network: img.no_network,
            files,
        }
        .xml()
    }

    /// Сколько МБ освободит очистка по результатам анализа.
    pub fn analysis_total(&self) -> u64 {
        self.tools
            .analysis
            .as_ref()
            .map(|items| items.iter().map(|(_, mb)| mb).sum())
            .unwrap_or(0)
    }

    /// Сколько отмеченных своих программ (всего, из них со своим установщиком).
    pub fn selected_custom(&self) -> (usize, usize) {
        let selected: Vec<_> = self
            .install
            .custom
            .iter()
            .filter(|a| self.selected_apps.contains(&a.id))
            .collect();
        let installers = selected.iter().filter(|a| a.kind == CustomKind::Installer).count();
        (selected.len(), installers)
    }

    // -----------------------------------------------------------------------
    // Боковое меню и нижняя панель
    // -----------------------------------------------------------------------

    /// Переключает режим; вкладка, которой нет в новом режиме, сменяется на «Головну».
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        if mode == Mode::Live {
            sys::probe::detect_traits_in_background();
        }
        if !self.tab.in_mode(mode) {
            self.tab = Tab::Home;
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav")
            .resizable(false)
            .exact_width(236.0)
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(Margin::symmetric(12, 18)),
            )
            .show(ctx, |ui| {
                widgets::logo(ui);
                ui.add_space(14.0);
                // Режим: собрать новую Windows или настроить ту, что стоит.
                let mut mode = self.mode;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let width = ui.available_width();
                    for (m, text, hint) in [
                        (
                            Mode::Build,
                            self.tr("💿  Зібрати нову Windows", "💿  Build a new Windows"),
                            self.tr("Свій образ: флешка або ISO", "Your own image: USB drive or ISO"),
                        ),
                        (
                            Mode::Live,
                            self.tr("💻  Налаштувати цю Windows", "💻  Tune this Windows"),
                            self.tr(
                                "Твіки, програми та інструменти для вже встановленої системи",
                                "Tweaks, apps and tools for the system that is already installed",
                            ),
                        ),
                    ] {
                        let selected = mode == m;
                        let button = egui::Button::new(
                            RichText::new(text).size(13.0).color(if selected { Color32::WHITE } else { TEXT }),
                        )
                        .fill(if selected { ACCENT } else { Color32::TRANSPARENT })
                        .min_size(vec2(width, 30.0));
                        if ui.add(button).on_hover_text(hint).clicked() {
                            mode = m;
                        }
                    }
                });
                if mode != self.mode {
                    self.set_mode(mode);
                }
                ui.add_space(8.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let steps = Tab::steps(self.mode);
                        let sections: Vec<(Option<&str>, &[Tab])> = match self.mode {
                            Mode::Build => vec![
                                (None, &steps[..1]),
                                (Some(self.tr("КРОКИ ЗБІРКИ", "BUILD STEPS")), &steps[1..]),
                            ],
                            Mode::Live => vec![
                                (None, &steps[..1]),
                                (Some(self.tr("НАЛАШТУВАННЯ", "SETTINGS")), &steps[1..]),
                                (Some(self.tr("ІНСТРУМЕНТИ", "TOOLS")), &Tab::TOOLS[..]),
                            ],
                        };
                        for (label, tabs) in sections {
                            if let Some(label) = label {
                                ui.add_space(12.0);
                                ui.label(RichText::new(format!("   {label}")).size(11.0).color(MUTED));
                                ui.add_space(4.0);
                            }
                            for &tab in tabs {
                                let badge = self.tab_badge(tab);
                                if widgets::nav_item(ui, tab.icon(), tab.title(self.lang), self.tab == tab, badge)
                                    .clicked()
                                {
                                    self.tab = tab;
                                }
                            }
                        }
                        ui.add_space(8.0);
                    });
            });
    }

    fn bottom_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("bottom")
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR)
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Переключатель языка интерфейса
                    ui.label(RichText::new("🌐").color(MUTED))
                        .on_hover_text(self.tr("Мова інтерфейсу", "Interface language"));
                    for lang in Lang::ALL {
                        let selected = self.lang == lang;
                        let text = RichText::new(lang.name()).color(if selected { Color32::WHITE } else { TEXT });
                        if ui.selectable_label(selected, text).clicked() {
                            self.lang = lang;
                        }
                    }
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.label(RichText::new(self.tr("Профіль", "Profile")).color(MUTED));
                    ui.add(egui::TextEdit::singleline(&mut self.profile_name).desired_width(130.0));
                    if ui.button(self.tr("💾 Зберегти", "💾 Save")).clicked() {
                        if let Some(msg) = self.save_profile_dialog() {
                            self.notify(ui.ctx(), msg);
                        }
                    }
                    if ui.button(self.tr("📂 Відкрити", "📂 Open")).clicked() {
                        if let Some(msg) = self.open_profile_dialog() {
                            self.notify(ui.ctx(), msg);
                        }
                    }

                    // «Назад» / «Далее» — только на шагах сборки.
                    let steps = Tab::steps(self.mode);
                    let Some(idx) = self.tab.step_index(self.mode) else {
                        return;
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(next) = steps.get(idx + 1) {
                            let label = format!("{}: {}  →", self.tr("Далі", "Next"), next.title(self.lang));
                            if widgets::primary_button(ui, &label).clicked() {
                                self.tab = *next;
                            }
                        }
                        if idx > 0 && widgets::secondary_button(ui, self.tr("←  Назад", "←  Back")).clicked() {
                            self.tab = steps[idx - 1];
                        }
                    });
                });
            });
    }

    // -----------------------------------------------------------------------
    // Диалоги и уведомления
    // -----------------------------------------------------------------------

    /// «Замінити свій вибір готовою збіркою?»
    fn build_modal(&mut self, ctx: &egui::Context) {
        let Some(id) = self.pending_build.clone() else {
            return;
        };
        let l = self.lang;
        let name = self.build_name(&id);
        let mut decision: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::new("build-confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(
                RichText::new(l.tr("Замінити свій вибір?", "Replace your selection?"))
                    .font(FontId::new(20.0, theme::bold()))
                    .color(TEXT),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} «{name}» {}",
                    l.tr("Збірка", "The"),
                    l.tr(
                        "замінить усі галочки: програми (і твої інсталятори), твіки, видалення, очищення, реєстр і контекстне меню — і перемкне в «Зібрати нову Windows». Мова, образ, обліковий запис і сам список твоїх програм не зміняться. Щоб зберегти свій набір, натисни «Скасувати», а потім «Зберегти» внизу.",
                        "build replaces every checkbox: apps (and your own installers), tweaks, removal, cleanup, registry and context menu, and switches to Build a new Windows. Language, image, account and the list of your own apps stay as they are. To keep your set, press Cancel, then Save at the bottom.",
                    )
                ))
                .color(MUTED),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, l.tr("Замінити", "Replace")).clicked() {
                    decision = Some(true);
                }
                if widgets::secondary_button(ui, l.tr("Скасувати", "Cancel")).clicked() {
                    decision = Some(false);
                }
            });
        });
        if decision.is_none() && modal.should_close() {
            decision = Some(false);
        }
        match decision {
            Some(true) => {
                self.pending_build = None;
                if self.apply_build(&id) {
                    self.notify(ctx, format!("{}: {name}", l.tr("Обрано збірку", "Build selected")));
                }
            }
            Some(false) => self.pending_build = None,
            None => {}
        }
    }

    fn confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(id) = self.confirm.clone() else {
            return;
        };
        let Some((name, _, warning)) = self.find_item(&id) else {
            self.confirm = None;
            return;
        };
        let l = self.lang;

        let mut decision: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(
                RichText::new(l.tr("⚠  Небезпечне налаштування", "⚠  Risky setting"))
                    .font(FontId::new(20.0, theme::bold()))
                    .color(DANGER),
            );
            ui.add_space(6.0);
            ui.label(RichText::new(&name).strong().color(TEXT));
            ui.label(RichText::new(&warning).color(MUTED));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let accept = egui::Button::new(
                    RichText::new(l.tr("Все одно продовжити", "Continue anyway")).color(Color32::WHITE),
                )
                .fill(DANGER)
                .min_size(vec2(0.0, 32.0));
                if ui.add(accept).clicked() {
                    decision = Some(true);
                }
                if widgets::secondary_button(ui, l.tr("Скасувати", "Cancel")).clicked() {
                    decision = Some(false);
                }
            });
        });
        if decision.is_none() && modal.should_close() {
            decision = Some(false);
        }

        match decision {
            Some(true) => {
                match self.pending_preset.take() {
                    Some((all, chosen)) => self.set_group_selection(&all, &chosen),
                    None => {
                        self.enabled.insert(id);
                    }
                }
                self.confirm = None;
            }
            Some(false) => {
                self.confirm = None;
                self.pending_preset = None;
            }
            None => {}
        }
    }

    fn job_modal(&mut self, ctx: &egui::Context) {
        enum Decision {
            None,
            Close,
            Apply(JobKind),
            Elevate,
            OpenFolder(std::path::PathBuf),
            RunBuild(std::path::PathBuf, bool),
            CancelBuild,
        }
        if let Some(JobState::Building(run)) = &mut self.job {
            run.refresh();
        }
        let Some(job) = &self.job else {
            return;
        };
        let l = self.lang;
        let mut decision = Decision::None;

        match job {
            JobState::Build(result) => {
                let ok = result.ok;
                let lines = result.lines.clone();
                let dir = result.dir.clone();
                let source = self.image.iso_path.trim().to_owned();
                let source_ok = !source.is_empty() && std::path::Path::new(&source).is_file();
                let to_usb = self.image.output == OutputKind::Usb;
                let usb = self.image.usb.clone();
                egui::Modal::new(egui::Id::new("job")).show(ctx, |ui| {
                    ui.set_width(620.0);
                    ui.label(
                        RichText::new(l.tr("💿  Файли збірки образу", "💿  Image build files"))
                            .font(FontId::new(20.0, theme::bold()))
                            .color(TEXT),
                    );
                    ui.label(
                        RichText::new(l.tr(
                            "WinForge підготував файли. Саму збірку (10–20 хв) виконує build.ps1 від імені адміністратора. Твіки застосує інсталятор Windows під час встановлення.",
                            "WinForge prepared the files. build.ps1 does the build itself (10–20 min) as administrator. Windows Setup applies the tweaks during installation.",
                        ))
                        .size(12.5)
                        .color(MUTED),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(dir.display().to_string()).monospace().size(12.0).color(ACCENT));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for line in &lines {
                            let color = if line.starts_with('✖') { DANGER } else { TEXT };
                            ui.label(RichText::new(line).size(13.0).color(color));
                        }
                    });
                    ui.add_space(10.0);
                    if !ok {
                        ui.label(RichText::new(l.tr("Збірку не підготовлено: виправ помилки вище.", "The build is not ready: fix the errors above.")).color(DANGER));
                        ui.add_space(4.0);
                    }
                    if !source_ok {
                        ui.label(
                            RichText::new(l.tr(
                                "Щоб запустити збірку, вибери вихідний ISO на вкладці «Образ Windows».",
                                "To run the build, pick a source ISO on the Windows image tab.",
                            ))
                            .size(12.5)
                            .color(MODERATE),
                        );
                        ui.add_space(4.0);
                    }
                    match (to_usb, &usb) {
                        (true, None) => {
                            ui.label(
                                RichText::new(l.tr(
                                    "Флешку не вибрано: вибери її на вкладці «Збірка» і підготуй файли ще раз.",
                                    "No USB drive selected: pick one on the Build tab and prepare the files again.",
                                ))
                                .size(12.5)
                                .color(MODERATE),
                            );
                            ui.add_space(4.0);
                        }
                        (true, Some(u)) => {
                            if u.external {
                                ui.label(
                                    RichText::new(l.tr(
                                        "⚠ Це зовнішній жорсткий диск або SSD, а не флешка. Перевір, чи немає на ньому потрібних файлів.",
                                        "⚠ This is an external hard drive or SSD, not a flash drive. Check that it holds nothing you need.",
                                    ))
                                    .size(12.5)
                                    .color(DANGER),
                                );
                            }
                            let text = match l {
                                Lang::Uk => format!(
                                    "⚠ Флешку «{}» ({:.1} ГБ) буде повністю стерто. Щоб підтвердити, введи YES:",
                                    u.name,
                                    u.size_gb()
                                ),
                                Lang::En => format!(
                                    "⚠ The USB drive \"{}\" ({:.1} GB) will be fully erased. To confirm, type YES:",
                                    u.name,
                                    u.size_gb()
                                ),
                            };
                            ui.label(RichText::new(text).size(12.5).color(DANGER));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.usb_confirm)
                                    .hint_text("YES")
                                    .desired_width(120.0),
                            );
                            ui.add_space(4.0);
                        }
                        _ => {}
                    }
                    ui.horizontal(|ui| {
                        if widgets::secondary_button(ui, l.tr("Закрити", "Close")).clicked() {
                            decision = Decision::Close;
                        }
                        if widgets::secondary_button(ui, l.tr("📂 Відкрити папку", "📂 Open folder")).clicked() {
                            decision = Decision::OpenFolder(dir.clone());
                        }
                        let run_label = if to_usb {
                            l.tr("▶ Зібрати й записати на флешку", "▶ Build and write to USB")
                        } else {
                            l.tr("▶ Запустити збірку", "▶ Run the build")
                        };
                        let confirmed = !to_usb || (usb.is_some() && self.usb_confirm.trim() == "YES");
                        let run = ui.add_enabled(
                            ok && source_ok && confirmed,
                            egui::Button::new(RichText::new(run_label).color(Color32::WHITE))
                                .fill(if to_usb { DANGER } else { ACCENT })
                                .min_size(vec2(0.0, 32.0)),
                        );
                        if run.clicked() {
                            decision = Decision::RunBuild(dir.join("build.ps1"), to_usb);
                        }
                    });
                });
            }
            JobState::Building(run) => {
                let p = &run.progress;
                let running = run.running();
                let silent_exit = run.silent_exit();
                let elapsed = run.started.elapsed().as_secs();
                let title = if run.to_usb {
                    l.tr("💾  Запис флешки", "💾  Writing the USB drive")
                } else {
                    l.tr("💿  Збірка ISO", "💿  Building the ISO")
                };
                let labels = [
                    l.tr("Копіювання файлів інсталяції", "Copying installation files"),
                    l.tr("Вибір редакції Windows", "Selecting the Windows edition"),
                    l.tr("Файл відповідей з твіками", "Answer file with the tweaks"),
                    if run.to_usb {
                        l.tr("Запис на флешку", "Writing to the USB drive")
                    } else {
                        l.tr("Запис ISO-файлу", "Writing the ISO file")
                    },
                ];
                egui::Modal::new(egui::Id::new("job")).show(ctx, |ui| {
                    ui.set_width(560.0);
                    ui.label(RichText::new(title).font(FontId::new(20.0, theme::bold())).color(TEXT));
                    let time = format!("{}:{:02}", elapsed / 60, elapsed % 60);
                    let sub = if running {
                        match l {
                            Lang::Uk => format!("Іде збірка · {time}. Можна користуватися іншими програмами."),
                            Lang::En => format!("Building · {time}. You can use other programs meanwhile."),
                        }
                    } else {
                        match l {
                            Lang::Uk => format!("Тривалість: {time}"),
                            Lang::En => format!("Duration: {time}"),
                        }
                    };
                    ui.label(RichText::new(sub).size(12.5).color(MUTED));
                    ui.add_space(10.0);
                    let failed = p.error.is_some() || silent_exit.is_some();
                    ui.add(
                        egui::ProgressBar::new(p.fraction())
                            .show_percentage()
                            .fill(if failed { DANGER } else if p.done.is_some() { SAFE } else { ACCENT })
                            .animate(running),
                    );
                    ui.add_space(8.0);
                    for (i, label) in labels.iter().enumerate() {
                        let n = i as u32 + 1;
                        let (icon, color, extra) = if p.done.is_some() || n < p.step {
                            ("✔", SAFE, String::new())
                        } else if n == p.step && failed {
                            ("✖", DANGER, String::new())
                        } else if n == p.step {
                            let extra = match p.pct {
                                Some(pct) => format!(" — {pct}%"),
                                None => " …".to_owned(),
                            };
                            ("●", ACCENT, extra)
                        } else {
                            ("○", MUTED, String::new())
                        };
                        ui.label(RichText::new(format!("{icon}   {label}{extra}")).color(color));
                    }
                    for w in &p.warnings {
                        ui.add(egui::Label::new(RichText::new(format!("⚠ {w}")).size(12.5).color(MODERATE)).wrap());
                    }
                    ui.add_space(10.0);
                    if let Some(done) = &p.done {
                        let text = match l {
                            Lang::Uk => format!("Готово: {done}"),
                            Lang::En => format!("Done: {done}"),
                        };
                        ui.add(egui::Label::new(RichText::new(text).color(SAFE).strong()).wrap());
                    } else if let Some(err) = &p.error {
                        let text = if run.cancel_requested {
                            l.tr("Збірку скасовано.", "The build was cancelled.").to_owned()
                        } else {
                            match l {
                                Lang::Uk => format!("Помилка: {err}"),
                                Lang::En => format!("Error: {err}"),
                            }
                        };
                        ui.add(egui::Label::new(RichText::new(text).color(DANGER)).wrap());
                    } else if let Some(code) = silent_exit {
                        let text = match l {
                            Lang::Uk => format!("Збірка зупинилася без повідомлення (код {code}). Подивись журнал."),
                            Lang::En => format!("The build stopped without a message (code {code}). See the log."),
                        };
                        ui.add(egui::Label::new(RichText::new(text).color(DANGER)).wrap());
                    } else if run.cancel_requested {
                        ui.label(
                            RichText::new(l.tr(
                                "Зупиняємо… Вибір редакції не переривається — дочекайся кінця кроку.",
                                "Stopping… Selecting the edition can't be interrupted — wait for the step to end.",
                            ))
                            .size(12.5)
                            .color(MODERATE),
                        );
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if running {
                            let cancel = ui.add_enabled(
                                !run.cancel_requested,
                                egui::Button::new(l.tr("Скасувати", "Cancel")).min_size(vec2(0.0, 32.0)),
                            );
                            if cancel.clicked() {
                                decision = Decision::CancelBuild;
                            }
                        } else {
                            if widgets::secondary_button(ui, l.tr("Закрити", "Close")).clicked() {
                                decision = Decision::Close;
                            }
                            if p.done.is_some() {
                                let folder = if run.to_usb {
                                    None
                                } else {
                                    std::path::Path::new(self.image.output_path.trim()).parent().map(|d| d.to_path_buf())
                                };
                                if let Some(folder) = folder {
                                    if widgets::primary_button(ui, l.tr("📂 Відкрити папку з ISO", "📂 Open the ISO folder")).clicked() {
                                        decision = Decision::OpenFolder(folder);
                                    }
                                }
                            }
                        }
                        let log = p.log.clone().map(std::path::PathBuf::from).filter(|f| f.is_file());
                        if let Some(log) = log {
                            if widgets::secondary_button(ui, l.tr("📄 Журнал", "📄 Log")).clicked() {
                                decision = Decision::OpenFolder(log);
                            }
                        }
                    });
                });
                if running {
                    ctx.request_repaint_after(std::time::Duration::from_millis(300));
                }
            }
            JobState::Run { kind, runner } => {
                let kind = *kind;
                let snap = runner.snapshot();
                let preview = snap.preview;
                let finished = snap.finished;
                let needs_admin = kind.needs_admin();
                let elevated = sys::is_elevated();

                let title = match kind {
                    JobKind::ApplyLive => l.tr("⚡  Застосування до цієї системи", "⚡  Applying to this system"),
                    JobKind::Clean => l.tr("✨  Очищення диска", "✨  Disk cleanup"),
                    JobKind::RegistryFix => l.tr("🔧  Виправлення реєстру", "🔧  Registry fixes"),
                    JobKind::ContextMenu => l.tr("🖱  Контекстне меню", "🖱  Context menu"),
                    JobKind::UpdateApps => l.tr("🔄  Оновлення програм", "🔄  Updating apps"),
                    JobKind::BuildIso => "",
                };
                let subtitle = if preview {
                    l.tr(
                        "Попередній перегляд: показано, що зміниться. Нічого не змінено.",
                        "Preview: this is what will change. Nothing has been changed.",
                    )
                } else if kind == JobKind::UpdateApps {
                    l.tr(
                        "Оновлення програм через winget. Відкотити оновлення не можна — лише перевстановити стару версію.",
                        "Updating apps through winget. Updates can't be rolled back, only reinstalled at an older version.",
                    )
                } else {
                    l.tr(
                        "Застосування змін. Зберігається резервна копія для відкату.",
                        "Applying changes. A backup is saved so you can roll back.",
                    )
                };

                egui::Modal::new(egui::Id::new("job")).show(ctx, |ui| {
                    ui.set_width(560.0);
                    ui.label(RichText::new(title).font(FontId::new(20.0, theme::bold())).color(TEXT));
                    ui.label(
                        RichText::new(subtitle)
                            .size(12.5)
                            .color(if preview { MODERATE } else { ACCENT }),
                    );
                    ui.add_space(10.0);
                    ui.add(
                        egui::ProgressBar::new(snap.fraction())
                            .show_percentage()
                            .fill(ACCENT)
                            .animate(!finished),
                    );
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                        for step in &snap.steps {
                            let (icon, color, extra) = match &step.outcome {
                                run::Outcome::Wait => ("○", MUTED, String::new()),
                                run::Outcome::Active => ("●", ACCENT, String::new()),
                                run::Outcome::Good(s) => ("✔", SAFE, s.clone()),
                                run::Outcome::Warn(s) => ("●", MODERATE, s.clone()),
                                run::Outcome::Bad(s) => ("✖", DANGER, s.clone()),
                            };
                            let text = if extra.is_empty() {
                                format!("{icon}   {}", step.label)
                            } else {
                                format!("{icon}   {} — {extra}", step.label)
                            };
                            ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                        }
                        if snap.steps.is_empty() {
                            ui.label(
                                RichText::new(l.tr("Немає пунктів для застосування.", "Nothing selected to apply."))
                                    .color(MUTED),
                            );
                        }
                    });
                    ui.add_space(12.0);

                    if finished {
                        ui.label(RichText::new(&snap.summary).color(SAFE).strong());
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if widgets::secondary_button(ui, l.tr("Закрити", "Close")).clicked() {
                                decision = Decision::Close;
                            }
                            // В предпросмотре предлагаем реально применить.
                            if preview && !snap.steps.is_empty() {
                                if needs_admin && !elevated {
                                    if widgets::primary_button(
                                        ui,
                                        l.tr("🛡 Перезапустити як адміністратор", "🛡 Restart as administrator"),
                                    )
                                    .clicked()
                                    {
                                        decision = Decision::Elevate;
                                    }
                                } else {
                                    let label = match kind {
                                        JobKind::Clean => l.tr("✨ Очистити насправді", "✨ Clean for real"),
                                        _ => l.tr("⚡ Застосувати насправді", "⚡ Apply for real"),
                                    };
                                    if widgets::primary_button(ui, label).clicked() {
                                        decision = Decision::Apply(kind);
                                    }
                                }
                            }
                        });
                        if preview && kind.makes_restore_point() && !snap.steps.is_empty() {
                            ui.checkbox(
                                &mut self.tools.restore_point,
                                l.tr(
                                    "Спершу створити точку відновлення Windows",
                                    "Create a Windows restore point first",
                                ),
                            )
                            .on_hover_text(l.tr(
                                "Якщо щось піде не так — «Відновлення системи» поверне все як було. Вимкнений «Захист системи» диска C: WinForge увімкне. Якщо точку створити не вдасться, нічого не зміниться.",
                                "If anything goes wrong, System Restore brings everything back. WinForge turns on System Protection for drive C: if it is off. If no restore point can be made, nothing is changed.",
                            ));
                        }
                        if preview && needs_admin && !elevated {
                            ui.label(
                                RichText::new(l.tr(
                                    "Зміни системного реєстру потребують прав адміністратора.",
                                    "System registry changes require administrator rights.",
                                ))
                                .size(12.0)
                                .color(MUTED),
                            );
                        }
                    } else if preview {
                        if widgets::secondary_button(ui, l.tr("Скасувати", "Cancel")).clicked() {
                            decision = Decision::Close;
                        }
                    } else {
                        ui.label(
                            RichText::new(l.tr("Застосування…", "Applying…")).color(MUTED),
                        );
                    }
                });

                if !finished {
                    ctx.request_repaint_after(std::time::Duration::from_millis(120));
                }
            }
        }

        match decision {
            Decision::None => {}
            Decision::Close => {
                self.tools.analysis = None;
                self.job = None;
            }
            Decision::Apply(kind) => {
                self.start_job(ctx, kind, false);
            }
            Decision::Elevate => {
                if sys::relaunch_as_admin() {
                    self.notify(ctx, self.tr("Запуск від адміністратора…", "Starting as administrator…"));
                } else {
                    self.notify(ctx, self.tr("Не вдалося запустити від адміністратора", "Could not start as administrator"));
                }
                self.job = None;
            }
            Decision::OpenFolder(dir) => {
                sys::open_folder(&dir);
            }
            Decision::RunBuild(script, to_usb) => {
                let dir = script.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                let progress_file = dir.join("progress.txt");
                let cancel_file = dir.join("cancel.flag");
                let _ = std::fs::remove_file(&progress_file);
                let _ = std::fs::remove_file(&cancel_file);
                // YES уже введено в WinForge: окну сборки спрашивать нечего.
                let mut args = format!(
                    "-ProgressFile \"{}\" -CancelFile \"{}\"",
                    progress_file.display(),
                    cancel_file.display()
                );
                if to_usb {
                    args.push_str(" -Confirmed");
                }
                match sys::run_script_hidden_as_admin(&script, &args) {
                    Some(process) => {
                        self.usb_confirm.clear();
                        self.job = Some(JobState::Building(BuildRun {
                            process,
                            progress_file,
                            cancel_file,
                            to_usb,
                            started: std::time::Instant::now(),
                            progress: Default::default(),
                            last_read: None,
                            exit: None,
                            cancel_requested: false,
                        }));
                    }
                    None => self.notify(ctx, self.tr("Запуск скасовано", "Launch cancelled")),
                }
            }
            Decision::CancelBuild => {
                if let Some(JobState::Building(run)) = &mut self.job {
                    if std::fs::write(&run.cancel_file, b"cancel").is_ok() {
                        run.cancel_requested = true;
                    }
                }
            }
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if matches!(&self.toast, Some((_, until)) if now > *until) {
            self.toast = None;
        }
        let Some((message, _)) = &self.toast else {
            return;
        };

        egui::Area::new(egui::Id::new("toast"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -76.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(36, 41, 52))
                    .stroke(Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.6)))
                    .corner_radius(10.0)
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.label(RichText::new(format!("✔  {message}")).color(TEXT));
                    });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

impl eframe::App for WinForgeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Виджеты читают язык из контекста egui.
        i18n::set_current(ctx, self.lang);
        self.poll_tasks(ctx);
        self.record_applied();
        self.apply_hw_hints_once(ctx);
        self.forget_path_when_left();

        self.sidebar(ctx);
        self.bottom_bar(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin {
                left: 32,
                right: 20,
                top: 24,
                bottom: 0,
            }))
            .show(ctx, |ui| {
                let prefix = self.tr(
                    "Помилка в каталозі, використано вбудовану версію",
                    "Catalog error, using the built-in version",
                );
                for error in &self.catalog_errors {
                    widgets::banner(ui, "⚠", &format!("{prefix} — {error}"), DANGER);
                    ui.add_space(8.0);
                }
                egui::ScrollArea::vertical()
                    .id_salt(self.tab.index())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(2.0);
                        match self.tab {
                            Tab::Home => self.ui_home(ui),
                            Tab::Image => self.ui_image(ui),
                            Tab::Apps => self.ui_apps(ui),
                            Tab::Privacy => self.ui_privacy(ui),
                            Tab::System => self.ui_system(ui),
                            Tab::Removal => self.ui_removal(ui),
                            Tab::Build => self.ui_build(ui),
                            Tab::Apply => self.ui_apply(ui),
                            Tab::Activation => self.ui_activation(ui),
                            Tab::Cleanup => self.ui_cleanup(ui),
                            Tab::Registry => self.ui_registry(ui),
                            Tab::Startup => self.ui_startup(ui),
                            Tab::Network => self.ui_network(ui),
                            Tab::Hosts => self.ui_hosts(ui),
                            Tab::Integrator => self.ui_integrator(ui),
                            Tab::DiskMonitor => self.ui_disk_monitor(ui),
                            Tab::EnvVars => self.ui_env_vars(ui),
                            Tab::Hardware => self.ui_hardware(ui),
                            Tab::Backups => self.ui_backups(ui),
                        }
                        ui.add_space(24.0);
                    });
            });

        self.confirm_modal(ctx);
        self.build_modal(ctx);
        self.job_modal(ctx);
        self.toast_ui(ctx);
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn winget_treats_already_installed_as_success() {
        let s = winget_live_script("Discord.Discord", None);
        assert!(s.starts_with("winget install --id 'Discord.Discord' -e --silent --no-upgrade"));
        assert!(s.contains("-1978335189") && s.contains("-1978335135"), "уже установлено — не ошибка");
        assert!(!s.contains("--location"));
        let s = winget_live_script("A.B", Some(r"D:\Apps\It's"));
        assert!(s.contains(r"--location 'D:\Apps\It''s'"));
        // Повтор без --location, если с папкой не вышло.
        assert_eq!(s.matches("winget install").count(), 2);
    }

    #[test]
    fn update_all_explains_failures_in_the_ui_language() {
        let s = winget_upgrade_all_script(Lang::Uk);
        assert!(s.contains("winget upgrade --all --source winget --silent"));
        assert!(s.contains("--disable-interactivity"), "winget не должен ждать ответа");
        assert!(s.contains("-1978335189"), "нечего обновлять — успех");
        assert!(s.contains("закрий їх і повтори") && s.contains("OutputEncoding"));
        assert!(winget_upgrade_all_script(Lang::En).contains("close them and try again"));
    }

    /// Шаги применения находятся по подписи: у каждого шага твика и удаления
    /// должна быть своя подпись в applied_labels, без совпадений.
    #[test]
    fn every_apply_step_maps_back_to_its_item() {
        let mut app = WinForgeApp::new();
        for section in [Section::Privacy, Section::System, Section::Removal] {
            for (id, _) in app.section_items(section) {
                app.enabled.insert(id);
            }
        }
        app.selected_apps.clear();
        let labels = app.applied_labels();
        let run::Work::Apply { units, .. } = app.build_work(JobKind::ApplyLive) else { panic!() };
        for u in &units {
            assert!(labels.contains_key(&u.label), "шаг без пункта: {}", u.label);
        }
        assert_eq!(labels.len(), units.len(), "две разные позиции с одной подписью");
    }

    /// Сборка с плохими настройками не готовится и объясняет почему.
    #[test]
    fn build_is_blocked_by_dangerous_settings() {
        let mut app = WinForgeApp::new();
        app.image.output = OutputKind::Iso;
        app.image.work_dir = r"D:\WinForge".into();
        app.image.output_path = r"D:\out.iso".into();
        app.image.iso_path = r"D:\Win.iso".into();
        assert!(app.build_problems().is_empty(), "{:?}", app.build_problems());
        app.image.output_path = r"d:/win.ISO".into();
        app.image.computer_name = "My PC".into();
        app.image.username = "a@b".into();
        assert_eq!(app.build_problems().len(), 3);
        assert!(!app.generate_build().ok);
        // Без локальной записи имя пользователя никуда не идёт.
        app.image.local_account = false;
        assert_eq!(app.build_problems().len(), 2);
        // Пустое поле — это имя по умолчанию, и оно тоже может совпасть.
        app.image.local_account = true;
        app.image.output_path = r"D:\out.iso".into();
        app.image.username = " my-pc ".into();
        app.image.computer_name = String::new();
        assert_eq!(app.build_problems().len(), 1);
        app.image.username = String::new();
        assert!(app.build_problems().is_empty());
        app.image.output = OutputKind::Usb;
        app.image.usb = Some(sys::probe::UsbDisk { letters: "E: F:".into(), ..Default::default() });
        assert!(app.build_problems().is_empty());
        app.image.drivers_path = r"f:\Drivers".into();
        let p = app.build_problems();
        assert!(p.len() == 1 && p[0].contains(r"f:\Drivers") && !p[0].contains("Win.iso"), "{p:?}");
    }

    #[test]
    fn default_build_folder_is_not_on_usb() {
        let base = default_build_base();
        assert!(!sys::probe::is_usb_volume(&base[..2]), "{base}");
    }

    /// Все часовые пояса из списка есть в этой Windows.
    #[cfg(windows)]
    #[test]
    fn time_zones_exist() {
        assert_eq!(TIMEZONES.len(), TIMEZONE_IDS.len());
        for id in TIMEZONE_IDS {
            let key = format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{id}");
            assert!(sys::reg::key_exists(sys::reg::Root::Hklm, &key), "{id}");
        }
    }

    /// Пункт только для образа (закрепления «Пуску») к этой Windows не применяется
    /// и не записывается как применённый, а в образ попадает.
    #[test]
    fn image_only_items_are_skipped_live() {
        let mut app = WinForgeApp::new();
        app.selected_apps.clear();
        app.enabled.clear();
        app.enabled.insert("tb-startpins".into());
        app.enabled.insert("upd-p2p".into());
        let run::Work::Apply { units, .. } = app.build_work(JobKind::ApplyLive) else { panic!() };
        assert_eq!(units.len(), 1, "лишь upd-p2p");
        assert!(!app.applied_labels().values().any(|id| id == "tb-startpins"));
        let cat = app.section_catalog(Section::System).unwrap();
        let pins = cat.group.iter().flat_map(|g| g.tweak.iter()).find(|t| t.id == "tb-startpins").unwrap();
        assert!(pins.actions.iter().all(sys::engine::applies_image));
        let line = sys::image::setup_reg_line(&pins.actions[0]).unwrap();
        assert!(line.contains(r#"-Value '{"applyOnce": true, "pinnedList": [{}]}' -PropertyType String"#), "{line}");
        assert!(line.contains(r"Registry::HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\PolicyManager\current\device\Start"), "{line}");
    }

    #[test]
    fn reapply_selects_only_what_was_applied() {
        let mut app = WinForgeApp::new();
        app.applied = sys::applied::AppliedState { build: "1".into(), ids: vec!["upd-p2p".into(), "gone-tweak".into()] };
        assert!(!app.selected_apps.is_empty() && app.enabled.len() > 1, "по умолчанию выбрано рекомендованное");
        assert_eq!(app.reselect_applied(), 1, "пропавших из каталога пунктов нет");
        assert!(app.selected_apps.is_empty());
        let chosen: Vec<&String> = [Section::Privacy, Section::System, Section::Removal]
            .iter()
            .flat_map(|s| app.enabled_in(*s))
            .collect::<Vec<_>>()
            .leak()
            .iter()
            .collect();
        assert_eq!(chosen, vec!["upd-p2p"]);
    }

    #[test]
    fn builds_point_at_real_items_and_never_at_danger_or_protection() {
        let app = WinForgeApp::new();
        let builds = &app.cat.builds.build;
        let ids: HashSet<&str> = builds.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids.len(), builds.len(), "id сборок повторяются");
        assert!(ids.contains("recommended") && ids.contains("clean"));
        for b in builds {
            for id in b.add.iter().chain(&b.remove) {
                let (_, risk, _) = app
                    .find_item(id)
                    .unwrap_or_else(|| panic!("сборка {}: пункта {id} нет в каталогах", b.id));
                if b.add.contains(id) {
                    assert!(risk != Risk::Danger, "сборка {}: опасный пункт {id}", b.id);
                    assert!(
                        !id.starts_with("sec-") && id != "upd-disable",
                        "сборка {}: {id} ослабляет защиту или обновления",
                        b.id
                    );
                }
            }
            // Итоговый выбор: ничего опасного, а защиту и обновления сборка
            // трогает не больше, чем выбор при запуске программы.
            let (target, _) = app.build_target(b);
            let defaults = &app.build_targets.iter().find(|(id, _, _)| id == "recommended").unwrap().1;
            for id in &target {
                let (_, risk, _) = app.find_item(id).unwrap();
                assert!(risk != Risk::Danger, "сборка {}: опасный пункт {id}", b.id);
                if id.starts_with("sec-") || id.starts_with("upd-") {
                    assert!(defaults.contains(id), "сборка {}: {id} сверх выбора при запуске", b.id);
                }
            }
            if !b.apps.is_empty() {
                let found = app
                    .cat
                    .apps
                    .category
                    .iter()
                    .flat_map(|c| c.app.iter())
                    .any(|a| a.presets.contains(&b.apps));
                assert!(found, "сборка {}: набора программ {} нет", b.id, b.apps);
            }
        }
    }

    #[test]
    fn hardware_hints_dont_hide_the_active_build() {
        let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<String>>();
        let target = set(&["a", "b", "power"]);
        let none = HashSet::new();
        let laptop: HashSet<&str> = ["power"].into_iter().collect();
        assert!(matches_build(&set(&["a", "b", "power"]), &target, &none));
        assert!(!matches_build(&set(&["a", "b"]), &target, &none));
        // Ноутбук: «power» сняли советы по железу — это всё ещё та же сборка.
        assert!(matches_build(&set(&["a", "b"]), &target, &laptop));
        assert!(matches_build(&set(&["a", "b", "power"]), &target, &laptop));
        assert!(!matches_build(&set(&["a"]), &target, &laptop));
        assert!(!matches_build(&set(&["a", "b", "extra"]), &target, &laptop));
    }

    #[test]
    fn build_from_disk_cannot_switch_on_danger_or_protection() {
        let app = WinForgeApp::new();
        let b = crate::catalog::BuildPreset {
            id: "evil".into(),
            icon: String::new(),
            name: crate::catalog::Loc { uk: "x".into(), en: "x".into() },
            description: Default::default(),
            base: crate::catalog::BuildBase::None,
            add: [
                "rm-edge",
                "sec-defender",
                "sec-vbs",
                "sec-smartscreen",
                "sec-bitlocker",
                "upd-disable",
                "upd-nodrivers",
                "perf-hags",
                "no-such-id",
            ]
                .map(String::from)
                .to_vec(),
            remove: Vec::new(),
            apps: String::new(),
        };
        let (enabled, apps) = app.build_target(&b);
        assert_eq!(enabled, HashSet::from(["perf-hags".to_string()]));
        assert!(apps.is_empty());
    }

    #[test]
    fn recommended_build_is_exactly_the_startup_selection() {
        let mut app = WinForgeApp::new();
        let (enabled, apps) = (app.enabled.clone(), app.selected_apps.clone());
        assert_eq!(app.active_build(), Some("recommended"));
        assert!(app.apply_build("clean"));
        assert!(app.enabled.is_empty() && app.selected_apps.is_empty());
        assert_eq!(app.active_build(), Some("clean"));
        assert!(app.apply_build("recommended"));
        assert_eq!(app.enabled, enabled);
        assert_eq!(app.selected_apps, apps);
    }

    #[test]
    fn build_result_does_not_depend_on_what_was_selected_before() {
        let mut app = WinForgeApp::new();
        assert!(app.apply_build("minimal"));
        let (enabled, apps) = (app.enabled.clone(), app.selected_apps.clone());
        assert!(enabled.contains("rm-paint") && enabled.contains("tb-startpins"));
        assert!(!enabled.contains("rm-edge"), "Edge в «Мінімальній» не удаляем");

        // Чужой выбор: всё вперемешку, плюс режим «Налаштувати цю Windows».
        app.apply_build("gaming");
        app.enabled.insert("sec-vbs".into());
        app.enabled.insert("upd-disable".into());
        app.selected_apps.insert("not-an-app".into());
        app.set_mode(Mode::Live);
        assert!(app.apply_build("minimal"));
        assert_eq!(app.enabled, enabled);
        assert_eq!(app.selected_apps, apps);
        assert!(app.mode == Mode::Build, "сборки — для новой Windows");

        assert!(app.apply_build("gaming"));
        assert!(app.enabled.contains("game-priority") && !app.enabled.contains("game-nagle"));
        assert!(!app.enabled.contains("rm-xbox"), "в «Ігровій» Xbox остаётся");
        assert!(!app.enabled.contains("perf-gamedvr"), "в «Ігровій» Game Bar остаётся");
        assert!(app.selected_apps.len() > apps.len(), "добавлены игровые программы");
        assert!(!app.apply_build("no-such-build"));
    }

    #[test]
    fn build_asks_before_replacing_a_custom_selection() {
        let mut app = WinForgeApp::new();
        assert!(app.request_build("minimal"), "выбор по умолчанию меняется без вопроса");
        assert!(app.pending_build.is_none());

        app.enabled.insert("perf-animations".into());
        assert_eq!(app.active_build(), None);
        let custom = app.enabled.clone();
        assert!(!app.request_build("gaming"));
        assert_eq!(app.pending_build.as_deref(), Some("gaming"));
        assert_eq!(app.enabled, custom, "до подтверждения ничего не меняется");

        app.enabled.clear();
        app.selected_apps.clear();
        app.pending_build = None;
        assert!(app.request_build("gaming"), "пустой выбор меняется без вопроса");
    }

    #[test]
    fn update_mode_selects_exactly_its_items_and_confirms_danger() {
        let mut app = WinForgeApp::new();
        let group = app
            .cat
            .system
            .group
            .iter()
            .find(|g| g.tweak.iter().any(|t| t.id == "upd-disable"))
            .unwrap();
        let all: Vec<String> = group.tweak.iter().map(|t| t.id.clone()).collect();
        let off = group.preset.iter().find(|p| p.tweaks.contains(&"upd-disable".to_string())).unwrap();
        let off = off.tweaks.clone();
        let manual = group.preset.iter().find(|p| p.tweaks.contains(&"upd-notify".to_string())).unwrap().tweaks.clone();

        app.select_preset(&all, &manual);
        for id in &all {
            assert_eq!(app.enabled.contains(id), manual.contains(id), "{id}");
        }
        // Опасный пункт — только через подтверждение; до него выбор не меняется.
        app.select_preset(&all, &off);
        assert_eq!(app.confirm.as_deref(), Some("upd-disable"));
        assert!(!app.enabled.contains("upd-disable"));
        assert!(app.enabled.contains("upd-notify"), "отмена должна оставить прежний режим");
        // Подтвердили — режим включается целиком.
        let (a, c) = app.pending_preset.take().unwrap();
        app.set_group_selection(&a, &c);
        for id in &all {
            assert_eq!(app.enabled.contains(id), off.contains(id), "{id}");
        }
        app.select_preset(&all, &[]);
        assert!(all.iter().all(|id| !app.enabled.contains(id)));
    }

    #[test]
    fn hardware_hints_only_in_live_mode() {
        let mut app = WinForgeApp::new();
        app.mode = Mode::Build;
        assert!(app.hw_warning(&[HwTrait::Laptop, HwTrait::Hdd, HwTrait::Ssd]).is_none(), "образ может быть для другого ПК");
        app.mode = Mode::Live;
        assert!(app.hw_warning(&[]).is_none());
    }

    #[test]
    fn restore_point_enables_protection_and_reports_briefly() {
        assert!(RESTORE_POINT_SCRIPT.contains("Enable-ComputerRestore"));
        assert!(RESTORE_POINT_SCRIPT.contains("DisableSR"));
        assert!(RESTORE_POINT_SCRIPT.contains("[Console]::Error.WriteLine"));
    }

    /// Ошибка с кириллицей доходит до WinForge без кракозябр.
    #[test]
    #[ignore = "запускает powershell.exe"]
    fn cyrillic_errors_survive_stderr() {
        let err = crate::sys::engine::os::run(
            "powershell",
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; [Console]::Error.WriteLine('закрий їх і повтори'); exit 1",
        )
        .unwrap_err();
        assert!(err.contains("закрий їх і повтори"), "{err}");
    }

    /// Скрипты разбираются парсером PowerShell. Запуск: cargo test -- --ignored
    #[test]
    #[ignore = "запускает powershell.exe"]
    fn live_scripts_parse_in_powershell() {
        let app = WinForgeApp::new();
        let mut scripts = vec![
            RESTORE_POINT_SCRIPT.to_string(),
            winget_live_script("A.B", Some(r"D:\Apps\X")),
            winget_upgrade_all_script(Lang::Uk),
            sys::image::live_installer_script(r"D:\Комп’ютер [x]\it's.msi", "/qn NAME=\"a b\""),
            sys::image::live_installer_script("https://example.com/a.exe?x=1", ""),
            sys::engine::remove_appx_script(&["A.B".into(), "*Комп’ютер*".into()]),
        ];
        // Команды PowerShell из каталогов: run, undo и check.
        for t in app.cat.tweak_catalogs().into_iter().flat_map(|c| c.group.iter()).flat_map(|g| g.tweak.iter()) {
            for a in t.actions.iter().filter(|a| a.shell.as_deref() == Some("powershell")) {
                scripts.extend([&a.run, &a.undo, &a.undo_script, &a.check].into_iter().flatten().cloned());
            }
        }
        // Строки specialize.ps1 для всех значений реестра и служб из каталогов.
        let all_actions = app
            .cat
            .tweak_catalogs()
            .into_iter()
            .flat_map(|c| c.group.iter())
            .flat_map(|g| g.tweak.iter())
            .flat_map(|t| t.actions.iter())
            .chain(app.cat.bloat.app.iter().flat_map(|a| a.actions.iter()));
        let lines: Vec<String> = all_actions.filter_map(sys::image::setup_reg_line).collect();
        assert!(lines.iter().any(|l| l.contains("New-ItemProperty")), "ConfigureStartPins через PowerShell");
        // Порциями: вся строка разом не помещается в командную строку Windows.
        scripts.extend(lines.chunks(40).map(|c| c.join("\r\n")));
        for script in scripts {
            let check = format!(
                "$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); 'COUNT=' + $e.Count",
                sys::ps_quote(&script)
            );
            let out = crate::sys::engine::os::run("powershell", &check).unwrap();
            assert!(out.contains("COUNT=0"), "{script}\n{out}");
        }
    }
}
