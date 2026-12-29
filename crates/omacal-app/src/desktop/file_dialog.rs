//! Native file open/save dialog helpers backed by GPUI's `prompt_for_paths`
//! and `prompt_for_new_path` (`NSOpenPanel`/`NSSavePanel` on macOS, XDG Portal
//! via `ashpd` on Linux).

use std::path::{Path, PathBuf};

use gpui::{AsyncApp, PathPromptOptions};

use crate::backend::export::EXPORT_DISMISSED;

/// Prompts the user to pick a single `.ics` calendar file.
/// Returns `Ok(None)` when dismissed, or `Ok(Some(path))` when chosen.
pub(crate) async fn pick_ics_file(cx: &mut AsyncApp) -> Result<Option<String>, String> {
    let rx = cx.update(|cx| {
        cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import calendar (.ics)".into()),
        })
    });
    let chosen = rx
        .await
        .map_err(|_| EXPORT_DISMISSED.to_string())?
        .map_err(|e| crate::backend::errors::user_facing(&e))?;
    let Some(mut paths) = chosen else {
        return Ok(None);
    };
    let Some(path) = paths.pop() else {
        return Ok(None);
    };
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Prompts the user for a save destination for an exported `.ics` file.
pub(crate) async fn pick_save_ics_path(
    cx: &mut AsyncApp,
    directory: &Path,
    suggested_name: &str,
) -> Result<Option<PathBuf>, String> {
    let rx = cx.update(|cx| cx.prompt_for_new_path(directory, Some(suggested_name)));
    let chosen = rx
        .await
        .map_err(|_| EXPORT_DISMISSED.to_string())?
        .map_err(|e| crate::backend::errors::user_facing(&e))?;
    Ok(chosen)
}
