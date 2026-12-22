//! Native pages can compute hover behind the full-screen Design A shade.
//! Only address these two specific nodes observed on game 0.8.0. Never
//! hide general help, a page, input control or modal.
use super::{StableClient, View, ROOT};

const STAFF_HINT: &str = "main.top.right.staff_detail.stat_tooltip";
const FLOW: &str = "main.top.right.finance.body.main_row.right_col.flow_panel.graph";

#[derive(Default)]
pub(super) struct Cover {
    chart_hidden_by_us: bool,
}

trait Surface {
    fn visible(&self, path: &str) -> Option<bool>;
    fn is_chart(&self) -> bool;
    fn set(&mut self, path: &str, visible: bool) -> bool;
}

impl Surface for StableClient<'_> {
    fn visible(&self, path: &str) -> Option<bool> {
        self.ui_visible(path)
    }
    fn is_chart(&self) -> bool {
        self.ui_runner_name(FLOW).as_deref() == Some("canvas")
    }
    fn set(&mut self, path: &str, visible: bool) -> bool {
        self.ui_set_visible(path, visible)
    }
}

impl Cover {
    fn sync(&mut self, ui: &mut impl Surface, active: bool) {
        if !active || ui.visible(ROOT) != Some(true) {
            // Release only a chart we actually hid. The native staff hover
            // is transient and the game regenerates it from the pointer.
            if std::mem::take(&mut self.chart_hidden_by_us)
                && ui.visible(FLOW) == Some(false)
                && ui.is_chart()
            {
                ui.set(FLOW, true);
            }
            return;
        }
        if ui.visible(STAFF_HINT) == Some(true) {
            ui.set(STAFF_HINT, false);
        }
        match ui.visible(FLOW) {
            Some(true) => self.chart_hidden_by_us = ui.is_chart() && ui.set(FLOW, false),
            Some(false) => {}
            None => self.chart_hidden_by_us = false,
        }
    }
}

impl View {
    pub(in crate::client) fn cover_hints(&mut self, ctx: &mut StableClient<'_>, active: bool) {
        self.cover.sync(ctx, active);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Page {
        root: Option<bool>,
        staff: Option<bool>,
        chart: Option<bool>,
        wrong_kind: bool,
        reject: bool,
        writes: Vec<(String, bool)>,
    }
    impl Surface for Page {
        fn visible(&self, path: &str) -> Option<bool> {
            match path {
                ROOT => self.root,
                STAFF_HINT => self.staff,
                FLOW => self.chart,
                _ => panic!("unrelated lookup"),
            }
        }
        fn is_chart(&self) -> bool {
            !self.wrong_kind
        }
        fn set(&mut self, path: &str, visible: bool) -> bool {
            self.writes.push((path.into(), visible));
            if self.reject {
                return false;
            }
            match path {
                STAFF_HINT => self.staff = Some(visible),
                FLOW => self.chart = Some(visible),
                _ => panic!("unrelated change"),
            }
            true
        }
    }

    #[test]
    fn concealed_root_and_missing_or_hidden_charts_are_untouched() {
        for root in [None, Some(false), Some(true)] {
            for chart in [None, Some(false), Some(true)] {
                if root == Some(true) && chart == Some(true) {
                    continue;
                }
                let mut page = Page {
                    root,
                    chart,
                    ..Page::default()
                };
                let mut cover = Cover::default();
                cover.sync(&mut page, true);
                cover.sync(&mut page, false);
                assert!(page.writes.is_empty());
            }
        }
    }
    #[test]
    fn release_restores_only_the_chart_once_and_never_forces_a_stale_tip() {
        let mut page = Page {
            root: Some(true),
            staff: Some(true),
            chart: Some(true),
            ..Page::default()
        };
        let mut cover = Cover::default();
        cover.sync(&mut page, true);
        cover.sync(&mut page, true);
        assert_eq!(page.writes.len(), 2);
        page.staff = Some(true);
        cover.sync(&mut page, true);
        cover.sync(&mut page, false);
        cover.sync(&mut page, false);
        assert_eq!(
            page.writes,
            vec![
                (STAFF_HINT.into(), false),
                (FLOW.into(), false),
                (STAFF_HINT.into(), false),
                (FLOW.into(), true)
            ]
        );
    }
    #[test]
    fn failed_hide_or_different_control_cannot_grant_restore_ownership() {
        for reject in [true, false] {
            let mut page = Page {
                root: Some(true),
                chart: Some(true),
                wrong_kind: !reject,
                reject,
                ..Page::default()
            };
            let mut cover = Cover::default();
            cover.sync(&mut page, true);
            assert_eq!(page.writes.len(), usize::from(reject));
            page.reject = false;
            page.wrong_kind = false;
            page.chart = Some(false);
            cover.sync(&mut page, false);
            assert_eq!(page.chart, Some(false));
        }
    }
    #[test]
    fn losing_the_original_chart_revokes_restore_on_another_page() {
        let mut page = Page {
            root: Some(true),
            chart: Some(true),
            ..Page::default()
        };
        let mut cover = Cover::default();
        cover.sync(&mut page, true);
        page.chart = None;
        cover.sync(&mut page, true);
        page.chart = Some(false);
        cover.sync(&mut page, false);
        assert_eq!(page.chart, Some(false));
    }
}
