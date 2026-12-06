//! TOML configuration: symbol mappings, layout conversion and case inversion bindings.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::key::Hotkey;

/// Example config shipped with the project; also used by `keywiz default-config`.
pub const EXAMPLE_TOML: &str = include_str!("../../../config/example.toml");

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub general: General,
    #[serde(default, rename = "symbol", skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<SymbolBinding>,
    #[serde(default, rename = "convert", skip_serializing_if = "Vec::is_empty")]
    pub converts: Vec<ConvertBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invert_case: Option<InvertCaseBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct General {
    #[serde(default)]
    pub insert_method: InsertMethod,
    /// With nothing selected, conversion hotkeys convert the last typed word.
    #[serde(default = "default_true")]
    pub convert_last_word_fallback: bool,
}

impl Default for General {
    fn default() -> Self {
        Self { insert_method: InsertMethod::default(), convert_last_word_fallback: true }
    }
}

/// How text that is not on the current layout gets typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InsertMethod {
    /// Put the text on the clipboard, press Ctrl+V, restore the clipboard.
    #[default]
    Clipboard,
    /// GTK/IBus Unicode entry: Ctrl+Shift+U, hex code, Space.
    UnicodeInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolBinding {
    pub hotkey: Hotkey,
    pub text: String,
    /// Copy/paste with Ctrl+Shift+C/V, as terminals expect.
    #[serde(default, skip_serializing_if = "is_false")]
    pub terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConvertBinding {
    pub hotkey: Hotkey,
    /// Two layouts: toggle between them. More: cycle in this order.
    pub layouts: Vec<String>,
    /// Also switch the active system layout to the target layout.
    #[serde(default = "default_true")]
    pub switch_layout: bool,
    /// Copy/paste with Ctrl+Shift+C/V, as terminals expect.
    #[serde(default, skip_serializing_if = "is_false")]
    pub terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvertCaseBinding {
    pub hotkey: Hotkey,
    /// Copy/paste with Ctrl+Shift+C/V, as terminals expect.
    #[serde(default, skip_serializing_if = "is_false")]
    pub terminal: bool,
}

fn default_true() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature
fn is_false(b: &bool) -> bool {
    !b
}

/// What happens when a hotkey fires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    InsertText(String),
    Convert { layouts: Vec<String>, switch_layout: bool },
    InvertCase,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub hotkey: Hotkey,
    pub action: Action,
    /// Copy/paste with Ctrl+Shift+C/V instead of Ctrl+C/V.
    pub terminal: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot access {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("invalid TOML: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("cannot serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("invalid config:\n  - {}", .0.join("\n  - "))]
    Invalid(Vec<String>),
}

impl Config {
    /// Parse and validate.
    pub fn from_toml_str(s: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(s)?;
        config.validate()?;
        Ok(config)
    }

    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let s = std::fs::read_to_string(path)
            .map_err(|source| ConfigError::Io { path: path.to_owned(), source })?;
        Self::from_toml_str(&s)
    }

    /// Validate, then write.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        let io_err = |source| ConfigError::Io { path: path.to_owned(), source };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io_err)?;
        }
        std::fs::write(path, self.to_toml_string()?).map_err(io_err)
    }

    /// All bindings in a stable order; the index is what the input service reports.
    #[must_use]
    pub fn bindings(&self) -> Vec<Binding> {
        let symbols = self.symbols.iter().map(|s| Binding {
            hotkey: s.hotkey,
            action: Action::InsertText(s.text.clone()),
            terminal: s.terminal,
        });
        let converts = self.converts.iter().map(|c| Binding {
            hotkey: c.hotkey,
            action: Action::Convert { layouts: c.layouts.clone(), switch_layout: c.switch_layout },
            terminal: c.terminal,
        });
        let invert = self.invert_case.iter().map(|i| Binding {
            hotkey: i.hotkey,
            action: Action::InvertCase,
            terminal: i.terminal,
        });
        symbols.chain(converts).chain(invert).collect()
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut issues = Vec::new();

        let mut seen = HashSet::new();
        for binding in self.bindings() {
            let hk = binding.hotkey;
            if !seen.insert(hk) {
                issues.push(format!("hotkey {hk} is bound more than once"));
            }
            if !hk.is_capture_safe() {
                issues.push(format!(
                    "hotkey {hk} needs Ctrl, Alt or Super (or an F-/navigation key)"
                ));
            }
        }
        for s in &self.symbols {
            if s.text.is_empty() {
                issues.push(format!("symbol {} has empty text", s.hotkey));
            }
        }
        for c in &self.converts {
            if c.layouts.len() < 2 {
                issues.push(format!("convert {} needs at least two layouts", c.hotkey));
            }
            let unique: HashSet<_> = c.layouts.iter().collect();
            if unique.len() != c.layouts.len() {
                issues.push(format!("convert {} lists a layout twice", c.hotkey));
            }
        }

        if issues.is_empty() { Ok(()) } else { Err(ConfigError::Invalid(issues)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_config_is_valid() {
        let config = Config::from_toml_str(EXAMPLE_TOML).unwrap();
        assert_ne!(config.symbols.len(), 0);
        assert_ne!(config.converts.len(), 0);
        assert!(config.invert_case.is_some());
    }

    #[test]
    fn serialization_round_trips() {
        let config = Config::from_toml_str(EXAMPLE_TOML).unwrap();
        let again = Config::from_toml_str(&config.to_toml_string().unwrap()).unwrap();
        assert_eq!(config, again);
    }

    #[test]
    fn empty_config_uses_defaults() {
        let config = Config::from_toml_str("").unwrap();
        assert_eq!(config, Config::default());
        assert!(config.general.convert_last_word_fallback);
    }

    #[test]
    fn bindings_keep_order() {
        let config = Config::from_toml_str(
            r#"
            [[symbol]]
            hotkey = "Alt+a"
            text = "ä"

            [[convert]]
            hotkey = "Alt+End"
            layouts = ["us", "ru"]

            [invert_case]
            hotkey = "Alt+Insert"
            "#,
        )
        .unwrap();
        let actions: Vec<_> = config.bindings().into_iter().map(|b| b.action).collect();
        assert_eq!(
            actions,
            [
                Action::InsertText("ä".into()),
                Action::Convert { layouts: vec!["us".into(), "ru".into()], switch_layout: true },
                Action::InvertCase,
            ]
        );
    }

    #[test]
    fn terminal_flag_defaults_off_and_is_omitted() {
        let config = Config::from_toml_str(
            "[[symbol]]\nhotkey = \"Alt+a\"\ntext = \"ä\"\n\n[invert_case]\nhotkey = \"Alt+Insert\"\nterminal = true",
        )
        .unwrap();
        let terminal: Vec<_> = config.bindings().iter().map(|b| b.terminal).collect();
        assert_eq!(terminal, [false, true]);
        let toml = config.to_toml_string().unwrap();
        assert_eq!(toml.matches("terminal").count(), 1, "{toml}");
    }

    #[test]
    fn reports_all_validation_issues() {
        let err = Config::from_toml_str(
            r#"
            [[symbol]]
            hotkey = "Alt+a"
            text = ""

            [[symbol]]
            hotkey = "Alt+a"
            text = "x"

            [[symbol]]
            hotkey = "Shift+q"
            text = "y"

            [[convert]]
            hotkey = "Alt+End"
            layouts = ["us"]
            "#,
        )
        .unwrap_err();
        let ConfigError::Invalid(issues) = err else { panic!("unexpected error: {err}") };
        assert_eq!(issues.len(), 4, "{issues:#?}");
    }

    #[test]
    fn rejects_unknown_fields_and_bad_hotkeys() {
        assert!(matches!(Config::from_toml_str("foo = 1"), Err(ConfigError::Parse(_))));
        let bad = "[[symbol]]\nhotkey = \"Alt+nope\"\ntext = \"x\"";
        assert!(matches!(Config::from_toml_str(bad), Err(ConfigError::Parse(_))));
    }
}
