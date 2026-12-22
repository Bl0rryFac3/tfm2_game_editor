use super::*;
use crate::protocol::{Reply, WriteKind, WriteReport};

impl EditorState {
    // Capture only the relevant preview while holding the same lock as dispatch.
    // Never attach a result to a rejected write, an old serial or a read request.
    pub(super) fn reply(
        &mut self,
        ctx: &mut StableServerCtx<'_>,
        request: Request,
        owner: Option<RecordId>,
        serial: u64,
    ) -> Reply {
        let candidate = match &request {
            Request::OfficeConfirm {token,..} | Request::Apply { token }
            | Request::ConfirmReview { token }
            | Request::ConfirmMove { token, .. }
            | Request::GroupConfirm { token, .. }
            | Request::StaffConfirm { token, .. } => self
                .preview
                .as_ref()
                .filter(|p| p.token == *token)
                .map(Preview::report),
            Request::OfficeUndo{..} | Request::Undo | Request::WageUndo { .. }
            | Request::GroupUndo { .. }
            | Request::RosterUndo { .. }
            | Request::ClubUndo { .. }
            | Request::StaffUndo { .. } => self.undo.as_ref().map(|batch| {
                let ids: BTreeSet<_> = batch.edits.iter().map(|e| (e.kind, e.id)).collect();
                WriteReport {
                    kind: WriteKind::Undo,
                    subject: (ids.len() == 1).then(|| ids.first().copied()).flatten(),
                    affected: ids.len(),
                    first: None,
                    destination: None,
                    quoted_fee: None,
                    employer_checked: false,
                }
            }),
            _ => None,
        };
        let response = self
            .handle_owned(ctx, request, owner)
            .unwrap_or_else(Response::Error);
        let report = candidate
            .filter(|_| matches!(response, Response::Applied { count } if count > 0))
            .map(|mut r| {
                // Never retry or revert a completed move because this read failed.
                if matches!(
                    r.kind,
                    WriteKind::Transfer | WriteKind::Release | WriteKind::StaffMove
                ) {
                    r.employer_checked = r
                        .subject
                        .and_then(|(kind, id)| roster_contract(ctx, kind, id).ok())
                        .is_some_and(|c| match r.destination {
                            Some(id) => c["InContract"]["team_id"].as_u64() == Some(id as u64),
                            None => c["FreeAgent"].is_object() && c.get("InContract").is_none(),
                        });
                }
                Box::new(r)
            });
        Reply {
            serial,
            response,
            report,
        }
    }
}

impl Preview {
    fn report(&self) -> WriteReport {
        let (kind, subject, destination, quoted_fee) = match &self.operation {
            Operation::Edits(batch) => (
                WriteKind::Edit,
                batch
                    .edits
                    .first()
                    .filter(|_| self.affected == 1)
                    .map(|e| (e.kind, e.id)),
                None,
                None,
            ),
            Operation::Release { kind, id, .. } => {
                (WriteKind::Release, Some((*kind, *id)), None, None)
            }
            Operation::Transfer {
                athlete,
                team,
                quote,
                ..
            } => (
                WriteKind::Transfer,
                Some((RecordKind::Athlete, *athlete)),
                Some(*team),
                Some(quote.fee()),
            ),
            Operation::StaffMove { staff, team, .. } => (
                WriteKind::StaffMove,
                Some((RecordKind::Staff, *staff)),
                Some(*team),
                None,
            ),
            Operation::Offer { athlete, .. } => (
                WriteKind::Offer,
                Some((RecordKind::Athlete, *athlete)),
                None,
                None,
            ),
        };
        let mut first = self.changes.first().cloned();
        if subject.is_none() {
            if let (Some(row), Operation::Edits(batch)) = (&mut first, &self.operation) {
                if let Some(edit) = batch.edits.first() {
                    row.name = format!("#{} {}", edit.id, row.name);
                }
            }
        }
        WriteReport {
            kind,
            subject,
            affected: self.affected,
            first,
            destination,
            quoted_fee,
            employer_checked: false,
        }
    }
}
