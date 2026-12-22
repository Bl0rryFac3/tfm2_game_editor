//! A confirmation can arrive after the next signing, payroll or transfer.
//! Recheck the decision before its first write. Undo remains bound to the
//! original inverse edits, never to a newly evaluated wage rule.
use super::*;

pub(super) struct WageRule {
    pub scope: Option<EditScope>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub renewals_only: bool,
}

impl WageRule {
    fn plan(
        &self,
        ctx: &StableServerCtx<'_>,
    ) -> Result<(Vec<Edit>, Vec<renewals::Renewal>), String> {
        let bounds = SalaryBounds::new(self.min, self.max)?;
        let ids = match &self.scope {
            Some(scope) => scope_ids(ctx, RecordKind::Athlete, scope.clone())?,
            None => ctx.record_ids(RecordKindV1::Athlete),
        };
        if self.renewals_only {
            return renewals::plan(ctx, ids, bounds);
        }
        let mut edits = Vec::new();
        for id in ids {
            if let Some(field) = records::signed_wage(ctx, id)? {
                let after = bounds.clamp(&field.value)?;
                if after != field.value && employment::eligible(ctx, id)? {
                    edits.push(Edit {
                        kind: RecordKind::Athlete,
                        id,
                        key: field.key,
                        before: field.value,
                        after,
                    });
                }
            }
        }
        Ok((edits, Vec::new()))
    }

    pub fn check(&self, ctx: &StableServerCtx<'_>, reviewed: &[Edit]) -> Result<(), String> {
        // Preview sorts the effective rows by player. IDs can arrive in a
        // different order on the next read. Target::check validates each
        // complete agreement, including values, team, clauses and dates.
        let (mut live, _) = self.plan(ctx).map_err(|_| "stale_preview")?;
        live.sort_unstable_by_key(|e| e.id);
        if live.iter().map(|e| e.id).ne(reviewed.iter().map(|e| e.id)) {
            return Err("stale_preview".into());
        }
        Ok(())
    }
}

impl EditorState {
    pub(super) fn preview_pay(
        &mut self,
        ctx: &StableServerCtx<'_>,
        rule: WageRule,
        source: BatchSource,
    ) -> Result<Response, String> {
        self.preview = None;
        let (edits, terms) = rule.plan(ctx)?;
        if rule.renewals_only && edits.is_empty() {
            return Err("no_renewal_changes".into());
        }
        let reply = self.preview_batch(ctx, edits, terms, None, source, false)?;
        if let Some(preview) = self.preview.as_mut() {
            let Operation::Edits(batch) = &mut preview.operation else {
                return Err("stale_preview".into());
            };
            if batch.targets.len() != preview.changes.len() {
                self.preview = None;
                return Err("stale_preview".into());
            }
            for (target, row) in batch.targets.iter_mut().zip(&preview.changes) {
                target.pay_name = Some(row.name.clone());
            }
            preview.pay = Some(rule);
        } else {
            return Err("preview_expired".into());
        }
        Ok(reply)
    }
}

#[derive(PartialEq)]
struct Party {
    name: String,
    accounts: [Option<Value>; 3],
}

impl Party {
    fn read(ctx: &StableServerCtx<'_>, id: RecordId) -> Result<Self, String> {
        let doc = records::read_document(ctx, RecordKind::Team, id)?;
        let name = doc["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("record_unavailable")?;
        // Preserve missing fields too. A field appearing later is a change.
        let accounts = crate::club::KEYS.map(|key| doc.get(&key[5..]).cloned());
        Ok(Self {
            name: name.into(),
            accounts,
        })
    }
}

#[derive(PartialEq)]
pub(super) struct Parties {
    pub player: String,
    buyer: Party,
    seller: Option<Party>,
}

impl Parties {
    pub fn read(
        ctx: &StableServerCtx<'_>,
        player: RecordId,
        destination: RecordId,
        source: Option<RecordId>,
    ) -> Result<Self, String> {
        let player = records::detail_for_edits(ctx, RecordKind::Athlete, player, false)?
            .summary
            .name;
        Ok(Self {
            player,
            buyer: Party::read(ctx, destination)?,
            seller: source.map(|id| Party::read(ctx, id)).transpose()?,
        })
    }

    pub fn names(&self) -> (Value, Value) {
        (
            self.seller
                .as_ref()
                .map_or(Value::Null, |club| json!(club.name)),
            json!(self.buyer.name),
        )
    }
}

// A later SDK call may affect a player whose write was already acknowledged.
// Recheck the signed agreements across the batch in both directions. Restore
// only the original wage path and never overwrite an unexpected agreement.
pub(super) fn checked_pay(
    ctx: &mut StableServerCtx<'_>,
    targets: &[Target],
    terms: &[renewals::Renewal],
    edits: &[Edit],
    undo: bool,
) -> Result<(Vec<Edit>, StoredZeros), String> {
    let by_id: BTreeMap<_, _> = targets.iter().map(|t| (t.id, t)).collect();
    if edits.len() != targets.len()
        || by_id.len() != edits.len()
        || edits.iter().any(|e| {
            e.kind != RecordKind::Athlete
                || e.key != records::WAGE_KEY
                || by_id
                    .get(&e.id)
                    .is_none_or(|t| t.pay_name.is_none() || t.contract.is_none())
        })
    {
        return Err("stale_preview".into());
    }
    let check = |ctx: &StableServerCtx<'_>, after| {
        renewals::validate(ctx, terms)?;
        targets.iter().try_for_each(|t| t.check(ctx, after))
    };
    // The dispatcher validated the whole set before the first write. Keep
    // narrow wage writes, including the original numeric representation.
    let mut inverse = Vec::with_capacity(edits.len());
    let attempt = (|| {
        for edit in edits {
            by_id[&edit.id].check(ctx, undo)?;
            records::write_edit(ctx, edit)?;
            inverse.push(Edit {
                before: edit.after.clone(),
                after: edit.before.clone(),
                ..edit.clone()
            });
        }
        check(ctx, !undo).map_err(|_| String::from("readback_mismatch_restored"))
    })();
    inverse.reverse();
    if let Err(reason) = attempt {
        for edit in &inverse {
            if by_id[&edit.id].check(ctx, !undo).is_ok() {
                let _ = records::write_edit(ctx, edit);
            }
        }
        if check(ctx, undo).is_err() || reason == "readback_mismatch_restore_failed" {
            return Err("rollback_failed_restore_backup".into());
        }
        return Err(reason);
    }
    Ok((inverse, StoredZeros::new()))
}
