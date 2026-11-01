//! Canvas shortcuts stay separate from plugin actions and global hotkey registration.
use crate::{Result, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

pub const DEFINITIONS: [(&str, &str, &str); 2] = [
    ("replay_previous", "回溯上一张截图", ","),
    ("replay_next", "前进下一张截图", "."),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureKeys {
    pub previous: String,
    pub next: String,
}
impl Default for CaptureKeys {
    fn default() -> Self {
        Self {
            previous: ",".into(),
            next: ".".into(),
        }
    }
}
impl CaptureKeys {
    pub fn from_overrides(values: &BTreeMap<String, String>) -> Self {
        Self {
            previous: values
                .get("capture:replay_previous")
                .cloned()
                .unwrap_or_else(|| ",".into()),
            next: values
                .get("capture:replay_next")
                .cloned()
                .unwrap_or_else(|| ".".into()),
        }
    }
    pub fn load(root: &Path) -> Self {
        let keys: Self = read_json(&root.join("shortcuts.json")).unwrap_or_default();
        if keys.validate().is_ok() {
            keys
        } else {
            Self::default()
        }
    }
    pub fn store(&self, root: &Path) -> Result<()> {
        self.validate()?;
        write_json(&root.join("shortcuts.json"), self)
    }
    pub fn validate(&self) -> Result<()> {
        for value in [&self.previous, &self.next] {
            if !value.is_empty() && parse(value).is_none() {
                return Err("请使用 F1–F24、逗号、句号，或带修饰键的字母、数字、Space".into());
            }
            if let Some((mods, key)) = parse(value)
                && mods & 2 != 0
                && b"ACSTVYZ".contains(&(key as u8))
            {
                return Err("与截图已有的编辑快捷键冲突，请换一个按键".into());
            }
        }
        if let Some(previous) = parse(&self.previous)
            && Some(previous) == parse(&self.next)
        {
            return Err("上一张与下一张不能使用相同快捷键".into());
        }
        Ok(())
    }
    pub fn direction(&self, mods: u32, key: u32) -> Option<bool> {
        if parse(&self.previous) == Some((mods, key)) {
            Some(true)
        } else if parse(&self.next) == Some((mods, key)) {
            Some(false)
        } else {
            None
        }
    }
}
pub fn function_key(value: &str) -> Option<u32> {
    let number = value
        .strip_prefix('F')
        .or_else(|| value.strip_prefix('f'))?
        .parse::<u32>()
        .ok()?;
    (1..=24).contains(&number).then_some(0x6f + number)
}

pub fn parse(value: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut key = None;
    for part in value.split('+') {
        let bit = match part.to_ascii_lowercase().as_str() {
            "alt" => 1,
            "ctrl" | "control" => 2,
            "shift" => 4,
            "win" => 8,
            _ => 0,
        };
        if bit != 0 {
            if mods & bit != 0 {
                return None;
            }
            mods |= bit;
        } else {
            let value = match part {
                "," | "，" => 0xbc,
                "." | "。" => 0xbe,
                "Space" | "space" => 32,
                s if function_key(s).is_some() => function_key(s)?,
                s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                    s.as_bytes()[0].to_ascii_uppercase() as u32
                }
                _ => return None,
            };
            if key.replace(value).is_some() {
                return None;
            }
        }
    }
    let key = key?;
    (mods != 0 || [0xbc, 0xbe].contains(&key) || (0x70..=0x87).contains(&key))
        .then_some((mods, key))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_shortcuts_accept_punctuation_and_validate_conflicts_without_global_registration() {
        let defaults = CaptureKeys::default();
        assert_eq!(defaults.direction(0, 0xbc), Some(true));
        assert_eq!(defaults.direction(4, 0xbc), None);
        let mut keys = CaptureKeys {
            previous: "Ctrl+Alt+7".into(),
            next: String::new(),
        };
        assert!(keys.validate().is_ok());
        assert_eq!(keys.direction(3, 55), Some(true));
        assert_eq!(keys.direction(0, 0xbe), None);
        keys.next = "Alt+Ctrl+7".into();
        assert!(keys.validate().is_err());
        keys.previous = "Ctrl+C".into();
        keys.next = "".into();
        assert!(keys.validate().is_err());
        for invalid in ["A", "Ctrl+", "Ctrl+Ctrl+7", "Ctrl+7+8", "Esc"] {
            assert!(parse(invalid).is_none());
        }
    }
}
