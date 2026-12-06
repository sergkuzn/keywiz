//! Configuration editor: edit bindings, load/save/export TOML.
//!
//! The editor works on string buffers ([`Form`]) so half-typed hotkeys don't
//! get lost; they are parsed and validated only on save.

use std::path::Path;

use eframe::egui;
use keywiz_core::config::{
    ConvertBinding, General, InsertMethod, InvertCaseBinding, SymbolBinding,
};
use keywiz_core::{Config, ConfigError, Hotkey};

const TERMINAL_HINT: &str = "Copy/paste with Ctrl+Shift+C/V (terminals)";

/// Open the editor window for the config at `path` (created on first save).
pub fn run(path: &Path) -> anyhow::Result<()> {
    let editor = ConfigEditor::open(path);
    eframe::run_native(
        "keywiz settings",
        eframe::NativeOptions::default(),
        Box::new(|_cc| Ok(Box::new(editor))),
    )
    .map_err(|e| anyhow::anyhow!("UI failed: {e}"))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SymbolRow {
    pub hotkey: String,
    pub text: String,
    pub terminal: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConvertRow {
    pub hotkey: String,
    /// Comma-separated, e.g. `us, ru`.
    pub layouts: String,
    pub switch_layout: bool,
    pub terminal: bool,
}

/// Editable form state, convertible to and from [`Config`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Form {
    pub general: General,
    pub symbols: Vec<SymbolRow>,
    pub converts: Vec<ConvertRow>,
    pub invert_case: String,
    pub invert_case_terminal: bool,
}

impl Form {
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        Self {
            general: config.general.clone(),
            symbols: config
                .symbols
                .iter()
                .map(|s| SymbolRow {
                    hotkey: s.hotkey.to_string(),
                    text: s.text.clone(),
                    terminal: s.terminal,
                })
                .collect(),
            converts: config
                .converts
                .iter()
                .map(|c| ConvertRow {
                    hotkey: c.hotkey.to_string(),
                    layouts: c.layouts.join(", "),
                    switch_layout: c.switch_layout,
                    terminal: c.terminal,
                })
                .collect(),
            invert_case: config
                .invert_case
                .as_ref()
                .map(|i| i.hotkey.to_string())
                .unwrap_or_default(),
            invert_case_terminal: config.invert_case.as_ref().is_some_and(|i| i.terminal),
        }
    }

    /// Parse every field; on failure return all problems at once.
    pub fn to_config(&self) -> Result<Config, Vec<String>> {
        let mut errors = Vec::new();
        let mut hotkey = |s: &str, what: &str| -> Option<Hotkey> {
            s.parse().map_err(|e| errors.push(format!("{what}: {e}"))).ok()
        };

        let symbols: Vec<_> = self
            .symbols
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let hotkey = hotkey(&row.hotkey, &format!("symbol #{}", i + 1))?;
                Some(SymbolBinding { hotkey, text: row.text.clone(), terminal: row.terminal })
            })
            .collect();
        let converts: Vec<_> = self
            .converts
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let hotkey = hotkey(&row.hotkey, &format!("convert #{}", i + 1))?;
                let layouts = row
                    .layouts
                    .split(',')
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .collect();
                Some(ConvertBinding {
                    hotkey,
                    layouts,
                    switch_layout: row.switch_layout,
                    terminal: row.terminal,
                })
            })
            .collect();
        let invert_case = match self.invert_case.trim() {
            "" => None,
            s => hotkey(s, "invert case")
                .map(|hotkey| InvertCaseBinding { hotkey, terminal: self.invert_case_terminal }),
        };

        if !errors.is_empty() {
            return Err(errors);
        }
        let config = Config { general: self.general.clone(), symbols, converts, invert_case };
        match config.validate() {
            Ok(()) => Ok(config),
            Err(ConfigError::Invalid(issues)) => Err(issues),
            Err(e) => Err(vec![e.to_string()]),
        }
    }
}

struct ConfigEditor {
    path: String,
    form: Form,
    status: Result<String, Vec<String>>,
}

impl ConfigEditor {
    fn open(path: &Path) -> Self {
        let mut editor = Self {
            path: path.display().to_string(),
            form: Form::default(),
            status: Ok(String::new()),
        };
        if path.exists() {
            editor.load();
        } else {
            editor.status =
                Ok(format!("{} does not exist yet; it is created on save", editor.path));
        }
        editor
    }

    fn load(&mut self) {
        match Config::load(self.path.as_ref()) {
            Ok(config) => {
                self.form = Form::from_config(&config);
                self.status = Ok(format!("Loaded {}", self.path));
            }
            Err(e) => self.status = Err(vec![e.to_string()]),
        }
    }

    fn save(&mut self) {
        self.status = self.form.to_config().and_then(|config| {
            config.save(self.path.as_ref()).map_err(|e| vec![e.to_string()])?;
            // TODO(phase 5): tell the running agent to reload.
            Ok(format!("Saved {}", self.path))
        });
    }

    fn file_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Config file:");
            ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(400.0));
            if ui.button("Load").clicked() {
                self.load();
            }
            // Save to another path = export. TODO(phase 5): native file dialog (rfd).
            if ui.button("Save").clicked() {
                self.save();
            }
        });
        match &self.status {
            Ok(msg) => {
                ui.label(msg);
            }
            Err(errors) => {
                for e in errors {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            }
        }
    }

    fn general(&mut self, ui: &mut egui::Ui) {
        ui.heading("General");
        let method = &mut self.form.general.insert_method;
        egui::ComboBox::from_label("Insert method").selected_text(format!("{method:?}")).show_ui(
            ui,
            |ui| {
                ui.selectable_value(method, InsertMethod::Clipboard, "Clipboard");
                ui.selectable_value(method, InsertMethod::UnicodeInput, "UnicodeInput");
            },
        );
        ui.checkbox(
            &mut self.form.general.convert_last_word_fallback,
            "Convert last word when nothing is selected",
        );
    }

    fn symbols(&mut self, ui: &mut egui::Ui) {
        ui.heading("Symbols");
        let mut remove = None;
        egui::Grid::new("symbols").striped(true).show(ui, |ui| {
            ui.strong("Hotkey");
            ui.strong("Text");
            ui.strong("Terminal").on_hover_text(TERMINAL_HINT);
            ui.end_row();
            for (i, row) in self.form.symbols.iter_mut().enumerate() {
                // TODO(phase 5): "record" button that captures the next key press.
                ui.text_edit_singleline(&mut row.hotkey);
                ui.text_edit_singleline(&mut row.text);
                ui.checkbox(&mut row.terminal, "");
                if ui.button("✖").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.form.symbols.remove(i);
        }
        if ui.button("Add symbol").clicked() {
            self.form.symbols.push(SymbolRow::default());
        }
    }

    fn converts(&mut self, ui: &mut egui::Ui) {
        ui.heading("Layout conversion");
        let mut remove = None;
        egui::Grid::new("converts").striped(true).show(ui, |ui| {
            ui.strong("Hotkey");
            ui.strong("Layouts (comma-separated)");
            ui.strong("Switch layout");
            ui.strong("Terminal").on_hover_text(TERMINAL_HINT);
            ui.end_row();
            for (i, row) in self.form.converts.iter_mut().enumerate() {
                ui.text_edit_singleline(&mut row.hotkey);
                ui.text_edit_singleline(&mut row.layouts);
                ui.checkbox(&mut row.switch_layout, "");
                ui.checkbox(&mut row.terminal, "");
                if ui.button("✖").clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.form.converts.remove(i);
        }
        if ui.button("Add conversion").clicked() {
            self.form.converts.push(ConvertRow { switch_layout: true, ..ConvertRow::default() });
        }
    }

    fn invert_case(&mut self, ui: &mut egui::Ui) {
        ui.heading("Case inversion");
        ui.horizontal(|ui| {
            ui.label("Hotkey (empty = off):");
            ui.text_edit_singleline(&mut self.form.invert_case);
            ui.checkbox(&mut self.form.invert_case_terminal, "Terminal")
                .on_hover_text(TERMINAL_HINT);
        });
    }
}

impl eframe::App for ConfigEditor {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            self.file_bar(ui);
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.general(ui);
                ui.separator();
                self.symbols(ui);
                ui.separator();
                self.converts(ui);
                ui.separator();
                self.invert_case(ui);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use keywiz_core::config::EXAMPLE_TOML;

    use super::*;

    #[test]
    fn form_round_trips_config() {
        let config = Config::from_toml_str(EXAMPLE_TOML).unwrap();
        assert_eq!(Form::from_config(&config).to_config().unwrap(), config);
    }

    #[test]
    fn collects_all_errors() {
        let form = Form {
            symbols: vec![SymbolRow { hotkey: "Alt+".into(), text: "x".into(), terminal: false }],
            converts: vec![ConvertRow {
                hotkey: "Nope+a".into(),
                layouts: "us".into(),
                switch_layout: true,
                terminal: true,
            }],
            ..Form::default()
        };
        assert_eq!(form.to_config().unwrap_err().len(), 2);
    }

    #[test]
    fn terminal_flags_round_trip() {
        let mut config = Config::from_toml_str(EXAMPLE_TOML).unwrap();
        config.symbols[0].terminal = true;
        config.converts[1].terminal = true;
        config.invert_case.as_mut().unwrap().terminal = true;
        assert_eq!(Form::from_config(&config).to_config().unwrap(), config);
    }

    #[test]
    fn empty_invert_case_means_off() {
        let config = Form::default().to_config().unwrap();
        assert!(config.invert_case.is_none());
    }
}
