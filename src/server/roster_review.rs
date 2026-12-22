//! Profile review and ownership checks. The workspace uses paginated reviews.
use super::*;

pub(super) struct Guard {
    pub(super) pages_sent: usize,
    previous: Option<crate::fixtures::Game>,
    fixture: Option<crate::fixtures::Game>,
    player: RecordId,
    agreement: Value,
    floors: BTreeMap<String, Option<u16>>,
}

impl Guard {
    // Undo compares the full resulting agreement, including untouched terms.
    pub(super) fn after_write(&mut self, targets: &[Target]) {
        if let [target] = targets {
            if let Some((_, after)) = &target.contract {
                self.agreement = after.clone();
            }
        }
    }

    pub(super) fn check(&self, ctx: &StableServerCtx<'_>) -> Result<(), String> {
        let doc = records::read_document(ctx, RecordKind::Athlete, self.player)?;
        if doc["contract"] != self.agreement {
            return Err("stale_preview".into());
        }
        if let Some(g) = &self.fixture {
            g.check(ctx, &self.agreement)?;
        }
        if let Some(g) = &self.previous {
            g.check(ctx, &self.agreement)?;
        }
        for (key, expected) in &self.floors {
            let floor = &doc["champion_proficiency"][key]["floor"];
            if *floor != json!(expected) {
                return Err("stale_preview".into());
            }
        }
        Ok(())
    }
}

impl EditorState {
    pub(super) fn roster_preview(
        &mut self,
        ctx: &StableServerCtx<'_>,
        player: RecordId,
        club: Option<RecordId>,
        agreement: Value,
        edits: Vec<Edit>,
        floors: Vec<(String, Option<u16>)>,
        fixture: Option<crate::fixtures::Game>,
    ) -> Result<Response, String> {
        self.preview = None;
        if edits.is_empty() || edits.len() > 256 {
            return Err("invalid_edit_value".into());
        }
        let doc = records::read_document(ctx, RecordKind::Athlete, player)?;
        let fields = records::roster_fields(&doc);
        let mut group = None;
        let mut count = 0;
        let n = floors.len();
        crate::fixtures::validate(&agreement, &edits, fixture.as_ref())?;
        let guard = Guard {
            previous: crate::fixtures::previous(ctx, &agreement, &edits),
            fixture,
            pages_sent: 0,
            player,
            agreement,
            floors: floors.into_iter().collect(),
        };
        guard.check(ctx)?;
        for e in &edits {
            if e.kind != RecordKind::Athlete || e.id != player || e.before == e.after {
                return Err("stale_preview".into());
            }
            let section = if let Some(champ) = e.key.strip_prefix("mastery.") {
                count += 1;
                let min = guard.floors.get(champ).ok_or("stale_preview")?.unwrap_or(0);
                if champ.len() > 64
                    || min > 1000
                    || !e
                        .before
                        .as_i64()
                        .is_some_and(|v| (i64::from(min)..=1000).contains(&v))
                    || !e
                        .after
                        .as_i64()
                        .is_some_and(|x| (i64::from(min)..=1000).contains(&x))
                {
                    return Err("invalid_edit_value".into());
                }
                Section::Mastery
            } else if e
                .key
                .strip_prefix("stat.")
                .is_some_and(|k| records::PLAYER_STATS.contains(&k))
            {
                Section::Stats
            } else {
                fields
                    .iter()
                    .find(|f| f.key == e.key)
                    .ok_or("field_unavailable")?
                    .section
            };
            if group.replace(section).is_some_and(|g| g != section) {
                return Err("invalid_edit_value".into());
            }
        }
        if count != n || count != guard.floors.len() {
            return Err("stale_preview".into());
        }
        let expected = BTreeMap::from([((RecordKind::Athlete, player), club)]);
        let Response::Preview { token, .. } = self.preview_batch(
            ctx,
            edits,
            Vec::new(),
            Some(&expected),
            super::BatchSource::General,
            true,
        )?
        else {
            return Err("stale_preview".into());
        };
        if let Some(Preview {
            operation: Operation::Edits(batch),
            ..
        }) = self.preview.as_mut()
        {
            batch.roster = Some(guard);
        }
        self.roster_page(token, 0)
    }

    pub(super) fn roster_page(&mut self, token: u64, page: usize) -> Result<Response, String> {
        let preview = self
            .preview
            .as_mut()
            .filter(|p| p.token == token)
            .ok_or("preview_expired")?;
        let Operation::Edits(batch) = &mut preview.operation else {
            return Err("stale_preview".into());
        };
        let total = batch.edits.len();
        let guard = batch.roster.as_mut().ok_or("stale_preview")?;
        if page != guard.pages_sent
            || total != preview.changes.len()
            || preview.affected != 1
            || page >= total.div_ceil(PREVIEW_PAGE_SIZE)
        {
            return Err("stale_preview".into());
        }
        guard.pages_sent += 1;
        let edits = batch
            .edits
            .iter()
            .skip(page * PREVIEW_PAGE_SIZE)
            .take(PREVIEW_PAGE_SIZE)
            .cloned()
            .collect();
        Ok(Response::RosterReview {
            token,
            page,
            total,
            edits,
        })
    }
}

impl EditorState {
    // Use the shared quote engine, with an extra agreement check at entry
    // and a dedicated confirmation command bound to this exact plan.
    pub(super) fn roster_move(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        plan: MovePlan,
        agreement: Value,
    ) -> Result<Response, String> {
        self.preview = None;
        let player = plan.player;
        let current = records::player_contract(ctx, player)?;
        if current != agreement
            || current["InContract"]["team_id"].as_u64() != plan.source.map(|v| v as u64)
        {
            return Err("stale_preview".into());
        }
        let response = if let Some((team, ref name)) = plan.destination {
            if &records::detail(ctx, RecordKind::Team, team)?.summary.name != name {
                return Err("stale_preview".into());
            }
            self.preview_transfer(ctx, player, team, Some(plan.fee))?
        } else {
            if plan.fee != 0.
                || plan.source.is_none()
                || current.as_object().is_none_or(|m| m.len() != 1)
            {
                return Err("unsupported_contract_shape".into());
            }
            self.dispatch(
                ctx,
                Request::ReleasePreview {
                    kind: RecordKind::Athlete,
                    id: player,
                },
                None,
            )?
        };
        let Response::Preview {
            token,
            changes,
            total,
            page: 0,
            pages: 1,
            ..
        } = response
        else {
            self.preview = None;
            return Err("stale_preview".into());
        };
        if changes.len() != total || !(1..=6).contains(&total) {
            self.preview = None;
            return Err("stale_preview".into());
        }
        let policy = self.signing_policy;
        self.preview.as_mut().ok_or("preview_expired")?.movement = Some((plan.clone(), policy));
        Ok(Response::RosterQuote {
            token,
            plan,
            changes,
            policy,
        })
    }
}
