use std::io::ErrorKind;

use anyhow::{Context, Result};
use rustc_hash::FxHashSet;

use super::Engine;
use piron_pi::import::{Harness, HarnessStatus, ImportReport, Roots};

impl Engine {
    fn import_roots(&self) -> Roots {
        Roots::from_home(&self.0.config.home)
    }

    fn indexed_session_ids(&self) -> FxHashSet<String> {
        self.state()
            .index
            .iter()
            .map(|(_, summary)| summary.id.clone())
            .collect()
    }

    pub async fn import_status(&self) -> Result<Vec<HarnessStatus>> {
        let roots = self.import_roots();
        let ids = self.indexed_session_ids();
        tokio::task::spawn_blocking(move || piron_pi::import::status_in(&roots, &ids))
            .await
            .context("checking external harnesses")
    }

    pub async fn import_chats(
        &self,
        harness: Harness,
    ) -> Result<(ImportReport, Vec<HarnessStatus>)> {
        let roots = self.import_roots();
        let sessions_dir = self.0.config.sessions_dir.clone();
        let ids = self.indexed_session_ids();
        let mut known_cwds = self.projects();
        known_cwds.push(self.0.config.home.clone());
        let prepared = tokio::task::spawn_blocking(move || {
            piron_pi::import::prepare_import_in(&roots, harness, &sessions_dir, &ids, &known_cwds)
        })
        .await
        .context("importing chats")?;

        let mut imported = 0usize;
        let mut skipped = prepared.skipped;
        let mut failed = prepared.failed;
        let mut errors = prepared.errors;

        {
            let mut state = self.state();
            for staged in prepared.staged {
                if state.index.find(&staged.id).is_some() {
                    skipped += 1;
                    continue;
                }
                // Publish and index under the state lock so the watcher won't mark it open elsewhere.
                match staged.temp.persist_noclobber(&staged.target) {
                    Ok(_) => match state.index.refresh_file(&staged.target) {
                        Ok(_) => imported += 1,
                        Err(e) => {
                            failed += 1;
                            if errors.len() < 5 {
                                errors.push(format!("{}: {e:#}", staged.target.display()));
                            }
                        }
                    },
                    Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                        let _ = state.index.refresh_file(&staged.target);
                        skipped += 1;
                    }
                    Err(e) => {
                        failed += 1;
                        if errors.len() < 5 {
                            errors.push(format!("{}: {}", staged.target.display(), e.error));
                        }
                    }
                }
            }
        }

        if imported > 0 {
            self.save_index().await?;
            self.changed();
        }

        let report = ImportReport {
            harness,
            imported,
            skipped,
            failed,
            errors,
        };
        let harnesses = self.import_status().await?;
        Ok((report, harnesses))
    }
}
