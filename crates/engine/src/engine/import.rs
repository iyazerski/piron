use std::io::ErrorKind;

use anyhow::{Context, Result};
use rustc_hash::FxHashSet;

use super::Engine;
use piron_pi::import::{
    Harness, HarnessStatus, ImportReport, PreparedImport, Roots, StagedSession, prepare_import,
};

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

    pub async fn import_status(&self, peer: Option<Roots>) -> Result<Vec<HarnessStatus>> {
        let roots = self.import_roots();
        let ids = self.indexed_session_ids();
        tokio::task::spawn_blocking(move || {
            let mut rows = piron_pi::import::status(&roots, &ids);
            if let Some(peer) = peer {
                rows.extend(piron_pi::import::status(&peer, &ids));
            }
            rows
        })
        .await
        .context("checking external harnesses")
    }

    pub async fn import_chats(
        &self,
        harness: Harness,
        peer: Option<Roots>,
        other: bool,
    ) -> Result<(ImportReport, Vec<HarnessStatus>)> {
        let roots = if other {
            peer.clone().context("choose an import environment first")?
        } else {
            self.import_roots()
        };
        let mut known_cwds = self.projects();
        known_cwds.push(self.0.config.home.clone());
        let engine = self.clone();
        let report = tokio::task::spawn_blocking(move || {
            let PreparedImport { staged, mut report } = prepare_import(
                &roots,
                harness,
                &engine.0.config.sessions_dir,
                engine.indexed_session_ids(),
                &known_cwds,
            );
            for session in staged {
                engine.publish_import(session, &mut report);
            }
            report
        })
        .await
        .context("importing chats")?;

        if report.imported > 0 {
            self.save_index().await?;
            self.changed();
        }
        let harnesses = self.import_status(peer).await?;
        Ok((report, harnesses))
    }

    /// Publish and index under one lock, so the watcher won't mark the chat open elsewhere.
    /// Each chat takes the lock on its own, so a large import doesn't stall other chats.
    fn publish_import(&self, session: StagedSession, report: &mut ImportReport) {
        let StagedSession { id, temp, target } = session;
        let mut state = self.state();
        if state.index.find(&id).is_some() {
            report.skipped += 1;
            return;
        }
        let published = temp.persist_noclobber(&target);
        if let Err(e) = &published
            && e.error.kind() != ErrorKind::AlreadyExists
        {
            report.fail(&target, &e.error);
            return;
        }
        match state.index.refresh_file(&target) {
            Ok(_) if published.is_ok() => report.imported += 1,
            Ok(_) => report.skipped += 1,
            Err(e) => report.fail(&target, e),
        }
    }
}
