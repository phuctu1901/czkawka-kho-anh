use std::{
    io::prelude::*,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

use crossbeam_channel::Sender;
use fun_time::fun_time;

use crate::{
    common::{
        model::WorkContinueStatus,
        progress_data::ProgressData,
        tool_data::{CommonData, CommonToolData},
        traits::{AllTraits, DebugPrint, DeletingItems, PrintResults, Search},
    },
    tools::photo_organizer::{Info, PhotoOrganizer, PhotoOrganizerParameters, PlannedAction, core},
};

impl AllTraits for PhotoOrganizer {}

impl Search for PhotoOrganizer {
    #[fun_time(message = "plan_photo_organization", level = "info")]
    fn search(&mut self, stop_flag: &Arc<AtomicBool>, progress_sender: Option<&Sender<ProgressData>>) {
        let start_time = Instant::now();

        let () = (|| {
            let extensions = core::wanted_extensions(self.params.include_videos);
            if self.prepare_items(Some(&extensions)).is_err() {
                return;
            }
            if core::search(self, stop_flag, progress_sender) == WorkContinueStatus::Stop {
                self.common_data.stopped_search = true;
            }
        })();

        self.information.scanning_time = start_time.elapsed();
        if !self.common_data.stopped_search {
            self.debug_print();
        }
    }
}

/// Scanning only plans; files are changed through `apply::organize_files`.
impl DeletingItems for PhotoOrganizer {
    fn delete_files(&mut self, _: &Arc<AtomicBool>, _: Option<&Sender<ProgressData>>) -> WorkContinueStatus {
        WorkContinueStatus::Continue
    }
}

impl PrintResults for PhotoOrganizer {
    fn write_results<T: Write>(&self, writer: &mut T) -> std::io::Result<()> {
        self.write_base_search_paths(writer)?;
        writeln!(
            writer,
            "Planned {} files to organize ({} without a date), {} already at the target.\n",
            self.information.number_of_files_to_move,
            self.information.number_of_undated_files,
            self.information.number_of_files_already_at_target
        )?;
        for entry in &self.entries {
            let action = match entry.action {
                PlannedAction::Transfer => "->",
                PlannedAction::AlreadyAtTarget => "== (already there)",
            };
            let source = entry
                .date_source
                .map_or_else(|| "no date".to_string(), |s| format!("{s:?}"));
            writeln!(
                writer,
                "\"{}\" {action} \"{}\" [{source}]",
                entry.path.to_string_lossy(),
                entry.target.to_string_lossy()
            )?;
        }
        Ok(())
    }

    fn save_results_to_file_as_json(&self, file_name: &str, pretty_print: bool) -> std::io::Result<()> {
        self.save_results_to_file_as_json_internal(file_name, &self.entries, pretty_print)
    }
}

impl CommonData for PhotoOrganizer {
    type Info = Info;
    type Parameters = PhotoOrganizerParameters;

    fn get_information(&self) -> Self::Info {
        self.information
    }
    fn get_params(&self) -> Self::Parameters {
        self.params.clone()
    }
    fn get_cd(&self) -> &CommonToolData {
        &self.common_data
    }
    fn get_cd_mut(&mut self) -> &mut CommonToolData {
        &mut self.common_data
    }
    fn found_any_items(&self) -> bool {
        !self.entries.is_empty()
    }
}

impl DebugPrint for PhotoOrganizer {
    fn debug_print(&self) {
        if !cfg!(debug_assertions) || cfg!(test) {
            return;
        }
        self.debug_print_common();
    }
}
