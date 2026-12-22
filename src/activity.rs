//! Read-only host receipts and separate career-scoped display preferences.
use super::super::super::super::PendingKind as Kind;
use super::*;
use serde::{Deserialize, Serialize};
const PREFS: &str = "game_editor_strategy_prefs_v1";
#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Prefs {
    landing: u8,
    show_id: bool,
    alternate: bool,
}
impl Prefs {
    fn decode(bytes: Option<&[u8]>) -> Option<Self> {
        let Some(b) = bytes else {
            return Some(Self::default());
        };
        if b.len() > 256 {
            return None;
        }
        let v: Self = serde_json::from_slice(b).ok()?;
        (usize::from(v.landing) < TABS.len() - 1).then_some(v)
    }
}
#[derive(Default)]
pub(super) struct Profile {
    pub(super) current: Prefs,
    editable: bool,
    original: Option<Vec<u8>>,
}
impl Profile {
    pub(super) fn load(&mut self, c: &StableClient<'_>) {
        let live = c.save_get_bytes(PREFS);
        self.editable = false;
        self.current = Prefs::default();
        self.original = None;
        if live.is_none() && c.save_contains_key(PREFS) {
            return;
        }
        if let Some(p) = Prefs::decode(live.as_deref()) {
            self.current = p;
            self.original = live;
            self.editable = true;
        }
    }
    pub(super) fn update(&mut self, c: &mut StableClient<'_>, i: usize) -> bool {
        let mut p = self.current;
        match i {
            0 => p.landing = (p.landing + 1) % (TABS.len() as u8 - 1),
            1 => p.show_id = !p.show_id,
            2 => p.alternate = !p.alternate,
            3 => p = Prefs::default(),
            _ => return false,
        }
        if !self.editable
            || !c.save_can_write()
            || c.save_get_bytes(PREFS) != self.original
            || c.save_contains_key(PREFS) != self.original.is_some()
        {
            return false;
        }
        let Ok(bytes) = serde_json::to_vec(&p) else {
            return false;
        };
        let ok = c.save_set_bytes(PREFS, &bytes);
        self.load(c);
        ok && self.editable && self.current == p
    }
    pub(super) fn label(&self, a: &Card) -> String {
        if self.current.show_id {
            a.label()
        } else {
            format!("{}    ·    {}    ·    {}", a.name, a.club, stamp(a.day))
        }
    }
    pub(super) fn landing(&self) -> usize {
        self.current.landing as usize
    }
    pub(super) fn striped(&self) -> bool {
        !self.current.alternate
    }
}
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry {
    day: Option<Date>,
    area: &'static str,
    id: Option<usize>,
    result: &'static str,
    count: Option<usize>,
}
impl Plan {
    pub(in crate::client) fn record(
        &mut self,
        kind: Kind,
        msg: &str,
        count: Option<usize>,
        day: Option<Date>,
    ) {
        if !kind.writing() {
            return;
        }
        let (area, id) = match kind {
            Kind::RosterMove(i) => ("transfers", Some(i)),
            Kind::RosterApply(i, _) | Kind::Support(i, _) => ("players", Some(i)),
            Kind::StaffWrite(i, ..) => ("staff", Some(i)),
            Kind::ClubWrite(i, ..) => ("teams", Some(i)),
            Kind::RosterUndo(i) => ("undo", Some(i)),
            Kind::Undo => ("undo", None),
            Kind::GroupWrite(..) => ("ws_queue", None),
            Kind::SigningPolicy { .. } => ("economy", None),
            _ => ("ws_title", None),
        };
        let result = match msg {
            "request_timeout" | "write_unknown" => "write_unknown",
            "readback_mismatch_restore_failed" | "rollback_failed_restore_backup" => {
                "rollback_failed_restore_backup"
            }
            "transfer_wage_failed" => "transfer_wage_failed",
            "stale_preview" => "stale_preview",
            "host_report" => "p_host",
            _ => "p_failure",
        };
        self.audit.push_front(Entry {
            day,
            area,
            id,
            result,
            count,
        });
        self.audit.truncate(48);
    }
    pub(super) fn recent(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        if self.audit.is_empty() {
            u.mid(65, 524, 1740, 75, 26, SOFT, t("p_none"))
        }
        for (i, e) in self.audit.iter().skip(self.offset).take(7).enumerate() {
            let y = 435 + i as i32 * 61;
            let id = e.id.map_or(String::new(), |k| format!("  #{k}"));
            u.left(
                86,
                y,
                500,
                55,
                21,
                TEXT,
                format!(
                    "{}   ·   {}{}",
                    e.day.map_or("—".into(), stamp),
                    t(e.area),
                    id
                ),
            );
            u.left(
                611,
                y,
                1125,
                55,
                20,
                if e.result == "p_host" { MINT } else { GOLD },
                format!(
                    "{}  {}",
                    t(e.result),
                    e.count.map_or(String::new(), |q| q.to_string())
                ),
            );
        }
        u.left(82, 355, 1690, 63, 23, SOFT, t("p_recover"));
    }
    pub(super) fn preferences(&self, u: &mut Ui, l: Locale) {
        let t = |k| l.text(k);
        let flag = |v| t(if v { "enabled" } else { "disabled" });
        for (i, (label, val)) in [
            ("p_default", t(TABS[self.profile.landing()])),
            ("p_ids", flag(self.profile.current.show_id)),
            ("p_stripe", flag(self.profile.striped())),
            ("p_restore", t("reset")),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 384 + i as i32 * 111;
            u.left(98, y, 810, 63, 25, TEXT, t(label));
            u.button(995, y, 722, 64, val, i == 0, event(Do::Action(i)));
        }
    }
}
#[cfg(test)]
mod checks {
    use super::*;
    #[test]
    fn bad_preferences_do_not_become_writable_defaults() {
        for s in [
            r#"{"landing":99,"show_id":true,"alternate":false}"#,
            r#"{"landing":1,"show_id":true,"alternate":false,"new":1}"#,
            "null",
            "",
        ] {
            assert!(Prefs::decode(Some(s.as_bytes())).is_none())
        }
        let p = Prefs {
            landing: 3,
            show_id: true,
            alternate: false,
        };
        assert_eq!(
            Prefs::decode(Some(&serde_json::to_vec(&p).unwrap())),
            Some(p)
        );
        assert_eq!(Prefs::decode(None), Some(Prefs::default()));
    }
    #[test]
    fn uncertain_operations_never_become_receipts_of_success() {
        let mut a = Plan::default();
        a.record(Kind::List, "host_report", None, None);
        assert!(a.audit.is_empty());
        for i in 0..60 {
            a.record(Kind::RosterApply(i, 777), "host_report", Some(i), None)
        }
        assert_eq!(a.audit.len(), 48);
        assert_eq!(a.audit[0].count, Some(59));
        for (k, expected) in [
            ("request_timeout", "write_unknown"),
            ("transfer_wage_failed", "transfer_wage_failed"),
            (
                "readback_mismatch_restore_failed",
                "rollback_failed_restore_backup",
            ),
            ("other", "p_failure"),
        ] {
            a.record(Kind::RosterUndo(4), k, None, None);
            assert_eq!(a.audit[0].result, expected);
            assert_eq!(a.audit[0].id, Some(4));
        }
    }
}
