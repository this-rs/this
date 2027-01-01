//! A downgrade forks at a verified turn boundary. The original journal,
//! including every newer proof, remains authoritative for its own scope.
use super::*;

/// Keep all the writes of an episode or none. In particular a directive,
/// observation or retraction can precede its incompatible closing episode.
fn prefix_723(records: &[Record]) -> Result<&[Record]> {
    let mut end = 0;
    for (i, record) in records.iter().enumerate() {
        if matches!(record.body, Event::Episode { .. }) {
            if requires_post_723_reader(&record.body) {
                break;
            }
            end = i + 1;
        }
    }
    if end == 0 {
        return Err("aucun tour complet compatible avec #723".into());
    }
    Ok(&records[..end])
}

impl DurableSession {
    /// Pure export plan. A host must stream the first projection.head.version
    /// *original* records into the old reader, check its head and selector, and
    /// keep the fork separate. No write, acknowledgement or implicit fallback.
    pub(super) fn export_723(&self, readback: &Value, scope: &str, epoch: u64) -> Result<Value> {
        let source = self.head();
        if self.tentative.is_some()
            || scope.eq_ignore_ascii_case(&source.scope)
            || scope.is_empty()
            || scope.len() > 128
            || !scope
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            || epoch <= source.context_epoch
        {
            return Err("export en attente ou destination invalide".into());
        }
        let actual: Resume = serde_json::from_value(readback.clone()).map_err(|e| e.to_string())?;
        if !actual.subject.is_empty() || &json!(actual) != readback {
            return Err("lecture d’export hors contrat".into());
        }
        admit(source, &actual)?;

        // The source is admitted in full by open_finish / acknowledged deltas.
        // Rebuild the isolated index with the new identity. Classic migration
        // would impose its 256-event limit on an already segmented archive.
        let records = prefix_723(&self.archive.records)?;
        let mut archive = Archive::default();
        for r in records {
            archive.insert(r.clone())?;
        }
        let projection = archive.checkpoint(scope, epoch)?;
        let selector = projection.capsule(records, "")?;
        Ok(json!({
            "status":"prefix_723", "external_effect":false, "source":source,
            "projection":{"head":projection.head,"buckets":projection.buckets},
            "omitted":source.version - records.len(), "selector":selector,
        }))
    }
}
