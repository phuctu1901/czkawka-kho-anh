use std::{path::PathBuf, thread};

use czkawka_core::{
    common::{
        consts::DEFAULT_THREAD_SIZE,
        format_time, split_path, split_path_compare,
        tool_data::CommonData,
        traits::{ResultEntry, Search},
    },
    tools::{
        photo_organizer,
        photo_organizer::{
            OrganizeEntry, PhotoOrganizer, PhotoOrganizerParameters, PlannedAction,
            date::{DateSource, TakenDate},
        },
    },
};
use humansize::{BINARY, format_size};
use rayon::prelude::*;
use slint::{SharedString, Weak};

use crate::{
    ActiveTab, MainWindow,
    common::{MAX_INT_DATA_PHOTO_ORGANIZER, MAX_STR_DATA_PHOTO_ORGANIZER, split_u64_into_i32s},
    connect_scan::{
        MessagesData, PlainRow, RowContent, ScanData, finish_scan, flat_rows, get_text_messages,
        reset_selection_at_end, rows_into_model, set_common_settings, set_tab_info_text,
    },
    flk,
};

pub(crate) fn scan_photo_organizer(a: Weak<MainWindow>, sd: ScanData) {
    thread::Builder::new()
        .stack_size(DEFAULT_THREAD_SIZE)
        .spawn(move || {
            let settings = &sd.custom_settings.photo_organizer;
            let mut params = PhotoOrganizerParameters::new(PathBuf::from(&settings.output_folder));
            params.layout = settings.folder_layout();
            params.include_videos = settings.include_videos;
            params.use_modification_time = settings.use_modification_time;
            params.undated_folder_name = flk!("photo_organizer_undated_folder");

            let mut tool = PhotoOrganizer::new(params);
            set_common_settings(&mut tool, &sd.custom_settings);

            tool.search(&sd.stop_flag, Some(&sd.progress_sender));

            let mut vector = tool.get_entries().clone();
            let (critical, messages) = get_text_messages(&tool);

            vector.par_sort_unstable_by(|a, b| split_path_compare(a.path.as_path(), b.path.as_path()));

            let info = tool.get_information();
            let stopped_search = tool.get_stopped_search();
            sd.shared_models
                .lock()
                .expect("Mutex poisoned")
                .shared_photo_organizer_state = Some(tool);

            let messages_data = MessagesData { critical, messages };

            let rows = flat_rows(vector, prepare_data_model_photo_organizer);
            a.upgrade_in_event_loop(move |app| {
                write_photo_organizer_results(&app, rows, messages_data, info, sd, stopped_search);
            })
        })
        .expect("Cannot start thread - not much we can do here");
}

fn write_photo_organizer_results(
    app: &MainWindow,
    rows: Vec<PlainRow>,
    messages_data: MessagesData,
    info: photo_organizer::Info,
    sd: ScanData,
    stopped_search: bool,
) {
    let scanning_time_str = format_time(info.scanning_time);

    app.set_photo_organizer_model(rows_into_model(rows));
    if let Some(critical) = messages_data.critical {
        finish_scan(app, ActiveTab::PhotoOrganizer, critical.into());
    } else {
        if !stopped_search && sd.basic_settings.play_audio_on_scan_completion {
            sd.audio_player.play_scan_completed();
        }
        let result_message = flk!(
            "rust_found_photo_organizer",
            items_found = info.number_of_files_to_move,
            undated = info.number_of_undated_files,
            already = info.number_of_files_already_at_target,
            time = scanning_time_str
        );
        if !stopped_search && sd.basic_settings.show_notification_on_scan_completion {
            crate::notification_manager::send_scan_completed_notification("Photo Organizer", &result_message);
        }
        finish_scan(app, ActiveTab::PhotoOrganizer, result_message.into());
    }
    set_tab_info_text(app, ActiveTab::PhotoOrganizer, messages_data.messages);
    reset_selection_at_end(app, ActiveTab::PhotoOrganizer);
}

fn format_taken_date(taken: Option<TakenDate>) -> String {
    match taken {
        Some(TakenDate {
            year,
            month: Some(month),
            day: Some(day),
        }) => format!("{year:04}-{month:02}-{day:02}"),
        Some(TakenDate {
            year,
            month: Some(month),
            ..
        }) => format!("{year:04}-{month:02}"),
        Some(TakenDate { year, .. }) => format!("{year:04}"),
        None => String::new(),
    }
}

fn translate_date_source(source: Option<DateSource>) -> String {
    match source {
        Some(DateSource::Exif) => flk!("photo_organizer_source_exif"),
        Some(DateSource::FileName) => flk!("photo_organizer_source_file_name"),
        Some(DateSource::FolderName) => flk!("photo_organizer_source_folder_name"),
        Some(DateSource::ModificationTime) => flk!("photo_organizer_source_modification_time"),
        None => flk!("photo_organizer_source_no_date"),
    }
}

fn prepare_data_model_photo_organizer(fe: OrganizeEntry) -> RowContent {
    let (directory, file) = split_path(&fe.path);
    let already_at_target = fe.action == PlannedAction::AlreadyAtTarget;
    let mut date_source = translate_date_source(fe.date_source);
    if already_at_target {
        date_source = format!("{date_source} ({})", flk!("photo_organizer_already_in_library"));
    }
    let data_model_str_arr: [SharedString; MAX_STR_DATA_PHOTO_ORGANIZER] = [
        file.into(),
        directory.into(),
        format_taken_date(fe.taken).into(),
        date_source.into(),
        fe.target.to_string_lossy().to_string().into(),
        format_size(fe.size, BINARY).into(),
    ];
    let data_model_str = data_model_str_arr.to_vec();
    let modification_split = split_u64_into_i32s(fe.get_modified_date());
    let size_split = split_u64_into_i32s(fe.size);
    let data_model_int_arr: [i32; MAX_INT_DATA_PHOTO_ORGANIZER] = [
        modification_split.0,
        modification_split.1,
        size_split.0,
        size_split.1,
        i32::from(already_at_target),
    ];
    let data_model_int = data_model_int_arr.to_vec();
    (data_model_str, data_model_int)
}

#[cfg(test)]
mod tests {
    use czkawka_core::tools::photo_organizer::date::TakenDate;

    use super::format_taken_date;

    #[test]
    fn taken_date_shows_only_known_parts() {
        let full = TakenDate {
            year: 2016,
            month: Some(2),
            day: Some(9),
        };
        let month = TakenDate { day: None, ..full };
        let year = TakenDate { month: None, ..month };
        assert_eq!(format_taken_date(Some(full)), "2016-02-09");
        assert_eq!(format_taken_date(Some(month)), "2016-02");
        assert_eq!(format_taken_date(Some(year)), "2016");
        assert_eq!(format_taken_date(None), "");
    }
}
