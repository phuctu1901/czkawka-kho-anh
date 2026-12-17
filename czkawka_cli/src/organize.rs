use std::{
    fmt::Write as _,
    sync::{Arc, atomic::AtomicBool},
};

use crossbeam_channel::Sender;
use czkawka_core::{
    common::{progress_data::ProgressData, tool_data::CommonData, traits::Search},
    tools::photo_organizer::{
        FolderLayout, PhotoOrganizer, PhotoOrganizerParameters, PlannedAction,
        apply::{OrganizeReport, Transfer, TransferMode, latest_journal, organize_files, undo_journal},
    },
};

use crate::{
    CliOutput,
    commands::{OrganizeArgs, OrganizeUndoArgs},
    save_and_write_results_to_writer, set_common_settings,
};

pub(crate) fn organize(
    args: OrganizeArgs,
    stop_flag: &Arc<AtomicBool>,
    progress_sender: &Sender<ProgressData>,
) -> CliOutput {
    let OrganizeArgs {
        common_cli_items,
        output_folder,
        layout,
        no_videos,
        use_modification_time,
        undated_folder,
        apply,
        copy,
    } = args;

    let mut params = PhotoOrganizerParameters::new(output_folder.clone());
    params.layout = match layout.as_str() {
        "year" => FolderLayout::Year,
        "year-month-day" => FolderLayout::YearMonthDay,
        _ => FolderLayout::YearMonth,
    };
    params.include_videos = !no_videos;
    params.use_modification_time = use_modification_time;
    params.undated_folder_name = undated_folder;

    let mut tool = PhotoOrganizer::new(params);
    set_common_settings(&mut tool, &common_cli_items, None);
    tool.search(stop_flag, Some(progress_sender));

    let mut output = save_and_write_results_to_writer(&tool, &common_cli_items);
    if apply && !tool.get_stopped_search() {
        let transfers: Vec<Transfer> = tool
            .get_entries()
            .iter()
            .filter(|entry| entry.action == PlannedAction::Transfer)
            .map(|entry| Transfer {
                source: entry.path.clone(),
                target: entry.target.clone(),
            })
            .collect();
        let mode = if copy { TransferMode::Copy } else { TransferMode::Move };
        let report = organize_files(&transfers, mode, &output_folder, stop_flag);
        output.output.push_str(&describe_report("Organized", &report));
    }
    output
}

pub(crate) fn organize_undo(args: OrganizeUndoArgs) -> CliOutput {
    let journal = args
        .journal
        .or_else(|| args.output_folder.as_deref().and_then(latest_journal));
    let output = match journal {
        Some(journal) => describe_report("Reverted", &undo_journal(&journal)),
        None => "No journal to revert. Pass --journal or the --output-folder of a run.\n".to_string(),
    };
    CliOutput {
        found_any_files: false,
        ignored_error_code_on_found: false,
        output,
    }
}

fn describe_report(verb: &str, report: &OrganizeReport) -> String {
    let mut text = format!("\n{verb} {} files.\n", report.done);
    if let Some(journal) = &report.journal {
        let _ = writeln!(text, "Journal: \"{}\"", journal.to_string_lossy());
    }
    if report.stopped {
        text.push_str("Stopped before all files were processed.\n");
    }
    if !report.errors.is_empty() {
        let _ = writeln!(text, "{} errors:", report.errors.len());
        for error in &report.errors {
            let _ = writeln!(text, "  {error}");
        }
    }
    text
}
