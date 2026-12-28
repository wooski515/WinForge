//! Фоновое выполнение задач (применение твиков, очистка) в отдельном потоке
//! с живым прогрессом. Два режима: предпросмотр (только чтение состояния) и
//! реальное применение (с журналом отката).

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::catalog::Action;
use crate::i18n::Lang;
use crate::sys::{self, clean, engine};

/// Итог одного шага (задаёт цвет и текст в интерфейсе).
#[derive(Clone)]
pub enum Outcome {
    /// Ещё не выполнен.
    Wait,
    /// Выполняется сейчас.
    Active,
    /// Успех / «уже применено» (зелёный).
    Good(String),
    /// Нейтрально: «будет изменено» / «пропущено» (жёлтый).
    Warn(String),
    /// Ошибка (красный).
    Bad(String),
}

#[derive(Clone)]
pub struct Step {
    pub label: String,
    pub outcome: Outcome,
}

#[derive(Clone)]
pub struct Progress {
    pub preview: bool,
    pub steps: Vec<Step>,
    pub finished: bool,
    pub summary: String,
}

impl Progress {
    fn new(preview: bool, labels: Vec<String>) -> Self {
        Self {
            preview,
            steps: labels
                .into_iter()
                .map(|label| Step {
                    label,
                    outcome: Outcome::Wait,
                })
                .collect(),
            finished: false,
            summary: String::new(),
        }
    }

    pub fn done_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| !matches!(s.outcome, Outcome::Wait | Outcome::Active))
            .count()
    }

    pub fn fraction(&self) -> f32 {
        let total = self.steps.len().max(1);
        self.done_count() as f32 / total as f32
    }
}

/// Единица работы для твиков: подпись + её действия.
pub struct Unit {
    pub label: String,
    pub actions: Vec<Action>,
}

/// Единица работы для очистки.
pub struct CleanUnit {
    pub label: String,
    pub paths: Vec<String>,
    pub recycle: bool,
    pub stop_services: Vec<String>,
}

pub enum Work {
    /// `guard`: первый шаг — проверка безопасности (точка восстановления). Если он
    /// не удался, остальное не применяется.
    Apply { label: String, units: Vec<Unit>, guard: bool },
    Clean { units: Vec<CleanUnit> },
}

pub struct Runner {
    progress: Arc<Mutex<Progress>>,
    _handle: JoinHandle<()>,
}

impl Runner {
    pub fn start(preview: bool, work: Work, lang: Lang) -> Self {
        let labels: Vec<String> = match &work {
            Work::Apply { units, .. } => units.iter().map(|u| u.label.clone()).collect(),
            Work::Clean { units } => units.iter().map(|u| u.label.clone()).collect(),
        };
        let progress = Arc::new(Mutex::new(Progress::new(preview, labels)));
        let shared = progress.clone();
        let handle = std::thread::spawn(move || run_work(shared, preview, work, lang));
        Self {
            progress,
            _handle: handle,
        }
    }

    pub fn snapshot(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }

}

fn set(progress: &Arc<Mutex<Progress>>, i: usize, outcome: Outcome) {
    if let Ok(mut p) = progress.lock() {
        if let Some(step) = p.steps.get_mut(i) {
            step.outcome = outcome;
        }
    }
}

/// Помечает шаги начиная с `from` как не выполненные.
fn skip_from(progress: &Arc<Mutex<Progress>>, from: usize, total: usize, l: Lang) {
    for j in from..total {
        set(progress, j, Outcome::Warn(l.tr("не застосовано", "not applied").into()));
    }
}

fn finish(progress: &Arc<Mutex<Progress>>, summary: String) {
    if let Ok(mut p) = progress.lock() {
        p.finished = true;
        p.summary = summary;
    }
}

fn run_work(progress: Arc<Mutex<Progress>>, preview: bool, work: Work, l: Lang) {
    match work {
        Work::Apply { label, units, guard } => run_apply(&progress, preview, label, units, guard, l),
        Work::Clean { units } => run_clean(&progress, preview, units, l),
    }
}

fn run_apply(progress: &Arc<Mutex<Progress>>, preview: bool, label: String, units: Vec<Unit>, guard: bool, l: Lang) {
    let mut journal = sys::Journal::new(label);
    let mut changed = 0usize;
    let mut failed = 0usize;

    // Нет места для журнала — нет и отката: лучше ничего не менять.
    let undoable = |a: &Action| a.run.is_none() || a.undo.is_some();
    if !preview && units.iter().flat_map(|u| &u.actions).any(undoable) {
        if let Err(e) = sys::check_backup_dir() {
            skip_from(progress, 0, units.len(), l);
            finish(progress, match l {
                Lang::Uk => format!("Нічого не змінено: не вдалося записати журнал відкату в {} ({e})", sys::backup_dir().display()),
                Lang::En => format!("Nothing was changed: could not write the undo journal to {} ({e})", sys::backup_dir().display()),
            });
            return;
        }
    }
    let mut saved: Option<std::path::PathBuf> = None;

    for (i, unit) in units.iter().enumerate() {
        set(progress, i, Outcome::Active);
        if preview {
            // Только чтение: сколько действий уже применено.
            let mut applied = 0;
            let mut pending = 0;
            let mut unknown = 0;
            let mut na = 0;
            for a in unit.actions.iter().filter(|a| engine::applies_live(a)) {
                match engine::status(a) {
                    engine::Status::Applied => applied += 1,
                    engine::Status::Pending => pending += 1,
                    engine::Status::Unknown => unknown += 1,
                    engine::Status::NotApplicable => na += 1,
                }
            }
            let total = applied + pending + unknown + na;
            if total > 0 && na == total {
                set(progress, i, Outcome::Good(l.tr("не застосовно на цій системі", "not applicable on this system").into()));
            } else if pending == 0 && unknown == 0 && total > 0 {
                set(progress, i, Outcome::Good(match l {
                    Lang::Uk => format!("вже застосовано ({applied}/{total})"),
                    Lang::En => format!("already applied ({applied}/{total})"),
                }));
            } else if pending > 0 {
                changed += 1;
                set(progress, i, Outcome::Warn(match l {
                    Lang::Uk => format!("буде змінено ({pending} з {total})"),
                    Lang::En => format!("will change ({pending} of {total})"),
                }));
            } else {
                set(progress, i, Outcome::Warn(l.tr("перевірка під час застосування", "checked while applying").into()));
            }
        } else {
            // Реальное применение.
            let mut errors = Vec::new();
            // Пакеты Appx пункта удаляются одним запуском PowerShell.
            let packages: Vec<String> = unit
                .actions
                .iter()
                .filter(|a| engine::applies_live(a))
                .filter_map(|a| a.appx.clone())
                .collect();
            if let Err(e) = engine::remove_appx(&packages) {
                errors.push(e);
            }
            for a in &unit.actions {
                if !engine::applies_live(a) || a.appx.is_some() {
                    continue;
                }
                let before = journal.undos.len();
                if let Err(e) = engine::apply(a, &mut journal.undos) {
                    errors.push(e);
                }
                // Журнал пишется сразу: если WinForge закроют или ПК выключится
                // посреди работы, уже сделанное останется обратимым.
                if journal.undos.len() > before {
                    match journal.save() {
                        Ok(path) => saved = Some(path),
                        Err(e) => {
                            errors.push(match l {
                                Lang::Uk => format!("журнал відкату не записано: {e}"),
                                Lang::En => format!("the undo journal was not saved: {e}"),
                            });
                            set(progress, i, Outcome::Bad(errors.join("; ")));
                            skip_from(progress, i + 1, units.len(), l);
                            sys::probe::broadcast_settings();
                            finish(progress, l.tr(
                                "Зупинено: журнал відкату не записується. Останню зміну доведеться повернути вручну, решту — на вкладці «Відкат змін».",
                                "Stopped: the undo journal cannot be written. The last change has to be reverted by hand, the rest on the Undo changes tab.",
                            ).into());
                            return;
                        }
                    }
                }
            }
            if errors.is_empty() {
                changed += 1;
                set(progress, i, Outcome::Good(l.tr("готово", "done").into()));
            } else {
                failed += 1;
                set(progress, i, Outcome::Bad(errors.join("; ")));
                if guard && i == 0 {
                    // Без точки восстановления систему не трогаем.
                    skip_from(progress, 1, units.len(), l);
                    finish(
                        progress,
                        l.tr(
                            "Точку відновлення не створено, тому нічого не змінено. Увімкни «Захист системи» для диска C: або зніми галочку точки відновлення.",
                            "No restore point was created, so nothing was changed. Turn on System Protection for drive C: or untick the restore point option.",
                        )
                        .into(),
                    );
                    return;
                }
            }
        }
    }

    if preview {
        finish(
            progress,
            match l {
                Lang::Uk => format!("Буде змінено пунктів: {changed} з {}", units.len()),
                Lang::En => format!("Items that will change: {changed} of {}", units.len()),
            },
        );
    } else {
        let mut summary = match saved {
            Some(path) => match l {
                Lang::Uk => format!("Застосовано: {changed}, помилок: {failed}. Журнал відкату: {}", path.display()),
                Lang::En => format!("Applied: {changed}, errors: {failed}. Undo journal: {}", path.display()),
            },
            None => match l {
                Lang::Uk => format!("Застосовано: {changed}, помилок: {failed}"),
                Lang::En => format!("Applied: {changed}, errors: {failed}"),
            },
        };
        summary.push_str(l.tr(
            "\nЧастина змін з'явиться після перезапуску Провідника або перезавантаження.",
            "\nSome changes appear after restarting Explorer or the PC.",
        ));
        crate::sys::probe::broadcast_settings();
        finish(progress, summary);
    }
}

fn run_clean(progress: &Arc<Mutex<Progress>>, preview: bool, units: Vec<CleanUnit>, l: Lang) {
    let mut total_bytes = 0u64;
    for (i, unit) in units.iter().enumerate() {
        set(progress, i, Outcome::Active);
        if preview {
            let bytes = clean::measure(&unit.paths);
            total_bytes += bytes;
            set(progress, i, Outcome::Warn(format!("{} {}", l.tr("знайдено", "found"), fmt_bytes(bytes, l))));
        } else {
            let freed = clean::clean(&unit.paths, unit.recycle, &unit.stop_services);
            total_bytes += freed;
            set(progress, i, Outcome::Good(format!("{} {}", l.tr("звільнено", "freed"), fmt_bytes(freed, l))));
        }
    }
    let verb = if preview { l.tr("Можна звільнити", "Can be freed") } else { l.tr("Звільнено", "Freed") };
    finish(progress, format!("{verb}: {}", fmt_bytes(total_bytes, l)));
}

/// Байты → человекочитаемый размер.
pub fn fmt_bytes(bytes: u64, l: Lang) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes >= GB {
        format!("{:.1} {}", bytes as f64 / GB as f64, l.tr("ГБ", "GB"))
    } else if bytes >= MB {
        format!("{:.0} {}", bytes as f64 / MB as f64, l.tr("МБ", "MB"))
    } else if bytes >= KB {
        format!("{:.0} {}", bytes as f64 / KB as f64, l.tr("КБ", "KB"))
    } else {
        format!("{bytes} {}", l.tr("Б", "B"))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::sys::reg::{self, Root};

    fn reg_unit(key: &str, name: &str) -> Unit {
        Unit {
            label: name.into(),
            actions: vec![Action {
                reg: Some(format!(r"HKCU\{key}")),
                name: Some(name.into()),
                dword: Some(1),
                ..Default::default()
            }],
        }
    }

    fn apply(label: &str, units: Vec<Unit>) -> Progress {
        let p = Arc::new(Mutex::new(Progress::new(false, units.iter().map(|u| u.label.clone()).collect())));
        run_apply(&p, false, label.into(), units, false, Lang::En);
        let out = p.lock().unwrap().clone();
        out
    }

    /// Журнал уже на диске, когда следующий шаг только начинается, и откатывается целиком.
    #[test]
    #[ignore = "пишет во временный ключ HKCU и папку журналов"]
    fn journal_is_on_disk_after_every_change() {
        let label = format!("test-journal-{}", std::process::id());
        let key = format!(r"Software\WinForge-{label}");
        let find = |label: &str| sys::list_journals().into_iter().find(|(_, j)| j.label == label);
        // Второй шаг — команда, которая сама ищет журнал с записью первого шага.
        let probe = Unit {
            label: "probe".into(),
            actions: vec![Action {
                run: Some(format!(r#"findstr /m /c:"{label}" "{}\wf-*.toml" >nul"#, sys::backup_dir().display())),
                ..Default::default()
            }],
        };
        let p = apply(&label, vec![reg_unit(&key, "a"), probe, reg_unit(&key, "b")]);
        let (path, journal) = find(&label).expect("журнал записан");
        let (ok, errors) = sys::rollback(&journal, Lang::En, |_, _, _| {});
        let left = reg::key_exists(Root::Hkcu, &key);
        let _ = std::fs::remove_file(&path);
        for s in &p.steps {
            assert!(matches!(s.outcome, Outcome::Good(_)), "{}", s.label);
        }
        assert_eq!((ok, errors.len(), left), (3, 0, false), "{errors:?}");
    }

    /// Журнал писать некуда — система не меняется. Проверяет дочерний процесс с
    /// подставной LOCALAPPDATA: переменные среды общие для всех тестов.
    #[test]
    #[ignore = "запускает копию тестов"]
    fn nothing_changes_without_a_journal() {
        const VAR: &str = "WF_TEST_NO_JOURNAL";
        if let Ok(key) = std::env::var(VAR) {
            let p = apply("x", vec![reg_unit(&key, "a"), reg_unit(&key, "b")]);
            assert!(p.finished && p.summary.starts_with("Nothing was changed"), "{}", p.summary);
            assert!(p.steps.iter().all(|s| matches!(s.outcome, Outcome::Warn(_))));
            assert!(!reg::key_exists(Root::Hkcu, &key));
            return;
        }
        // Вместо папки — файл: создать в нём ничего нельзя.
        let file = std::env::temp_dir().join(format!("wf-nojournal-{}", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "run::tests::nothing_changes_without_a_journal"])
            .env(VAR, format!(r"Software\WinForge-nojournal-{}", std::process::id()))
            .env("LOCALAPPDATA", &file)
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&file);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }
}
