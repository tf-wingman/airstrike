//! Reports are derived from the caller's authorized, frozen snapshot.
//! Rendering never launches work, fetches attachments or recomputes decisions.

mod document;
mod extensions;
mod history;
mod html;
mod json;
mod metrics;
mod outcomes;
mod text;

use airstrike_model::Run;

/// Render the recorded assessment and references to its supporting evidence.
pub fn render(run: &Run, format: &str) -> Result<String, String> {
    match format {
        "json" => json::render(run),
        "html" => html::render(run),
        "text" => text::render(run),
        _ => Err("Unsupported report format".into()),
    }
}
