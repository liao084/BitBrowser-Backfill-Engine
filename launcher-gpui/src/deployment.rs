use crate::env_file::EnvFile;
use crate::platforms::{BACKFILL_PLATFORM_NAMES, MARKERS};
use chrono::{Datelike, Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Mode {
    Daily,
    Backfill,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::Daily, Self::Backfill];

    pub fn label(self) -> &'static str {
        match self {
            Self::Daily => "日常采集",
            Self::Backfill => "历史补采",
        }
    }

    pub fn max_card_id(self) -> u32 {
        match self {
            Self::Daily => 2_147_483_647,
            Self::Backfill => 999_999_999,
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Daily => "dailyfill",
            Self::Backfill => "backfill",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Period {
    Day,
    Week,
    Month,
    Last7,
    Last30,
}

impl Period {
    pub const ALL: [Self; 5] = [
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Last7,
        Self::Last30,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "日",
            Self::Week => "周",
            Self::Month => "月",
            Self::Last7 => "近7天",
            Self::Last30 => "近30天",
        }
    }

    pub fn complete_range(self) -> (NaiveDate, NaiveDate) {
        let today = Local::now().date_naive();
        match self {
            Self::Day => {
                let yesterday = today.pred_opt().unwrap();
                (yesterday, yesterday)
            }
            Self::Week | Self::Last7 => {
                let monday = today - Days::new(today.weekday().num_days_from_monday().into());
                (monday - Days::new(7), monday - Days::new(1))
            }
            Self::Month | Self::Last30 => {
                let end = today.with_day(1).unwrap().pred_opt().unwrap();
                (end.with_day(1).unwrap(), end)
            }
        }
    }

    pub fn range_text(self) -> String {
        let (start, end) = self.complete_range();
        if matches!(self, Self::Last7 | Self::Last30) {
            format!("{end} · 锚点")
        } else if start == end {
            start.to_string()
        } else {
            format!("{start} 至 {end}")
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Route {
    pub mode: Mode,
    pub directory: Directory,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Directory {
    Main,
    Weekly,
    Monthly,
}

impl Route {
    pub fn root(self, parent: &Path) -> PathBuf {
        let suffix = match self.directory {
            Directory::Main => "",
            Directory::Weekly => "_by_week",
            Directory::Monthly => "_by_month",
        };
        parent.join(format!("{}{suffix}", self.mode.folder()))
    }

    pub fn period(self, env: &EnvFile) -> Result<Period, String> {
        if let Some(mode) = env.get("RUN_MODE").filter(|m| !m.is_empty()) {
            if mode != self.mode.folder() {
                return Err(format!("RUN_MODE 与当前目录不匹配，请检查 {mode} 配置"));
            }
        } else {
            // 旧专用入口曾忽略模板默认的日维度。
            match self.directory {
                Directory::Weekly => return Ok(Period::Week),
                Directory::Monthly => return Ok(Period::Month),
                Directory::Main => {}
            }
        }
        let label = env
            .get("TIME_TYPE")
            .filter(|s| !s.is_empty())
            .unwrap_or("日");
        Period::ALL
            .into_iter()
            .find(|p| p.label() == label)
            .ok_or_else(|| "TIME_TYPE 应为日、周、月、近7天或近30天".into())
    }

    pub fn configure(self, period: Period, env: &mut EnvFile) {
        env.set("RUN_MODE", self.mode.folder());
        env.set("TIME_TYPE", period.label());
    }

    pub fn load(self, parent: &Path) -> Result<Deployment, String> {
        let base = self.mode.folder();
        let root = self.root(parent);
        let filename = format!("{base}_launcher_config.json");
        let local_path = root.join("_release").join(&filename);
        let base_path = parent.join(base).join("_release").join(filename);
        let (config, configured, path) = match read_config(&local_path) {
            Ok(config) => (config, true, local_path),
            Err(ReadConfigError::Missing) if self.directory != Directory::Main => (
                read_config(&base_path).map_err(|err| err.message(&base_path))?,
                false,
                base_path,
            ),
            Err(err) => return Err(err.message(&local_path)),
        };
        let engine = "collector.exe".to_owned();
        let directories = discover(&root)?;
        let mut names: BTreeSet<String> = directories.keys().cloned().collect();
        if configured {
            names.extend(
                config
                    .customers
                    .iter()
                    .filter_map(|value| value.get("name")?.as_str())
                    .map(str::to_owned),
            );
        }
        Ok(Deployment {
            route: self,
            root,
            path,
            engine,
            config,
            directories,
            names: names.into_iter().collect(),
        })
    }
}

#[derive(Deserialize)]
struct LauncherConfig {
    #[serde(default)]
    customers: Vec<Value>,
    #[serde(default)]
    platforms: Vec<Value>,
    #[serde(default)]
    defaults: Value,
}

enum ReadConfigError {
    Missing,
    Other(String),
}

impl ReadConfigError {
    fn message(self, path: &Path) -> String {
        match self {
            Self::Missing => format!("缺少配置文件 {}", path.display()),
            Self::Other(err) => format!("读取 {} 失败：{err}", path.display()),
        }
    }
}

fn read_config(path: &Path) -> Result<LauncherConfig, ReadConfigError> {
    let text = fs::read_to_string(path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            ReadConfigError::Missing
        } else {
            ReadConfigError::Other(err.to_string())
        }
    })?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|err| ReadConfigError::Other(err.to_string()))
}

pub struct Deployment {
    pub route: Route,
    pub root: PathBuf,
    pub path: PathBuf,
    pub engine: String,
    config: LauncherConfig,
    directories: BTreeMap<String, PathBuf>,
    pub names: Vec<String>,
}

pub enum SaveOutcome {
    Saved(String),
    Started(String),
    StartFailed(String),
}

impl Deployment {
    pub fn platforms(&self) -> &[Value] {
        &self.config.platforms
    }

    pub fn validate_new_customer(&self, name: &str) -> Result<(), String> {
        if !valid_name(name) {
            return Err("请输入有效的客户目录名".to_owned());
        }
        let directories = discover(&self.root)?;
        if self
            .names
            .iter()
            .chain(directories.keys())
            .any(|existing| existing.eq_ignore_ascii_case(name))
        {
            return Err("该客户已存在，请从列表载入".to_owned());
        }
        match fs::symlink_metadata(self.root.join(name)) {
            Ok(_) => Err("该客户目录已存在，请使用其他名称".to_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("无法检查客户目录：{error}")),
        }
    }

    pub fn customer_config_path(&self, name: &str) -> Result<PathBuf, String> {
        let mut directories = discover(&self.root)?;
        let directory = directories
            .remove(name)
            .unwrap_or_else(|| self.root.join(name));
        Ok(directory.join(".env"))
    }

    pub fn load_customer(&self, name: &str) -> Result<(EnvFile, Vec<Task>), String> {
        if !name.is_empty() && !valid_name(name) {
            return Err("请输入有效的客户目录名".to_owned());
        }
        let mut env = if name.is_empty() {
            EnvFile::default()
        } else {
            let directories = discover(&self.root)?;
            if self.directories.contains_key(name) && !directories.contains_key(name) {
                return Err("找不到已移除的客户目录".to_owned());
            }
            let path = directories
                .get(name)
                .cloned()
                .unwrap_or_else(|| self.root.join(name));
            if fs::symlink_metadata(&path).is_ok_and(|info| info.file_type().is_symlink()) {
                return Err("客户目录不能是符号链接".to_owned());
            }
            EnvFile::read(&path.join(".env"))?
        };
        let customer = self
            .config
            .customers
            .iter()
            .find(|item| item.get("name").and_then(Value::as_str) == Some(name));
        let common = [
            ("TIME_TYPE", "time_type", "日"),
            ("BITE_ID", "bite_id", ""),
            ("MAX_ATTEMPTS", "max_attempts", "5"),
            (
                "WORKER_HEARTBEAT_SILENCE_SECONDS",
                "worker_heartbeat_seconds",
                "120",
            ),
            (
                "BUSINESS_HEARTBEAT_SILENCE_SECONDS",
                "business_heartbeat_seconds",
                "180",
            ),
        ];
        let daily = [
            ("REPORT_READY_TIME", "report_ready_time", ""),
            ("WORKER_COUNT", "worker_count", "1"),
            ("KEEP_BROWSER_AFTER_RUN", "keep_browser_after_run", "false"),
            ("TARGET_DATE_OFFSET_DAYS", "target_date_offset_days", "1"),
            ("COOKIE_DIR", "cookie_dir", ""),
            ("TASK_URL", "task_url", ""),
        ];
        let backfill = [
            ("BROWSER_TYPE", "browser_type", "bitbrowser"),
            ("CDP_ADDRESS", "cdp_address", "127.0.0.1:9222"),
            (
                "BACKFILL_CDP_SESSION_LIFETIME_HOURS",
                "cdp_session_lifetime_hours",
                "3.5",
            ),
            ("BACKFILL_MAX_CDP_REBUILDS", "max_cdp_rebuilds", "5"),
        ];
        let fields: &[_] = if self.route.mode == Mode::Daily {
            &daily
        } else {
            &backfill
        };
        for (key, property, fallback) in common.iter().chain(fields) {
            if env.get(key).is_none() {
                let value = customer
                    .and_then(|item| item.get(property))
                    .or_else(|| self.config.defaults.get(property));
                let value = match value {
                    Some(Value::String(value)) => value.clone(),
                    Some(value @ (Value::Bool(_) | Value::Number(_))) => value.to_string(),
                    _ => (*fallback).to_owned(),
                };
                env.set(key, &value);
            }
        }

        let selected = customer
            .and_then(|item| item.get("platforms"))
            .and_then(Value::as_array);
        let platforms: Vec<_> = self
            .config
            .platforms
            .iter()
            .filter(|platform| {
                selected.is_some_and(|names| {
                    platform
                        .get("name")
                        .is_some_and(|name| names.contains(name))
                })
            })
            .collect();
        if env.get(MARKERS).is_none()
            && (self.route.mode == Mode::Daily || env.get(BACKFILL_PLATFORM_NAMES).is_none())
        {
            let markers: BTreeSet<_> = platforms
                .iter()
                .filter_map(|platform| platform.get("markers")?.as_array())
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            env.set(MARKERS, &serde_json::to_string(&markers).unwrap());
            if self.route.mode == Mode::Backfill && !platforms.is_empty() {
                let names: Vec<_> = platforms
                    .iter()
                    .filter_map(|platform| platform.get("name")?.as_str())
                    .collect();
                env.set(
                    BACKFILL_PLATFORM_NAMES,
                    &serde_json::to_string(&names).unwrap(),
                );
            }
        }
        if self.route.mode == Mode::Daily && env.get("PLATFORMS").is_none() {
            env.set("PLATFORMS", &serde_json::to_string(&platforms).unwrap());
        }
        let tasks = parse_tasks(self.route.mode, &env)?;
        Ok((env, tasks))
    }

    pub fn save(&self, name: &str, env: &EnvFile, start: bool) -> Result<SaveOutcome, String> {
        self.route.period(env)?;
        if env.get("RUN_MODE").is_none_or(str::is_empty)
            || env.get("TIME_TYPE").is_none_or(str::is_empty)
        {
            return Err("请先设置采集模式和时间维度".into());
        }
        if !valid_name(name) {
            return Err("客户名不能为空，且须符合 Windows 文件名规则".to_owned());
        }
        let dirs = discover(&self.root)?;
        if self.directories.contains_key(name) && !dirs.contains_key(name) {
            return Err("客户目录已移除，请重新加载入口".to_owned());
        }
        let dir = dirs
            .get(name)
            .cloned()
            .unwrap_or_else(|| self.root.join(name));
        match fs::symlink_metadata(&dir) {
            Ok(info) if !info.is_dir() || info.file_type().is_symlink() => {
                return Err("客户路径必须是部署目录内的普通目录".to_owned());
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&dir).map_err(|err| err.to_string())?
            }
            Err(err) => return Err(err.to_string()),
        }
        let root = self.root.canonicalize().map_err(|err| err.to_string())?;
        let dir = dir.canonicalize().map_err(|err| err.to_string())?;
        if !dir.starts_with(&root) || dir == root {
            return Err("客户目录超出部署范围".to_owned());
        }
        let target = dir.join(&self.engine);
        let running = crate::engine::is_running(&target)?;
        if start && running {
            return Err("该客户的引擎正在运行".to_owned());
        }
        let shared = self
            .root
            .parent()
            .unwrap()
            .join("_release")
            .join(&self.engine);
        let source = if shared.try_exists().map_err(|e| e.to_string())? {
            shared
        } else {
            root.join("_release").join(&self.engine)
        };
        let mut sync = None;
        if !running {
            match fs::File::open(&source) {
                Ok(mut input) => {
                    let mut temp =
                        tempfile::NamedTempFile::new_in(&dir).map_err(|err| err.to_string())?;
                    io::copy(&mut input, &mut temp).map_err(|err| err.to_string())?;
                    sync = Some(temp);
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound && !start => {}
                Err(err) => return Err(format!("读取引擎 {} 失败：{err}", source.display())),
            }
        }
        let env_path = dir.join(".env");
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|err| err.to_string())?;
        temp.write_all(env.render().as_bytes())
            .map_err(|err| err.to_string())?;
        let detail = if let Some(engine) = sync {
            engine
                .persist(&target)
                .map_err(|err| format!("同步引擎失败：{err}"))?;
            "已同步引擎"
        } else if running {
            "运行中的引擎保持原版本"
        } else {
            "_release 尚无采集引擎"
        };
        temp.persist(&env_path)
            .map_err(|err| format!("保存 .env 失败：{err}"))?;
        if start {
            return Ok(match crate::engine::launch(&target, &dir) {
                Ok(()) => SaveOutcome::Started(format!("已保存并启动 · {name}")),
                Err(err) => SaveOutcome::StartFailed(format!("配置已保存 · 启动失败：{err}")),
            });
        }
        Ok(SaveOutcome::Saved(format!("已保存 · {name} · {detail}")))
    }
}

fn valid_name(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && matches!(base.as_bytes()[3], b'1'..=b'9'));
    !name.is_empty()
        && !device
        && !name.eq_ignore_ascii_case("_release")
        && name.trim() == name
        && !name.ends_with('.')
        && !name
            .chars()
            .any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
}

fn discover(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    fn walk(path: &Path, root: &Path, found: &mut BTreeMap<String, PathBuf>) -> Result<(), String> {
        for entry in
            fs::read_dir(path).map_err(|err| format!("扫描 {} 失败：{err}", path.display()))?
        {
            let entry = entry.map_err(|err| err.to_string())?;
            if entry.file_type().map_err(|err| err.to_string())?.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.eq_ignore_ascii_case("_release") {
                    walk(&entry.path(), root, found)?;
                }
            }
        }
        if path != root && path.join(".env").is_file() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if let Some(other) = found.insert(name.clone(), path.to_owned()) {
                return Err(format!(
                    "客户 {name} 重名：{} 与 {}",
                    other.display(),
                    path.display()
                ));
            }
        }
        Ok(())
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found)?;
    Ok(found)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Task {
    Daily {
        card_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_date_offset_days: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
    },
    Backfill {
        card: u32,
        start: NaiveDate,
        end: NaiveDate,
        #[serde(default = "default_chunk")]
        chunk_days: u32,
    },
}

fn default_chunk() -> u32 {
    1
}

impl Task {
    pub fn card(&self) -> u32 {
        match self {
            Self::Daily { card_id, .. } => *card_id,
            Self::Backfill { card, .. } => *card,
        }
    }

    pub fn validate(&self, mode: Mode) -> Result<(), String> {
        let limit = mode.max_card_id();
        if self.card() == 0 || self.card() > limit {
            return Err(format!("卡片 ID 应在 1 至 {limit} 之间"));
        }
        match (mode, self) {
            (
                Mode::Daily,
                Self::Daily {
                    target_date_offset_days,
                    ..
                },
            ) if target_date_offset_days.is_none_or(|days| days <= 365) => Ok(()),
            (
                Mode::Backfill,
                Self::Backfill {
                    start,
                    end,
                    chunk_days,
                    ..
                },
            ) if start <= end && (1..=366).contains(chunk_days) => Ok(()),
            _ => Err("请检查日期范围、偏移天数和区块天数".to_owned()),
        }
    }

    pub fn same_slot(&self, other: &Self) -> bool {
        match self {
            Self::Daily { .. } => self.card() == other.card(),
            Self::Backfill { .. } => self == other,
        }
    }
}

pub fn task_key(mode: Mode) -> &'static str {
    match mode {
        Mode::Daily => "DAILY_TASKS",
        Mode::Backfill => "TASKS_CONFIG",
    }
}

pub fn parse_tasks(mode: Mode, env: &EnvFile) -> Result<Vec<Task>, String> {
    let key = task_key(mode);
    let tasks: Vec<Task> = serde_json::from_str(env.get(key).unwrap_or("[]"))
        .map_err(|err| format!("{key} 格式错误：{err}"))?;
    for task in &tasks {
        task.validate(mode)?;
    }
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_modes_write_and_reload_one_collector() {
        let parent = tempfile::tempdir().unwrap();
        let shared = parent.path().join("_release");
        fs::create_dir(&shared).unwrap();
        fs::write(shared.join("collector.exe"), "fixture").unwrap();
        for mode in Mode::ALL {
            let root = parent.path().join(mode.folder());
            let release = root.join("_release");
            fs::create_dir_all(&release).unwrap();
            fs::write(
                release.join(format!("{}_launcher_config.json", mode.folder())),
                r#"{"engine_filename":"retired.exe"}"#,
            )
            .unwrap();
            let route = Route {
                mode,
                directory: Directory::Main,
            };
            let deployment = route.load(parent.path()).unwrap();
            let (mut env, _) = deployment.load_customer("demo").unwrap();
            env.set("EXTRA", "preserved");
            env.set(
                task_key(mode),
                if mode == Mode::Daily {
                    r#"[{"card_id":101,"target_date_offset_days":2}]"#
                } else {
                    r#"[{"card":101,"start":"2024-01-01","end":"2024-10-31","chunk_days":7}]"#
                },
            );
            for period in Period::ALL {
                route.configure(period, &mut env);
                deployment.save("demo", &env, false).unwrap();
                let (saved, tasks) = deployment.load_customer("demo").unwrap();
                assert_eq!(saved.get("RUN_MODE"), Some(mode.folder()));
                assert_eq!(saved.get("TIME_TYPE"), Some(period.label()));
                assert_eq!(saved.get("EXTRA"), Some("preserved"));
                assert_eq!(saved.get("MAX_ATTEMPTS"), Some("5"));
                assert_eq!(route.period(&saved).unwrap(), period);
                assert_eq!(tasks[0].card(), 101);
                assert_eq!(
                    fs::read(root.join("demo/collector.exe")).unwrap(),
                    b"fixture"
                );
                assert!(!root.join("demo/retired.exe").exists());
            }
        }
    }

    #[test]
    fn rolling_backfill_keeps_explicit_bounds() {
        let route = Route {
            mode: Mode::Backfill,
            directory: Directory::Main,
        };
        for period in [Period::Last7, Period::Last30] {
            let mut env = EnvFile::default();
            route.configure(period, &mut env);
            for (start, end) in [
                ("2026-12-21", "2026-12-27"),
                ("2024-02-29", "2024-02-29"),
                ("2024-02-28", "2024-03-01"),
            ] {
                let payload =
                    serde_json::json!([{"card":9,"start":start,"end":end,"chunk_days":7}]);
                env.set("TASKS_CONFIG", &payload.to_string());
                let saved = EnvFile::parse(&env.render()).unwrap();
                let tasks = parse_tasks(route.mode, &saved).unwrap();
                assert_eq!(serde_json::to_value(tasks).unwrap(), payload);
                assert_eq!(route.period(&saved).unwrap(), period);
            }
            env.set(
                "TASKS_CONFIG",
                r#"[{"card":9,"start":"2026-12-27","end":"2026-12-21"}]"#,
            );
            assert!(parse_tasks(route.mode, &env).is_err());
        }
    }

    #[test]
    fn legacy_directory_only_defaults_once() {
        for (directory, period) in [
            (Directory::Weekly, Period::Week),
            (Directory::Monthly, Period::Month),
        ] {
            let route = Route {
                mode: Mode::Daily,
                directory,
            };
            let mut env = EnvFile::parse("TIME_TYPE=日").unwrap();
            assert_eq!(route.period(&env).unwrap(), period);
            route.configure(Period::Last7, &mut env);
            assert_eq!(route.period(&env).unwrap(), Period::Last7);
            env.set("RUN_MODE", "backfill");
            assert!(route.period(&env).is_err());
        }
    }

    #[test]
    fn missing_release_does_not_overwrite_existing_config_on_start() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("dailyfill");
        fs::create_dir_all(root.join("_release")).unwrap();
        fs::create_dir(root.join("demo")).unwrap();
        fs::write(root.join("_release/dailyfill_launcher_config.json"), "{}").unwrap();
        fs::write(root.join("demo/.env"), "CUSTOM=original").unwrap();
        let route = Route {
            mode: Mode::Daily,
            directory: Directory::Main,
        };
        let deployment = route.load(parent.path()).unwrap();
        let mut env = EnvFile::default();
        route.configure(Period::Last30, &mut env);
        assert!(deployment.save("demo", &env, true).is_err());
        assert_eq!(
            fs::read_to_string(root.join("demo/.env")).unwrap(),
            "CUSTOM=original"
        );
    }

    #[test]
    fn failed_launch_reports_the_persisted_config() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("backfill");
        let release = root.join("_release");
        fs::create_dir_all(&release).unwrap();
        fs::write(
            release.join("backfill_launcher_config.json"),
            r#"{"engine_filename":"launcher-gpui-invalid-test.exe"}"#,
        )
        .unwrap();
        fs::write(release.join("collector.exe"), "fixture").unwrap();
        let deployment = Route {
            mode: Mode::Backfill,
            directory: Directory::Main,
        }
        .load(parent.path())
        .unwrap();
        let mut env = EnvFile::default();
        deployment.route.configure(Period::Day, &mut env);
        env.set("CUSTOMER_NAME", "fixture");

        let outcome = deployment.save("fixture", &env, true).unwrap();

        assert!(matches!(outcome, SaveOutcome::StartFailed(_)));
        assert_eq!(
            fs::read_to_string(root.join("fixture").join(".env")).unwrap(),
            env.render(),
        );
    }
}
