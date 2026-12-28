use std::{collections::HashMap, path::Path};

const DAILY_SCALARS: &[&str] = &[
    "RUN_MODE",
    "BITE_ID",
    "GC_PAGE_URL_MARKERS",
    "CUSTOMER_NAME",
    "REPORT_READY_TIME",
    "WORKER_HEARTBEAT_SILENCE_SECONDS",
    "BUSINESS_HEARTBEAT_SILENCE_SECONDS",
    "WORKER_COUNT",
    "MAX_ATTEMPTS",
    "KEEP_BROWSER_AFTER_RUN",
    "TARGET_DATE_OFFSET_DAYS",
    "TARGET_DATE",
    "TIME_TYPE",
    "COOKIE_DIR",
    "TASK_URL",
];

#[derive(Clone, Default)]
pub struct EnvFile {
    entries: Vec<Entry>,
}

#[derive(Clone)]
struct Entry {
    key: String,
    value: String,
    source: String,
}

impl EnvFile {
    pub fn read(path: &Path) -> Result<Self, String> {
        if std::fs::symlink_metadata(path).is_ok_and(|info| info.file_type().is_symlink()) {
            return Err(format!("{} 不能是符号链接", path.display()));
        }
        match std::fs::read_to_string(path) {
            Ok(content) => {
                Self::parse(&content).map_err(|err| format!("{}：{err}", path.display()))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(format!("读取 {} 失败：{err}", path.display())),
        }
    }

    pub fn parse(content: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut lines = content.trim_start_matches('\u{feff}').lines();
        while let Some(line) = lines.next() {
            let trimmed = line.trim();
            let assignment = trimmed.strip_prefix("export ").unwrap_or(trimmed);
            let mut entry = Entry {
                key: String::new(),
                value: String::new(),
                source: line.to_owned(),
            };
            if let Some((key, value)) = assignment
                .split_once('=')
                .filter(|_| !trimmed.starts_with('#'))
            {
                entry.key = key.trim().to_owned();
                let value = value.trim();
                if value.starts_with(['\'', '"']) {
                    let mut value = value.to_owned();
                    loop {
                        if let Some(parsed) = quoted_value(&value)
                            .map_err(|error| format!("{}：{error}", entry.key))?
                        {
                            entry.value = parsed;
                            break;
                        }
                        let next = lines
                            .next()
                            .ok_or_else(|| format!("{} 的引号未闭合", entry.key))?;
                        value.push('\n');
                        value.push_str(next);
                        entry.source.push('\n');
                        entry.source.push_str(next);
                    }
                } else {
                    entry.value = value
                        .split_once(" #")
                        .map_or(value, |(value, _)| value)
                        .trim_end()
                        .to_owned();
                }
            }
            if assignment
                .split('#')
                .next()
                .is_some_and(|s| s.trim() == "RUN_MODE")
            {
                // A bare key is explicitly invalid, unlike a missing legacy field.
                entry.key = "RUN_MODE".to_owned();
            }
            entries.push(entry);
        }
        Ok(Self { entries })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        if self.get(key) == Some(value) {
            return;
        }
        let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
        let new_entry = Entry {
            key: key.to_owned(),
            value: value.to_owned(),
            source: format!("{key}='{escaped}'"),
        };
        if let Some(entry) = self.entries.iter_mut().rev().find(|entry| entry.key == key) {
            *entry = new_entry;
        } else {
            self.entries.push(new_entry);
        }
    }

    pub fn render(&self) -> String {
        let mut content = String::new();
        for entry in &self.entries {
            content.push_str(&entry.source);
            content.push('\n');
        }
        content
    }

    pub fn order_daily(&mut self) {
        let mut assignments = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.key.is_empty());
        let Some((first, _)) = assignments.next() else {
            return;
        };
        // Keep the preamble and move comments between assignments with the following key.
        let mut sections = vec![first..=first];
        let mut end = first + 1;
        for (index, _) in assignments {
            sections.push(end..=index);
            end = index + 1;
        }

        let original =
            interpolation_bindings(sections.iter().map(|section| *section.end()), &self.entries);
        sections.sort_by_key(|section| daily_rank(&self.entries[*section.end()].key));
        // Dotenv resolves references against assignments it has already read.
        if original
            != interpolation_bindings(sections.iter().map(|section| *section.end()), &self.entries)
        {
            return;
        }

        let mut ordered = self.entries[..first].to_vec();
        for section in sections {
            ordered.extend_from_slice(&self.entries[section]);
        }
        ordered.extend_from_slice(&self.entries[end..]);
        self.entries = ordered;
    }
}

fn daily_rank(key: &str) -> usize {
    match key {
        "DAILY_TASKS" => DAILY_SCALARS.len() + 1,
        "PLATFORMS" => DAILY_SCALARS.len() + 2,
        _ => DAILY_SCALARS
            .iter()
            .position(|&known| known == key)
            .unwrap_or(DAILY_SCALARS.len()),
    }
}

fn interpolation_bindings(
    order: impl Iterator<Item = usize>,
    entries: &[Entry],
) -> HashMap<(usize, &str), Option<usize>> {
    let mut bindings = HashMap::new();
    let mut seen = HashMap::new();
    for index in order {
        let entry = &entries[index];
        for part in entry.value.split("${").skip(1) {
            if let Some((expression, _)) = part.split_once('}') {
                let key = expression
                    .split_once(":-")
                    .map_or(expression, |(name, _)| name);
                bindings.insert((index, key), seen.get(key).copied());
            }
        }
        seen.insert(entry.key.as_str(), index);
    }
    bindings
}

fn quoted_value(value: &str) -> Result<Option<String>, String> {
    let mut chars = value.chars().peekable();
    let quote = chars.next().expect("quoted value starts with a quote");
    let mut result = String::new();
    while let Some(ch) = chars.next() {
        if ch == quote {
            let tail: String = chars.collect();
            if !tail.trim().is_empty() && !tail.trim_start().starts_with('#') {
                return Err("引号后存在非注释内容".to_owned());
            }
            return Ok(Some(result));
        }
        if ch == '\\' {
            let escaped = match chars.peek().copied() {
                Some('\\') => Some('\\'),
                Some(next) if next == quote => Some(next),
                Some('\'') if quote == '"' => Some('\''),
                Some('n') if quote == '"' => Some('\n'),
                Some('r') if quote == '"' => Some('\r'),
                Some('t') if quote == '"' => Some('\t'),
                Some('b') if quote == '"' => Some('\u{8}'),
                Some('f') if quote == '"' => Some('\u{c}'),
                Some('v') if quote == '"' => Some('\u{b}'),
                Some('a') if quote == '"' => Some('\u{7}'),
                _ => None,
            };
            if let Some(escaped) = escaped {
                chars.next();
                result.push(escaped);
                continue;
            }
        }
        result.push(ch);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_managed_values_and_retains_other_entries() {
        let original = "# comment\nBITE_ID='old'\nPLATFORMS='[\n  {\"name\":\"示例\"}\n]'\nTOKEN='${UNCHANGED}'\n";
        let mut env = EnvFile::parse(original).unwrap();
        assert_eq!(env.get("PLATFORMS"), Some("[\n  {\"name\":\"示例\"}\n]"));
        env.set("BITE_ID", "A'B\\C");
        let output = env.render();
        assert!(output.contains(original.split_once("PLATFORMS").unwrap().1));
        assert_eq!(
            EnvFile::parse(&output).unwrap().get("BITE_ID"),
            Some("A'B\\C")
        );
        assert!(EnvFile::parse("BROKEN='missing").is_err());
    }

    #[test]
    fn orders_existing_daily_fields_and_keeps_custom_entries_with_comments() {
        let mut env = EnvFile::parse(concat!(
            "# 客户配置\n",
            "PLATFORMS='[]'\n",
            "CUSTOM_DIR='D:\\cookie'\n",
            "# Cookie 目录可从自定义目录读取\n",
            "COOKIE_DIR='${CUSTOM_DIR}'\n",
            "DAILY_TASKS='[\n  {\"card_id\":101}\n]'\n",
            "TARGET_DATE=\n",
            "WORKER_COUNT=3\n",
            "BITE_ID=fixture\n",
            "GC_PAGE_URL_MARKERS='[]'\n",
        ))
        .unwrap();
        env.order_daily();
        // Moving the custom directory after its consumer would change dotenv interpolation.
        assert!(env.render().starts_with("# 客户配置\nPLATFORMS="));

        env.set("COOKIE_DIR", "D:\\cookie");
        env.order_daily();
        let ordered = env.render();
        assert_eq!(
            ordered,
            concat!(
                "# 客户配置\n",
                "BITE_ID=fixture\n",
                "GC_PAGE_URL_MARKERS='[]'\n",
                "WORKER_COUNT=3\n",
                "TARGET_DATE=\n",
                "# Cookie 目录可从自定义目录读取\n",
                "COOKIE_DIR='D:\\\\cookie'\n",
                "CUSTOM_DIR='D:\\cookie'\n",
                "DAILY_TASKS='[\n  {\"card_id\":101}\n]'\n",
                "PLATFORMS='[]'\n",
            )
        );
        env.order_daily();
        assert_eq!(env.render(), ordered);
    }
}
