use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crossbeam_channel::Sender;
use czkawka_core::{
    common::{
        progress_data::{ProgressData, ToolStage},
        tool_data::CommonData,
    },
    helpers::messages::{MessageLimit, Messages},
    tools::photo_organizer::apply::{
        Transfer, TransferMode, journal_len, latest_journal, organize_files, undo_journal,
    },
};
use log::error;
use rfd::FileDialog;
use slint::{ComponentHandle, Weak};

use crate::{
    ActiveTab, Callabler, GuiState, MainWindow, Settings, Translations,
    common::{IntDataPhotoOrganizer, StrDataPhotoOrganizer},
    connect_rfd::{hide_file_dialog_overlay, show_file_dialog_overlay},
    flk,
    model_operations::model_processor::ModelProcessor,
    shared_models::SharedModels,
    simpler_model::{SimplerSingleMainListModel, ToSimplerVec},
};

pub(crate) fn connect_organize_photos(
    app: &MainWindow,
    progress_sender: Sender<ProgressData>,
    stop_flag: Arc<AtomicBool>,
    shared_models: Arc<Mutex<SharedModels>>,
) {
    let a = app.as_weak();
    let organize_stop_flag = Arc::clone(&stop_flag);
    app.global::<Callabler>().on_organize_photos(move || {
        let app = a.upgrade().expect("Failed to upgrade app :(");
        let output_folder = shared_models
            .lock()
            .expect("Mutex poisoned")
            .shared_photo_organizer_state
            .as_ref()
            .expect("Organize button is enabled only after a Photo Organizer scan")
            .get_params()
            .output_folder;
        let mode = if app.global::<Settings>().get_photo_organizer_sub_copy_mode() {
            TransferMode::Copy
        } else {
            TransferMode::Move
        };
        let rows = ActiveTab::PhotoOrganizer
            .get_tool_model(&app)
            .to_simpler_enumerated_vec();
        organize_rows(
            app.as_weak(),
            rows,
            mode,
            output_folder,
            progress_sender.clone(),
            Arc::clone(&organize_stop_flag),
        );
    });

    let a = app.as_weak();
    app.global::<Callabler>().on_undo_organize_photos(move |journal| {
        let app = a.upgrade().expect("Failed to upgrade app :(");
        undo_organize(&app, PathBuf::from(journal.as_str()), Arc::clone(&stop_flag));
    });

    let a = app.as_weak();
    app.global::<Callabler>()
        .on_choose_photo_organizer_output_folder(move || {
            let app = a.upgrade().expect("Failed to upgrade app :(");
            show_file_dialog_overlay(&app);
            let weak = a.clone();
            thread::spawn(move || {
                let folder = FileDialog::new().pick_folder();
                hide_file_dialog_overlay(&weak);
                if let Some(folder) = folder {
                    let folder = folder.to_string_lossy().to_string();
                    weak.upgrade_in_event_loop(move |app| {
                        app.global::<Settings>()
                            .set_photo_organizer_sub_output_folder(folder.into());
                    })
                    .expect("Failed to set output folder");
                }
            });
        });
}

/// Sets the confirmation text; `false` when nothing selected can be organized.
pub(crate) fn prepare_organize_confirmation(app: &MainWindow) -> bool {
    let rows = ActiveTab::PhotoOrganizer
        .get_tool_model(app)
        .to_simpler_enumerated_vec();
    let transfers = collect_transfers(&rows).len();
    if transfers == 0 {
        app.set_text_summary_text(flk!("rust_no_photos_organized").into());
        return false;
    }
    let text = format!(
        "{}\n{}",
        flk!("rust_organize_confirmation"),
        flk!("rust_organize_confirmation_number", items = transfers)
    );
    app.global::<Translations>().set_organize_confirmation_text(text.into());
    true
}

/// Finds the journal of the last organize run in the output folder and sets the confirmation text.
pub(crate) fn prepare_undo_confirmation(app: &MainWindow) -> Option<PathBuf> {
    let output_folder = app.global::<Settings>().get_photo_organizer_sub_output_folder();
    let output_folder = output_folder.trim();
    if output_folder.is_empty() {
        app.set_text_summary_text(flk!("rust_photo_organizer_no_output_folder").into());
        return None;
    }
    let Some(journal) = latest_journal(Path::new(output_folder)) else {
        app.set_text_summary_text(flk!("rust_no_organize_to_undo").into());
        return None;
    };
    let text = format!(
        "{}\n{}",
        flk!("rust_undo_organize_confirmation"),
        flk!("rust_undo_organize_confirmation_number", items = journal_len(&journal))
    );
    app.global::<Translations>()
        .set_undo_organize_confirmation_text(text.into());
    Some(journal)
}

/// Checked rows that still need a transfer, with their row index.
fn collect_transfers(rows: &[(usize, SimplerSingleMainListModel)]) -> Vec<(usize, Transfer)> {
    rows.iter()
        .filter(|(_, row)| {
            row.checked && !row.header_row && row.val_int[IntDataPhotoOrganizer::AlreadyAtTarget as usize] == 0
        })
        .map(|(idx, row)| {
            let source = Path::new(row.val_str[StrDataPhotoOrganizer::Path as usize].as_str())
                .join(row.val_str[StrDataPhotoOrganizer::Name as usize].as_str());
            let target = PathBuf::from(row.val_str[StrDataPhotoOrganizer::Target as usize].as_str());
            (*idx, Transfer { source, target })
        })
        .collect()
}

fn organize_rows(
    weak_app: Weak<MainWindow>,
    rows: Vec<(usize, SimplerSingleMainListModel)>,
    mode: TransferMode,
    output_folder: PathBuf,
    progress_sender: Sender<ProgressData>,
    stop_flag: Arc<AtomicBool>,
) {
    stop_flag.store(false, Ordering::Relaxed);
    weak_app
        .upgrade()
        .expect("Failed to upgrade app :(")
        .set_processing(true);

    thread::spawn(move || {
        let (indexes, transfers): (Vec<usize>, Vec<Transfer>) = collect_transfers(&rows).into_iter().unzip();
        // Targets are planned free, so one that exists already was taken by someone else and is not ours
        let existed_before: Vec<bool> = transfers.iter().map(|t| t.target.exists()).collect();

        let mut progress = ProgressData::new(ToolStage::MovingFiles, transfers.len(), 0);
        send_progress(&progress_sender, progress);
        let report = organize_files(&transfers, mode, &output_folder, &stop_flag);
        progress.entries_checked = report.done + report.errors.len();
        send_progress(&progress_sender, progress);

        let organized: Vec<usize> = indexes
            .into_iter()
            .zip(&transfers)
            .zip(existed_before)
            .filter(|((_, transfer), existed)| !existed && is_transferred(transfer, mode))
            .map(|((idx, _), _)| idx)
            .collect();
        let remaining_rows: Vec<SimplerSingleMainListModel> = rows
            .into_iter()
            .filter(|(idx, _)| organized.binary_search(idx).is_err())
            .map(|(_, row)| row)
            .collect();
        let summary = flk!(
            "rust_organize_summary",
            items = report.done,
            errors = report.errors.len()
        );
        let summary = with_stopped_note(summary, report.stopped);

        weak_app
            .upgrade_in_event_loop(move |app| {
                ModelProcessor::new(ActiveTab::PhotoOrganizer).apply_processing_results(
                    &app,
                    remaining_rows,
                    report.errors,
                    &stop_flag,
                    summary,
                );
            })
            .expect("Failed to update app after organizing");
    });
}

fn is_transferred(transfer: &Transfer, mode: TransferMode) -> bool {
    transfer.target.is_file() && (mode == TransferMode::Copy || !transfer.source.exists())
}

fn undo_organize(app: &MainWindow, journal: PathBuf, stop_flag: Arc<AtomicBool>) {
    app.set_processing(true);
    let weak_app = app.as_weak();
    thread::spawn(move || {
        let report = undo_journal(&journal);
        let summary = flk!(
            "rust_undo_organize_summary",
            items = report.done,
            errors = report.errors.len()
        );
        weak_app
            .upgrade_in_event_loop(move |app| {
                app.global::<GuiState>().set_info_text(
                    Messages::new_from_errors(report.errors)
                        .create_messages_text(MessageLimit::NoLimit)
                        .into(),
                );
                stop_flag.store(false, Ordering::Relaxed);
                app.invoke_processing_ended(summary.into());
            })
            .expect("Failed to update app after undoing organize");
    });
}

fn with_stopped_note(summary: String, stopped: bool) -> String {
    if stopped {
        format!("{summary} {}", flk!("rust_organize_stopped"))
    } else {
        summary
    }
}

fn send_progress(progress_sender: &Sender<ProgressData>, progress: ProgressData) {
    if let Err(e) = progress_sender.send(progress) {
        error!("Failed to send progress data: {e}");
    }
}

#[cfg(test)]
mod tests {
    use slint::SharedString;

    use super::collect_transfers;
    use crate::{common::MAX_INT_DATA_PHOTO_ORGANIZER, simpler_model::SimplerSingleMainListModel};

    fn row(checked: bool, already_at_target: bool) -> SimplerSingleMainListModel {
        let mut val_int = vec![0; MAX_INT_DATA_PHOTO_ORGANIZER];
        val_int[MAX_INT_DATA_PHOTO_ORGANIZER - 1] = i32::from(already_at_target);
        SimplerSingleMainListModel {
            checked,
            filled_header_row: false,
            header_row: false,
            focused_row: false,
            val_int,
            val_str: ["a.jpg", "/in", "2016-02-09", "EXIF", "/lib/2016/02/a.jpg", "1 KiB"]
                .into_iter()
                .map(SharedString::from)
                .collect(),
        }
    }

    #[test]
    fn only_checked_rows_that_need_a_transfer_are_collected() {
        let rows = vec![(0, row(true, false)), (1, row(false, false)), (2, row(true, true))];
        let transfers = collect_transfers(&rows);
        assert_eq!(transfers.len(), 1);
        assert_eq!(transfers[0].0, 0);
        assert_eq!(transfers[0].1.source, std::path::Path::new("/in/a.jpg"));
        assert_eq!(transfers[0].1.target, std::path::Path::new("/lib/2016/02/a.jpg"));
    }
}
