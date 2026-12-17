use czkawka_core::tools::photo_organizer::FolderLayout;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{MainWindow, Settings, flk};

/// Config names saved in the preset, in the order of the layout combo box.
const LAYOUTS: [(&str, FolderLayout); 3] = [
    ("year", FolderLayout::Year),
    ("year_month", FolderLayout::YearMonth),
    ("year_month_day", FolderLayout::YearMonthDay),
];
const DEFAULT_LAYOUT_IDX: usize = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoOrganizerSettings {
    #[serde(default)]
    pub output_folder: String,
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default = "ttrue")]
    pub include_videos: bool,
    #[serde(default)]
    pub use_modification_time: bool,
    #[serde(default)]
    pub copy_mode: bool,
}

impl Default for PhotoOrganizerSettings {
    fn default() -> Self {
        serde_json::from_str("{}").expect("Cannot fail creating {} from string")
    }
}

impl PhotoOrganizerSettings {
    pub(crate) fn folder_layout(&self) -> FolderLayout {
        LAYOUTS[layout_idx(&self.layout)].1
    }
}

const fn ttrue() -> bool {
    true
}

fn default_layout() -> String {
    LAYOUTS[DEFAULT_LAYOUT_IDX].0.to_string()
}

fn layout_idx(config_name: &str) -> usize {
    LAYOUTS
        .iter()
        .position(|(name, _)| *name == config_name)
        .unwrap_or(DEFAULT_LAYOUT_IDX)
}

pub(crate) fn translate_photo_organizer_layouts(app: &MainWindow) {
    let names: Vec<SharedString> = [
        flk!("subsettings_photo_organizer_layout_year"),
        flk!("subsettings_photo_organizer_layout_year_month"),
        flk!("subsettings_photo_organizer_layout_year_month_day"),
    ]
    .into_iter()
    .map(SharedString::from)
    .collect();
    app.global::<Settings>()
        .set_photo_organizer_sub_layouts(ModelRc::new(VecModel::from(names)));
}

pub(crate) fn set_photo_organizer_settings_to_gui(app: &MainWindow, custom: &PhotoOrganizerSettings) {
    let settings = app.global::<Settings>();
    settings.set_photo_organizer_sub_output_folder(custom.output_folder.clone().into());
    settings.set_photo_organizer_sub_layout_index(layout_idx(&custom.layout) as i32);
    settings.set_photo_organizer_sub_include_videos(custom.include_videos);
    settings.set_photo_organizer_sub_use_modification_time(custom.use_modification_time);
    settings.set_photo_organizer_sub_copy_mode(custom.copy_mode);
    translate_photo_organizer_layouts(app);
}

pub(crate) fn collect_photo_organizer_settings(app: &MainWindow) -> PhotoOrganizerSettings {
    let settings = app.global::<Settings>();
    let idx = usize::try_from(settings.get_photo_organizer_sub_layout_index())
        .ok()
        .filter(|idx| *idx < LAYOUTS.len())
        .unwrap_or(DEFAULT_LAYOUT_IDX);
    PhotoOrganizerSettings {
        output_folder: settings.get_photo_organizer_sub_output_folder().trim().to_string(),
        layout: LAYOUTS[idx].0.to_string(),
        include_videos: settings.get_photo_organizer_sub_include_videos(),
        use_modification_time: settings.get_photo_organizer_sub_use_modification_time(),
        copy_mode: settings.get_photo_organizer_sub_copy_mode(),
    }
}

#[cfg(test)]
mod tests {
    use czkawka_core::tools::photo_organizer::FolderLayout;

    use super::PhotoOrganizerSettings;

    #[test]
    fn defaults_match_core_defaults() {
        let settings = PhotoOrganizerSettings::default();
        assert_eq!(settings.output_folder, "");
        assert_eq!(settings.folder_layout(), FolderLayout::YearMonth);
        assert!(settings.include_videos);
        assert!(!settings.use_modification_time);
        assert!(!settings.copy_mode);
    }

    #[test]
    fn unknown_layout_falls_back_to_default() {
        let settings = PhotoOrganizerSettings {
            layout: "weekly".to_string(),
            ..PhotoOrganizerSettings::default()
        };
        assert_eq!(settings.folder_layout(), FolderLayout::YearMonth);
    }

    #[test]
    fn settings_survive_json_round_trip() {
        let settings = PhotoOrganizerSettings {
            output_folder: "/photos".to_string(),
            layout: "year_month_day".to_string(),
            include_videos: false,
            use_modification_time: true,
            copy_mode: true,
        };
        let json = serde_json::to_string(&settings).unwrap();
        let restored = serde_json::from_str::<PhotoOrganizerSettings>(&json).unwrap();
        assert_eq!(restored, settings);
        assert_eq!(restored.folder_layout(), FolderLayout::YearMonthDay);
    }
}
