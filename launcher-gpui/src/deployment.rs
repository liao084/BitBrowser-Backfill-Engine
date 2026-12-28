use crate::env_file::EnvFile;
use crate::platforms::{BACKFILL_PLATFORM_NAMES, MARKERS};
use chrono::{Datelike, Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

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
    pub period: Period,
}

impl Route {
    pub fn classify(env: &EnvFile) -> Result<Self, String> {
        let mode = match env.get("RUN_MODE").map(str::trim) {
            None | Some("dailyfill") => Mode::Daily,
            Some("backfill") => Mode::Backfill,
            _ => return Err("RUN_MODE 应为 dailyfill 或 backfill".into()),
        };
        let label = env.get("TIME_TYPE").unwrap_or("").trim();
        let period = if label.is_empty() && mode == Mode::Daily {
            Period::Day
        } else {
            Period::ALL
                .into_iter()
                .find(|p| p.label() == label)
                .ok_or("TIME_TYPE 应为日、周、月、近7天或近30天")?
        };
        Ok(Self { mode, period })
    }

    pub fn configure(self, env: &mut EnvFile) {
        env.set("RUN_MODE", self.mode.folder());
        env.set("TIME_TYPE", self.period.label());
    }

    pub fn load(self, parent: &Path, catalog: Rc<RefCell<Catalog>>) -> Result<Deployment, String> {
        let base = self.mode.folder();
        let root = parent.join(base);
        let path = root
            .join("_release")
            .join(format!("{base}_launcher_config.json"));
        check_path(parent, &path)?;
        let config = read_config(&path).map_err(|err| err.message(&path))?;
        Ok(Deployment {
            route: self,
            root,
            path,
            engine: "collector.exe".into(),
            config,
            catalog,
        })
    }
}

#[derive(Default)]
pub struct Catalog {
    // Deployment-relative paths are unique even across roots and nested groups.
    entries: BTreeMap<String, (Route, EnvFile)>,
    selected: HashMap<Route, String>,
    pub issues: Vec<String>,
}

impl Catalog {
    pub fn refresh(&mut self, parent: &Path) {
        self.entries.clear();
        self.issues.clear();
        for mode in Mode::ALL {
            let root = parent.join(mode.folder());
            match fs::symlink_metadata(&root) {
                Ok(info) if info.is_dir() && !linked(&info) => self.walk(&root, mode.folder()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => self
                    .issues
                    .push(format!("{} 不是可用的普通目录", mode.folder())),
            }
        }
        self.selected
            .retain(|route, key| self.entries.get(key).is_some_and(|(r, _)| r == route));
    }

    fn walk(&mut self, dir: &Path, prefix: &str) {
        let Ok(children) = fs::read_dir(dir) else {
            self.issues.push(format!("无法读取目录 {prefix}"));
            return;
        };
        for entry in children {
            let Ok(entry) = entry else {
                self.issues.push(format!("无法读取 {prefix} 下的目录项"));
                continue;
            };
            let path = entry.path();
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if excluded(&name) {
                continue;
            }
            let Ok(info) = fs::symlink_metadata(&path) else {
                self.issues.push(format!("无法读取 {prefix}/{name}"));
                continue;
            };
            if !info.is_dir() || linked(&info) {
                continue;
            }
            let id = format!("{prefix}/{name}");
            let file = path.join(".env");
            match fs::symlink_metadata(&file) {
                Ok(m) if m.is_file() && !linked(&m) => {
                    match EnvFile::read(&file)
                        .map_err(|_| "无法解析 .env".to_owned())
                        .and_then(|env| Ok((Route::classify(&env)?, env)))
                    {
                        Ok(record) => {
                            self.entries.insert(id.clone(), record);
                        }
                        Err(err) => self.issues.push(format!("{id}：{err}")),
                    }
                }
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    self.issues.push(format!("{id}：无法读取 .env"))
                }
                _ => {}
            }
            self.walk(&path, &id);
        }
    }

    pub fn route_for(&self, id: &str) -> Option<Route> {
        self.entries.get(id).map(|(route, _)| *route)
    }
    fn names(&self, route: Route) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(_, (r, _))| *r == route)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn remember(&mut self, route: Route, id: &str) {
        if self.entries.get(id).is_some_and(|(r, _)| *r == route) {
            self.selected.insert(route, id.to_owned());
        }
    }
}

fn linked(info: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes junctions.
        info.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        info.file_type().is_symlink()
    }
}

fn excluded(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with(['.', '~'])
        || matches!(
            lower.as_str(),
            "_release" | "tmp" | "temp" | "_tmp" | "_temp" | "__pycache__"
        )
        || lower.ends_with(".tmp")
}

// Recheck each component before using a cached path, including the physical root.
fn check_path(parent: &Path, path: &Path) -> Result<(), String> {
    let mut current = parent.to_owned();
    for part in path
        .strip_prefix(parent)
        .map_err(|_| "路径超出部署目录")?
        .components()
    {
        let std::path::Component::Normal(part) = part else {
            return Err("无效的客户路径".into());
        };
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(m) if linked(&m) => return Err("路径包含符号链接或目录联接".into()),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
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
    pub catalog: Rc<RefCell<Catalog>>,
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

    pub fn names(&self) -> Vec<String> {
        self.catalog.borrow().names(self.route)
    }

    pub fn selection(&self) -> String {
        let catalog = self.catalog.borrow();
        catalog
            .selected
            .get(&self.route)
            .filter(|id| {
                catalog
                    .entries
                    .get(*id)
                    .is_some_and(|(r, _)| *r == self.route)
            })
            .cloned()
            .or_else(|| {
                catalog
                    .entries
                    .iter()
                    .find(|(_, (r, _))| *r == self.route)
                    .map(|(id, _)| id.clone())
            })
            .unwrap_or_default()
    }

    pub fn remember(&self, id: &str) {
        self.catalog.borrow_mut().remember(self.route, id);
    }

    pub fn new_customer(&self, name: &str) -> Result<String, String> {
        if !valid_name(name) || excluded(name) {
            return Err("请输入有效且非保留的客户目录名".to_owned());
        }
        let key = format!("{}/{}", self.route.mode.folder(), name);
        if self
            .catalog
            .borrow()
            .entries
            .keys()
            .any(|id| id.eq_ignore_ascii_case(&key))
        {
            return Err("该客户路径已存在，请从对应分类载入".to_owned());
        }
        check_path(self.parent(), &self.root)?;
        match fs::symlink_metadata(self.root.join(name)) {
            Ok(_) => Err("该客户目录已存在，请使用其他名称".to_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(key),
            Err(error) => Err(format!("无法检查客户目录：{error}")),
        }
    }

    pub fn parent(&self) -> &Path {
        self.root.parent().expect("deployment root has a parent")
    }

    pub fn customer_config_path(&self, id: &str) -> Result<PathBuf, String> {
        if !self.catalog.borrow().entries.contains_key(id) && self.new_customer(leaf(id))? != id {
            return Err("无效的客户路径，请刷新客户".into());
        }
        let mut path = self.parent().to_owned();
        path.extend(id.split('/'));
        path.push(".env");
        check_path(self.parent(), &path)?;
        Ok(path)
    }

    pub fn load_customer(&self, id: &str) -> Result<(EnvFile, Vec<Task>), String> {
        let mut env = match self.catalog.borrow().entries.get(id) {
            Some((route, env)) if *route == self.route => env.clone(),
            Some(_) => return Err("客户分类已更改，请刷新客户".into()),
            None if id.is_empty() || self.new_customer(leaf(id))? == id => EnvFile::default(),
            None => return Err("找不到客户路径，请刷新客户".into()),
        };
        self.route.configure(&mut env);
        // A legacy template keyed by leaf name must not populate another
        // customer's fields when the name occurs in multiple groups.
        let name = leaf(id);
        let unique = !id.is_empty()
            && !self
                .catalog
                .borrow()
                .entries
                .iter()
                .any(|(other, (route, _))| {
                    route.mode == self.route.mode
                        && other != id
                        && leaf(other).eq_ignore_ascii_case(name)
                });
        let by_name = |key: &str| {
            self.config
                .customers
                .iter()
                .find(|item| item.get("name").and_then(Value::as_str) == Some(key))
        };
        let customer = by_name(id).or_else(|| if unique { by_name(name) } else { None });
        let common = [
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

    pub fn save(&mut self, name: &str, env: &EnvFile, start: bool) -> Result<SaveOutcome, String> {
        let route = Route::classify(env)?;
        if route.mode != self.route.mode
            || env.get("RUN_MODE").is_none()
            || env.get("TIME_TYPE").is_none_or(|v| v.trim().is_empty())
        {
            return Err("请先设置采集模式和时间维度".into());
        }
        let path = self.customer_config_path(name)?;
        let dir = path.parent().unwrap().to_owned();
        let exists = self.catalog.borrow().entries.contains_key(name);
        if exists {
            let original = self.catalog.borrow();
            if !path.is_file()
                || EnvFile::read(&path)?.render() != original.entries[name].1.render()
            {
                return Err("客户目录或配置已变化，请刷新客户后重试".into());
            }
        }
        // Match the canonical paths returned by Windows process enumeration.
        let root = &self.root;
        let dir = if exists {
            dir.canonicalize().map_err(|err| err.to_string())?
        } else {
            root.canonicalize()
                .map_err(|err| err.to_string())?
                .join(leaf(name))
        };
        let target = dir.join(&self.engine);
        check_path(self.parent(), &path.with_file_name(&self.engine))?;
        let running = crate::engine::is_running(&target)?;
        if start && running {
            return Err("该客户的引擎正在运行".to_owned());
        }
        let shared = self.parent().join("_release").join(&self.engine);
        check_path(self.parent(), &shared)?;
        let source = if shared.try_exists().map_err(|e| e.to_string())? {
            shared
        } else {
            root.join("_release").join(&self.engine)
        };
        check_path(self.parent(), &source)?;
        if !exists {
            if start && !source.is_file() {
                return Err("缺少采集引擎".into());
            }
            fs::create_dir(&dir).map_err(|err| err.to_string())?;
        }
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
        self.route = route;
        let mut catalog = self.catalog.borrow_mut();
        catalog.entries.insert(name.into(), (route, env.clone()));
        catalog.selected.retain(|_, id| id != name);
        catalog.remember(route, name);
        drop(catalog);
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

pub fn leaf(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or_default()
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
                period: Period::Day,
            };
            let mut deployment = route.load(parent.path(), Default::default()).unwrap();
            let id = deployment.new_customer("demo").unwrap();
            let (mut env, _) = deployment.load_customer(&id).unwrap();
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
                Route { mode, period }.configure(&mut env);
                deployment.save(&id, &env, false).unwrap();
                let (saved, tasks) = deployment.load_customer(&id).unwrap();
                assert_eq!(saved.get("RUN_MODE"), Some(mode.folder()));
                assert_eq!(saved.get("TIME_TYPE"), Some(period.label()));
                assert_eq!(saved.get("EXTRA"), Some("preserved"));
                assert_eq!(saved.get("MAX_ATTEMPTS"), Some("5"));
                assert_eq!(Route::classify(&saved).unwrap().period, period);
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
            period: Period::Day,
        };
        for period in [Period::Last7, Period::Last30] {
            let mut env = EnvFile::default();
            Route { period, ..route }.configure(&mut env);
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
                assert_eq!(Route::classify(&saved).unwrap().period, period);
            }
            env.set(
                "TASKS_CONFIG",
                r#"[{"card":9,"start":"2026-12-27","end":"2026-12-21"}]"#,
            );
            assert!(parse_tasks(route.mode, &env).is_err());
        }
    }

    fn fixture(parent: &Path, id: &str, content: &str) {
        let dir = parent.join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".env"), content).unwrap();
    }

    #[test]
    fn two_trees_classify_once_and_exclude_invalid_or_unrelated_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path();
        for mode in Mode::ALL {
            for period in Period::ALL {
                let root = if mode == Mode::Daily {
                    "backfill"
                } else {
                    "dailyfill"
                };
                fixture(
                    parent,
                    &format!("{root}/group/{}/same", period.label()),
                    &format!(
                        "RUN_MODE = ' {} ' # mode\nTIME_TYPE = \" {} \"\n",
                        mode.folder(),
                        period.label()
                    ),
                );
            }
        }
        for id in [
            "dailyfill_by_week/x",
            "backfill_by_month/x",
            "other/x",
            "_release/x",
            "dailyfill/_RELEASE/x",
            "dailyfill/.cache/x",
            "dailyfill/temp/x",
            "backfill/_tmp/x",
            "backfill/group.tmp/x",
            "dailyfill",
        ] {
            fixture(parent, id, "TIME_TYPE=日");
        }
        fixture(
            parent,
            "dailyfill/dailyfill_by_week/same",
            "TIME_TYPE='日'\nDAILY_TASKS='[{\"card_id\":9}]'\nTARGET_DATE_OFFSET_DAYS=1",
        );
        fixture(parent, "backfill/missing", "DAILY_TASKS=[]");
        for (id, env) in [
            ("bad", "RUN_MODE=wrong"),
            ("empty", "RUN_MODE="),
            ("missing", "RUN_MODE=backfill"),
            ("badperiod", "TIME_TYPE=年"),
        ] {
            fixture(parent, &format!("dailyfill/{id}"), env);
        }
        let mut catalog = Catalog::default();
        catalog.refresh(parent);
        assert_eq!(catalog.issues.len(), 4);
        assert_eq!(catalog.entries.len(), 12);
        let daily = Route {
            mode: Mode::Daily,
            period: Period::Day,
        };
        let mut keys = BTreeSet::new();
        for mode in Mode::ALL {
            for period in Period::ALL {
                let route = Route { mode, period };
                let names = catalog.names(route);
                assert_eq!(names.len(), if route == daily { 3 } else { 1 });
                for name in names {
                    assert!(keys.insert(name));
                }
            }
        }
        assert_eq!(catalog.route_for("backfill/missing"), Some(daily));
        assert_eq!(
            catalog.route_for("dailyfill/dailyfill_by_week/same"),
            Some(daily)
        );
        fixture(parent, "dailyfill/new", "TIME_TYPE=周");
        assert!(catalog.route_for("dailyfill/new").is_none());
        catalog.refresh(parent);
        assert_eq!(
            catalog.route_for("dailyfill/new").unwrap().period,
            Period::Week
        );
    }

    #[test]
    fn saved_routes_keep_physical_paths_and_refresh_handles_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path();
        for mode in Mode::ALL {
            let folder = mode.folder();
            fs::create_dir_all(parent.join(folder).join("_release")).unwrap();
            fs::write(
                parent.join(format!("{folder}/_release/{folder}_launcher_config.json")),
                r#"{"customers":[{"name":"template-only"},{"name":"same","bite_id":"not-for-both"}]}"#,
            )
            .unwrap();
        }
        fs::create_dir(parent.join("_release")).unwrap();
        fs::write(parent.join("_release/collector.exe"), b"fixture").unwrap();
        let id = "backfill/group/same";
        fixture(parent, id, "TIME_TYPE=日\nEXTRA=original");
        fixture(parent, "dailyfill/group/same", "TIME_TYPE=日\nEXTRA=second");
        let catalog = Rc::new(RefCell::new(Catalog::default()));
        catalog.borrow_mut().refresh(parent);
        let day = Route {
            mode: Mode::Daily,
            period: Period::Day,
        };
        let mut dep = day.load(parent, catalog.clone()).unwrap();
        assert_eq!(dep.names().len(), 2);
        dep.remember("dailyfill/group/same");
        catalog.borrow_mut().refresh(parent);
        assert_eq!(dep.selection(), "dailyfill/group/same");
        let (mut env, _) = dep.load_customer(id).unwrap();
        assert_eq!(env.get("EXTRA"), Some("original"));
        assert_eq!(env.get("BITE_ID"), Some(""));
        let week = Route {
            period: Period::Week,
            ..day
        };
        week.configure(&mut env);
        dep.save(id, &env, false).unwrap();
        assert_eq!(dep.names(), [id]);
        assert_eq!(dep.selection(), id);
        assert_eq!(catalog.borrow().names(day), ["dailyfill/group/same"]);
        assert_eq!(
            fs::read(parent.join(id).join("collector.exe")).unwrap(),
            b"fixture"
        );
        assert_eq!(
            fs::read_to_string(parent.join("dailyfill/group/same/.env")).unwrap(),
            "TIME_TYPE=日\nEXTRA=second"
        );
        let history = Route {
            mode: Mode::Backfill,
            period: Period::Last7,
        };
        let mut target = history.load(parent, catalog.clone()).unwrap();
        assert!(target.names().is_empty());
        assert_eq!(target.selection(), "");
        history.configure(&mut env);
        target.save(id, &env, false).unwrap();
        assert!(dep.names().is_empty());
        assert_eq!(target.names(), [id]);
        let moved = "dailyfill/dailyfill_by_month/same";
        fs::create_dir(parent.join("dailyfill/dailyfill_by_month")).unwrap();
        fs::rename(parent.join(id), parent.join(moved)).unwrap();
        assert!(target.save(id, &env, false).is_err());
        assert!(!parent.join(id).exists());
        catalog.borrow_mut().refresh(parent);
        assert_eq!(target.names(), [moved]);
        assert_eq!(target.selection(), moved);
        assert_eq!(target.new_customer("same").unwrap(), "backfill/same");
        assert!(target.new_customer("../bad").is_err());
        assert!(target.new_customer("tmp").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed_on_scan_or_save() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path();
        fixture(parent, "other/external", "TIME_TYPE=日");
        fixture(parent, "dailyfill/client", "TIME_TYPE=日");
        fs::create_dir_all(parent.join("dailyfill/_release")).unwrap();
        fs::write(
            parent.join("dailyfill/_release/dailyfill_launcher_config.json"),
            "{}",
        )
        .unwrap();
        symlink(parent.join("other"), parent.join("backfill")).unwrap();
        symlink(parent.join("other"), parent.join("dailyfill/alias")).unwrap();
        symlink(parent.join("dailyfill"), parent.join("dailyfill/loop")).unwrap();
        fs::create_dir(parent.join("dailyfill/linked")).unwrap();
        symlink(
            parent.join("other/external/.env"),
            parent.join("dailyfill/linked/.env"),
        )
        .unwrap();
        let catalog = Rc::new(RefCell::new(Catalog::default()));
        catalog.borrow_mut().refresh(parent);
        let day = Route {
            mode: Mode::Daily,
            period: Period::Day,
        };
        let mut dep = day.load(parent, catalog).unwrap();
        assert_eq!(dep.names(), ["dailyfill/client"]);
        let (env, _) = dep.load_customer("dailyfill/client").unwrap();
        fs::rename(
            parent.join("dailyfill/client"),
            parent.join("dailyfill/old"),
        )
        .unwrap();
        symlink(
            parent.join("other/external"),
            parent.join("dailyfill/client"),
        )
        .unwrap();
        assert!(dep.save("dailyfill/client", &env, false).is_err());
        assert_eq!(
            fs::read_to_string(parent.join("other/external/.env")).unwrap(),
            "TIME_TYPE=日"
        );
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
            period: Period::Last30,
        };
        let catalog = Rc::new(RefCell::new(Catalog::default()));
        catalog.borrow_mut().refresh(parent.path());
        let mut deployment = route.load(parent.path(), catalog).unwrap();
        let mut env = EnvFile::default();
        route.configure(&mut env);
        assert!(deployment.save("dailyfill/demo", &env, true).is_err());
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
        let mut deployment = Route {
            mode: Mode::Backfill,
            period: Period::Day,
        }
        .load(parent.path(), Default::default())
        .unwrap();
        let mut env = EnvFile::default();
        deployment.route.configure(&mut env);
        env.set("CUSTOMER_NAME", "fixture");

        let outcome = deployment.save("backfill/fixture", &env, true).unwrap();

        assert!(matches!(outcome, SaveOutcome::StartFailed(_)));
        assert_eq!(
            fs::read_to_string(root.join("fixture").join(".env")).unwrap(),
            env.render(),
        );
    }
}
