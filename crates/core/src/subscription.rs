use crate::io_files::write_atomic;
use crate::models::{NodeRecord, StateFile};
use crate::parser::build_tagged_uri;
use crate::state::ranked_records;
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::path::{Path, PathBuf};

pub struct ExportedSubscriptions {
    pub sub_path: PathBuf,
    pub sub_b64_path: PathBuf,
    pub sub_reality_path: PathBuf,
    pub sub_all_path: PathBuf,
    pub exported_top: usize,
    pub exported_reality: usize,
    pub exported_all: usize,
}

fn format_sub_document(title: &str, records: &[NodeRecord]) -> String {
    let mut lines = Vec::with_capacity(records.len() + 2);
    lines.push(format!("#profile-title: {}", title));
    lines.push("#profile-update-interval: 0.5".to_string());
    for rec in records {
        let tag = rec.display_tag();
        lines.push(build_tagged_uri(&rec.raw_uri, rec.protocol, &tag));
    }
    lines.join("\n") + "\n"
}

pub fn export_subscriptions(
    state: &StateFile,
    output_dir: &Path,
    top_limit: usize,
) -> Result<ExportedSubscriptions> {
    let ranked = ranked_records(state);

    // Exclude manually quarantined nodes from exported subscriptions.
    // Auto-quarantined (1 failure) nodes stay ranked AFTER healthy nodes.
    let exportable: Vec<NodeRecord> = ranked
        .into_iter()
        .filter(|r| !r.manual_quarantine)
        .collect();

    let top_cap = if top_limit == 0 {
        exportable.len()
    } else {
        top_limit.min(exportable.len())
    };
    let top_nodes = &exportable[..top_cap];

    let reality_nodes: Vec<NodeRecord> = exportable
        .iter()
        .filter(|r| r.is_reality())
        .take(if top_limit == 0 { usize::MAX } else { top_limit })
        .cloned()
        .collect();

    let sub_txt = format_sub_document("Free Whitelist Sub", top_nodes);
    let sub_b64 = STANDARD.encode(sub_txt.as_bytes());
    let sub_reality_txt = format_sub_document("Free Whitelist Reality", &reality_nodes);
    let sub_all_txt = format_sub_document("Free Whitelist All", &exportable);

    let sub_path = output_dir.join("sub.txt");
    let sub_b64_path = output_dir.join("sub_b64.txt");
    let sub_reality_path = output_dir.join("sub_reality.txt");
    let sub_all_path = output_dir.join("sub_all.txt");

    write_atomic(&sub_path, &sub_txt)?;
    write_atomic(&sub_b64_path, &sub_b64)?;
    write_atomic(&sub_reality_path, &sub_reality_txt)?;
    write_atomic(&sub_all_path, &sub_all_txt)?;

    Ok(ExportedSubscriptions {
        sub_path,
        sub_b64_path,
        sub_reality_path,
        sub_all_path,
        exported_top: top_nodes.len(),
        exported_reality: reality_nodes.len(),
        exported_all: exportable.len(),
    })
}
