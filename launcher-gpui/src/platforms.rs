use crate::{deployment::Mode, env_file::EnvFile};
use indexmap::IndexMap;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, value::RawValue};
use std::collections::BTreeSet;

const PLATFORMS: &str = "PLATFORMS";
pub const MARKERS: &str = "GC_PAGE_URL_MARKERS";
pub const BACKFILL_PLATFORM_NAMES: &str = "BACKFILL_PLATFORM_NAMES";

#[derive(Default)]
pub struct PlatformSettings {
    pub choices: Vec<PlatformChoice>,
    loaded_selection: BTreeSet<String>,
    loaded_custom_markers: Vec<String>,
}

pub struct PlatformChoice {
    pub name: String,
    pub checked: bool,
    markers: Vec<String>,
    definition: Box<RawValue>,
}

impl PlatformSettings {
    pub fn read(mode: Mode, catalog: &[Value], env: &EnvFile) -> Result<Self, String> {
        let markers: Vec<String> = read_array(env, MARKERS)?;
        let backfill_selection =
            if mode == Mode::Backfill && env.get(BACKFILL_PLATFORM_NAMES).is_some() {
                Some(read_array::<String>(env, BACKFILL_PLATFORM_NAMES)?)
            } else {
                None
            };
        let definitions = if mode == Mode::Daily {
            read_definitions(env)?
        } else {
            Vec::new()
        };
        let mut settings = Self::default();
        // Keep platforms defined in older customer files even if the launcher catalog changed.
        for platform in catalog
            .iter()
            .chain(definitions.iter().map(|(value, _)| value))
        {
            let Some(name) = name(platform) else { continue };
            if settings.choices.iter().any(|choice| choice.name == name) {
                continue;
            }
            let existing = definitions
                .iter()
                .find(|(entry, _)| entry.get("name") == platform.get("name"));
            if mode == Mode::Daily
                && existing.is_none()
                && (!platform.get("markers").is_some_and(Value::is_array)
                    || !platform
                        .get("home_url")
                        .and_then(Value::as_str)
                        .is_some_and(|url| !url.trim().is_empty()))
            {
                continue;
            }
            let definition = if let Some((_, raw)) = existing {
                raw.clone()
            } else {
                let mut definition = platform.clone();
                if let Some(fields) = definition.as_object_mut() {
                    fields.shift_remove("markers");
                }
                serde_json::value::to_raw_value(&definition)
                    .map_err(|error| format!("{PLATFORMS}：{error}"))?
            };
            let platform_markers: Vec<_> = platform
                .get("markers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|marker| !marker.is_empty())
                .map(str::to_owned)
                .collect();
            if mode == Mode::Backfill && !platform.get("markers").is_some_and(Value::is_array) {
                continue;
            }
            let checked = match mode {
                Mode::Daily => existing.is_some(),
                Mode::Backfill => backfill_selection.as_ref().map_or_else(
                    || {
                        !platform_markers.is_empty()
                            && platform_markers
                                .iter()
                                .all(|marker| markers.contains(marker))
                    },
                    |selection| selection.iter().any(|selected| selected == name),
                ),
            };
            settings.choices.push(PlatformChoice {
                name: name.to_owned(),
                checked,
                markers: platform_markers,
                definition,
            });
        }
        settings.loaded_selection = settings.selected_names();
        settings.loaded_custom_markers = markers
            .into_iter()
            .filter(|marker| {
                !settings
                    .choices
                    .iter()
                    .any(|choice| choice.checked && choice.markers.contains(marker))
            })
            .collect();
        Ok(settings)
    }

    pub fn custom_text(&self) -> String {
        self.loaded_custom_markers.join(", ")
    }

    pub fn write(&self, mode: Mode, custom: &str, env: &mut EnvFile) -> Result<(), String> {
        let selection = self.selected_names();
        let selection_changed = selection != self.loaded_selection;
        let custom_markers = self.parse_custom_markers(custom);
        let selected = self.choices.iter().filter(|choice| choice.checked);
        let needs_markers = if mode == Mode::Backfill {
            let saved_markers: Vec<String> = read_array(env, MARKERS)?;
            env.get(MARKERS).is_none()
                || selected
                    .clone()
                    .flat_map(|choice| &choice.markers)
                    .any(|marker| !saved_markers.contains(marker))
        } else {
            false
        };
        if selection_changed || custom_markers != self.loaded_custom_markers || needs_markers {
            let mut seen = BTreeSet::new();
            let markers: Vec<_> = selected
                .clone()
                .flat_map(|choice| &choice.markers)
                .chain(&custom_markers)
                .filter(|marker| seen.insert(marker.as_str()))
                .collect();
            write_array(env, MARKERS, &markers)?;
        }
        if mode == Mode::Backfill {
            let names: Vec<_> = selected.map(|choice| &choice.name).collect();
            return write_array(env, BACKFILL_PLATFORM_NAMES, &names);
        }
        if env.get(PLATFORMS).is_none() && !selection_changed {
            return Ok(());
        }

        let mut definitions = read_definitions(env)?;
        if selection_changed {
            definitions
                .retain(|(entry, _)| name(entry).is_none_or(|name| selection.contains(name)));
        }
        let mut values: Vec<_> = definitions.iter().map(|(_, raw)| raw.as_ref()).collect();
        if selection_changed {
            let additions = selected.filter(|choice| {
                !definitions
                    .iter()
                    .any(|(entry, _)| name(entry) == Some(&choice.name))
            });
            values.extend(additions.map(|choice| choice.definition.as_ref()));
        }
        write_definitions(env, values)
    }

    pub fn mark_saved(&mut self, custom: &str) {
        self.loaded_selection = self.selected_names();
        self.loaded_custom_markers = self.parse_custom_markers(custom);
    }

    fn selected_names(&self) -> BTreeSet<String> {
        self.choices
            .iter()
            .filter(|choice| choice.checked)
            .map(|choice| choice.name.clone())
            .collect()
    }

    fn parse_custom_markers(&self, input: &str) -> Vec<String> {
        if input == self.custom_text() {
            return self.loaded_custom_markers.clone();
        }
        let mut seen = BTreeSet::new();
        input
            .split([',', '，'])
            .map(str::trim)
            .filter(|marker| !marker.is_empty() && seen.insert(*marker))
            .map(str::to_owned)
            .collect()
    }
}

fn name(platform: &Value) -> Option<&str> {
    platform
        .get("name")?
        .as_str()
        .filter(|name| !name.is_empty())
}

fn read_array<T: DeserializeOwned>(env: &EnvFile, key: &str) -> Result<Vec<T>, String> {
    serde_json::from_str(env.get(key).unwrap_or("[]"))
        .map_err(|error| format!("{key} 格式错误：{error}"))
}

fn read_definitions(env: &EnvFile) -> Result<Vec<(Value, Box<RawValue>)>, String> {
    read_array::<Box<RawValue>>(env, PLATFORMS)?
        .into_iter()
        .map(|raw| {
            let value = serde_json::from_str(raw.get())
                .map_err(|error| format!("{PLATFORMS} 格式错误：{error}"))?;
            Ok((value, raw))
        })
        .collect()
}

#[derive(Serialize)]
#[serde(untagged)]
enum PlatformJson<'a> {
    Object(IndexMap<String, PlatformJson<'a>>),
    Array(Vec<PlatformJson<'a>>),
    Scalar(&'a RawValue),
}

impl<'a> PlatformJson<'a> {
    fn parse(raw: &'a RawValue) -> serde_json::Result<Self> {
        match raw.get().as_bytes().first() {
            Some(b'{') => serde_json::from_str::<IndexMap<String, &RawValue>>(raw.get())?
                .into_iter()
                .map(|(key, value)| Ok((key, Self::parse(value)?)))
                .collect::<Result<_, _>>()
                .map(Self::Object),
            Some(b'[') => serde_json::from_str::<Vec<&RawValue>>(raw.get())?
                .into_iter()
                .map(Self::parse)
                .collect::<Result<_, _>>()
                .map(Self::Array),
            // Preserve escapes such as \u0024 across dotenv interpolation.
            _ => Ok(Self::Scalar(raw)),
        }
    }
}

fn write_definitions(env: &mut EnvFile, definitions: Vec<&RawValue>) -> Result<(), String> {
    let mut entries = Vec::with_capacity(definitions.len());
    for raw in definitions {
        let mut entry =
            PlatformJson::parse(raw).map_err(|error| format!("{PLATFORMS} 格式错误：{error}"))?;
        if let PlatformJson::Object(fields) = &mut entry
            && let Some(params) = fields.shift_remove("auth_params")
        {
            fields.insert("auth_params".to_owned(), params);
        }
        entries.push(entry);
    }
    let json =
        serde_json::to_string_pretty(&entries).map_err(|error| format!("{PLATFORMS}：{error}"))?;
    env.set(PLATFORMS, &json);
    Ok(())
}

fn write_array<T: Serialize>(env: &mut EnvFile, key: &str, values: &[T]) -> Result<(), String> {
    let json = serde_json::to_string(values).map_err(|error| format!("{key}：{error}"))?;
    env.set(key, &json);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn active_login_with_empty_markers_round_trips_edited_credentials() {
        let catalog = [
            json!({
                "name": "示例平台",
                "home_url": "https://example.test",
                "markers": [],
                "auth_mode": "example_active_login",
                "auth_params": {"username": "", "password": "", "shop_name": ""}
            }),
            json!({"name": "其他平台", "home_url": "https://other.test", "markers": []}),
        ];
        let mut env = EnvFile::default();
        let mut settings = PlatformSettings::read(Mode::Daily, &catalog, &env).unwrap();
        assert!(!settings.choices[0].checked);
        settings.choices[0].checked = true;
        settings.write(Mode::Daily, "", &mut env).unwrap();
        env.set(PLATFORMS, r#"[{"name":"示例平台","auth_params":{"username":"fixture","password":"x\u0027\u0024{y}","shop_name":""},"home_url":"https://example.test","auth_mode":"example_active_login"}]"#);
        env.set("CUSTOM_SETTING", "retained");
        let mut env = EnvFile::parse(&env.render()).unwrap();
        let mut settings = PlatformSettings::read(Mode::Daily, &catalog, &env).unwrap();
        assert!(settings.choices[0].checked);
        settings.choices[1].checked = true;
        settings
            .write(Mode::Daily, "example.test", &mut env)
            .unwrap();
        env.order_daily();
        let definitions: Vec<Value> = read_array(&env, PLATFORMS).unwrap();
        assert_eq!(definitions[0]["auth_params"]["username"], "fixture");
        assert_eq!(definitions[0]["auth_params"]["password"], "x'${y}");
        let platforms = env.get(PLATFORMS).unwrap();
        assert!(platforms.contains(concat!(
            "\"auth_params\": {\n",
            "      \"username\": \"fixture\",\n",
            "      \"password\": \"x\\u0027\\u0024{y}\",\n",
            "      \"shop_name\": \"\"\n",
            "    }"
        )));
        let rendered = env.render();
        let (settings, last) = rendered.rsplit_once("\nPLATFORMS=").unwrap();
        assert!(
            settings
                .lines()
                .any(|line| line == "CUSTOM_SETTING='retained'")
        );
        assert!(last.ends_with("\n]'\n"));
        let saved = PlatformSettings::read(Mode::Daily, &catalog, &env).unwrap();
        saved.write(Mode::Daily, "example.test", &mut env).unwrap();
        env.order_daily();
        assert_eq!(env.render(), rendered);
        assert_eq!(
            definitions[0]
                .as_object()
                .unwrap()
                .keys()
                .last()
                .map(String::as_str),
            Some("auth_params"),
        );
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            ["example.test"]
        );
        assert!(definitions[0].get("markers").is_none());
    }

    #[test]
    fn daily_platform_edits_keep_legacy_definitions_and_custom_markers() {
        let catalog = [
            json!({"name": "京东", "markers": ["jd"], "home_url": "default"}),
            json!({"name": "淘宝", "markers": ["tb"], "home_url": "https://example.test", "auth_mode": "manual"}),
        ];
        let mut env = EnvFile::default();
        let existing = [
            json!({"name": "自定义", "home_url": "legacy"}),
            json!({"name": "京东", "auth_params": {"custom": true}}),
        ];
        write_array(&mut env, PLATFORMS, &existing).unwrap();
        write_array(&mut env, MARKERS, &["jd", "private,query"]).unwrap();
        let mut settings = PlatformSettings::read(Mode::Daily, &catalog, &env).unwrap();
        assert!(settings.choices[0].checked);
        assert!(settings.choices[2].checked);
        assert_eq!(settings.custom_text(), "private,query");

        settings.choices[1].checked = true;
        settings
            .write(Mode::Daily, &settings.custom_text(), &mut env)
            .unwrap();
        let definitions: Vec<Value> = read_array(&env, PLATFORMS).unwrap();
        assert_eq!(definitions[..2], existing);
        assert_eq!(
            definitions[2],
            json!({"name": "淘宝", "home_url": "https://example.test", "auth_mode": "manual"})
        );
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            ["jd", "tb", "private,query"]
        );
    }

    #[test]
    fn backfill_remembers_empty_choices_and_adds_markers_from_updated_catalog() {
        let mut catalog = [
            json!({"name": "旧平台", "markers": ["old.example.test"]}),
            json!({"name": "新平台", "markers": []}),
        ];
        let mut env = EnvFile::parse(
            "GC_PAGE_URL_MARKERS='[\"old.example.test\",\"custom.example.test\"]'\n",
        )
        .unwrap();
        let mut settings = PlatformSettings::read(Mode::Backfill, &catalog, &env).unwrap();
        assert!(settings.choices[0].checked);
        assert!(!settings.choices[1].checked);
        settings.choices[1].checked = true;
        settings
            .write(Mode::Backfill, &settings.custom_text(), &mut env)
            .unwrap();

        let mut env = EnvFile::parse(&env.render()).unwrap();
        let settings = PlatformSettings::read(Mode::Backfill, &catalog, &env).unwrap();
        assert!(settings.choices[1].checked);
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            ["old.example.test", "custom.example.test"]
        );

        catalog[1]["markers"] = json!(["new.example.test", "old.example.test"]);
        let mut settings = PlatformSettings::read(Mode::Backfill, &catalog, &env).unwrap();
        settings
            .write(Mode::Backfill, &settings.custom_text(), &mut env)
            .unwrap();
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            [
                "old.example.test",
                "new.example.test",
                "custom.example.test"
            ]
        );

        settings.choices[1].checked = false;
        settings
            .write(Mode::Backfill, &settings.custom_text(), &mut env)
            .unwrap();
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            ["old.example.test", "custom.example.test"]
        );
        assert_eq!(env.get(PLATFORMS), None);
    }

    #[test]
    fn backfill_requires_all_platform_markers_and_supports_repeated_saves() {
        let catalog = [json!({"name": "平台", "markers": ["a", "b"]})];
        let mut env = EnvFile::default();
        write_array(&mut env, MARKERS, &["a", "custom"]).unwrap();
        let mut settings = PlatformSettings::read(Mode::Backfill, &catalog, &env).unwrap();
        assert!(!settings.choices[0].checked);
        assert_eq!(settings.custom_text(), "a, custom");
        settings.choices[0].checked = true;
        settings
            .write(Mode::Backfill, "custom，extra, custom", &mut env)
            .unwrap();
        settings.mark_saved("custom，extra, custom");
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            ["a", "b", "custom", "extra"]
        );
        settings.choices[0].checked = false;
        settings
            .write(Mode::Backfill, &settings.custom_text(), &mut env)
            .unwrap();
        assert_eq!(
            read_array::<String>(&env, MARKERS).unwrap(),
            ["custom", "extra"]
        );
        assert_eq!(env.get(PLATFORMS), None);
    }
}
