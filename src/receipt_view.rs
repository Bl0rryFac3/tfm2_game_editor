// Shared result surface for all Design A routes.
use super::*;
use crate::client::{change_values, Receipt};
use crate::protocol::{RecordKind, WriteKind, WriteReport};

impl View {
    pub(in crate::client) fn draw_receipt(
        &mut self,
        ctx: &mut StableClient<'_>,
        l: Locale,
        result: &Receipt,
        actions: &Arc<Mutex<Vec<Action>>>,
    ) -> bool {
        let (_, _, w, h) = ctx
            .ui_contents_rect("main")
            .unwrap_or((0., 0., 1920., 1080.));
        self.scale = self.fitted(w,h);
        let mut ui = Ui::new(self.scale);
        ui.receipt(l, result);
        self.slots = ui.buttons.iter().map(|(_, e)| *e).collect();
        ui.mount(ctx, actions, None, false)
    }
}

impl Ui {
    fn receipt(&mut self, l: Locale, result: &Receipt) {
        let t = |k| l.text(k);
        self.logo();
        self.panel(286, 155, 1308, 734);
        match result {
            Receipt::Applied(count, report) => self.write_summary(l, report, *count),
            Receipt::Warning(key) => {
                self.left(350, 222, 1160, 66, 38, GOLD, t("check_career"));
                self.left(350, 355, 1160, 78, 26, TEXT, t(key));
                self.left(350, 467, 1160, 60, 23, GOLD, t("no_retry"));
                self.left(350, 580, 1160, 60, 23, SOFT, t("stale_game"));
            }
        }
        self.primary(1100, 769, 428, 68, t("receipt_done"), Input::DismissReceipt);
    }

    fn write_summary(&mut self, l: Locale, report: &WriteReport, count: usize) {
        use WriteKind::*;
        let t = |k| l.text(k);
        let title = match report.kind {
            Release => "ct_ended",
            Transfer | StaffMove => "ct_moved",
            Undo => "rv_undone",
            Offer => "offer_changed",
            Edit => "rv_applied",
        };
        let one_way = !matches!(report.kind, Edit | Undo);
        let move_action = matches!(report.kind, Transfer | StaffMove | Release);
        let attention = move_action && !report.employer_checked;
        self.left(350, 204, 790, 65, 39, MINT, t(title));
        self.mid(
            1140,
            212,
            400,
            50,
            22,
            if one_way { GOLD } else { VIOLET },
            t(if one_way {
                "no_reversal"
            } else {
                "session_only"
            }),
        );
        self.block(350, 290, 1178, 2, LINE, 0);
        let mut identity = format!(
            "{}  {}",
            t("reviewed_records"),
            l.format_integer(report.affected as i64)
        );
        if let Some((kind, id)) = report.subject {
            let label = match kind {
                RecordKind::Athlete => "players",
                RecordKind::Staff => "staff",
                RecordKind::Team => "teams",
            };
            identity = format!(
                "{}  #{}   {}",
                t(label),
                id,
                report.first.as_ref().map_or("", |row| row.name.as_str())
            );
        }
        self.left(350, 310, 804, 66, 29, TEXT, identity);
        if !one_way {
            self.left(
                1175,
                310,
                352,
                66,
                24,
                SOFT,
                format!(
                    "{}  {}",
                    t("reviewed_changes"),
                    l.format_integer(count as i64)
                ),
            );
        }
        if let Some(first) = &report.first {
            let field = l.field_label(&first.label);
            let label = if report.kind == Edit && count > 1 {
                format!("{}   ·   {}   ·   {}", t("first_change"), first.name, field)
            } else {
                field.into_owned()
            };
            self.left(350, 392, 1160, 44, 22, SOFT, label);
            let (old, next) = if first.label == "field.contract.squad_status" {
                let role = |v: &serde_json::Value| {
                    l.text(&format!(
                        "contract_role_{}",
                        v.as_str().unwrap_or_default().to_lowercase()
                    ))
                    .to_owned()
                };
                (role(&first.before), role(&first.after))
            } else if (first.label.starts_with("field.contract.")
                || matches!(first.label.as_str(), "renewal_wage" | "limit_offer_wage"))
                && (first.before.is_number() || first.after.is_number())
            {
                (
                    contracts::display(l, &first.before),
                    contracts::display(l, &first.after),
                )
            } else {
                change_values(l, first)
            };
            self.left(
                350,
                437,
                1160,
                68,
                32,
                TEXT,
                format!("{old}    →    {next}"),
            );
        } else {
            self.left(350, 401, 1160, 65, 26, TEXT, t("undo_success"));
        }
        let detail = if move_action {
            let mut msg = t(if attention {
                "check_employer"
            } else {
                "team_checked"
            })
            .to_owned();
            if let Some(team) = report.destination {
                let _ = write!(msg, "  #{team}");
            }
            if let Some(fee) = report.quoted_fee {
                let _ = write!(
                    msg,
                    "     ·     {}  {}",
                    t("review_fee"),
                    l.format_decimal(fee)
                );
            }
            msg
        } else {
            t(match report.kind {
                Edit => "undo_window",
                Offer => "check_news",
                _ => "undo_success",
            })
            .to_owned()
        };
        if report.kind != Undo {
            self.left(
                350,
                511,
                1178,
                49,
                22,
                if one_way { GOLD } else { VIOLET },
                detail,
            );
        }
        self.block(343, 586, 1194, 143, INK, 10);
        self.block(343, 586, 6, 143, GOLD, 3);
        self.left(374, 602, 1135, 49, 23, GOLD, t("stale_game"));
        self.left(
            374,
            652,
            1135,
            56,
            22,
            TEXT,
            t(if attention { "no_retry" } else { "save_reload" }),
        );
        if one_way && !attention {
            self.left(350, 770, 728, 65, 22, GOLD, t("no_retry"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Change;

    #[test]
    fn receipt_has_one_safe_return_action_and_legible_warnings() {
        for locale in Locale::ALL {
            for (width, height) in [(1280., 720.), (1366., 768.), (1920., 1080.)] {
                let check = |receipt| {
                    let mut ui = Ui::new(View::scaling(width, height));
                    ui.receipt(locale, &receipt);
                    assert_eq!(ui.buttons.len(), 1);
                    assert_eq!(ui.buttons[0].1, Input::DismissReceipt);
                    assert!(ui
                        .labels
                        .iter()
                        .any(|(_, s)| s == locale.text("stale_game")));
                    for (_, s) in ui.labels {
                        assert!(!s.ends_with('…'), "{locale:?} {width}: {s}");
                    }
                };
                for key in [
                    "write_unknown",
                    "transfer_wage_failed",
                    "rollback_failed_restore_backup",
                    "reload_failed",
                ] {
                    check(Receipt::Warning(key));
                }
                for kind in [
                    WriteKind::Edit,
                    WriteKind::Release,
                    WriteKind::Transfer,
                    WriteKind::StaffMove,
                    WriteKind::Offer,
                    WriteKind::Undo,
                ] {
                    check(Receipt::Applied(
                        1,
                        Box::new(WriteReport {
                            kind,
                            subject: Some((RecordKind::Athlete, 6)),
                            affected: 1,
                            first: (kind != WriteKind::Undo).then(|| Change {
                                name: "Capi".into(),
                                label: "field.stat.control_speed".into(),
                                before: 16.into(),
                                after: 68.into(),
                            }),
                            destination: Some(3),
                            quoted_fee: Some(120_000_000.),
                            employer_checked: false,
                        }),
                    ));
                }
            }
        }
    }
}
