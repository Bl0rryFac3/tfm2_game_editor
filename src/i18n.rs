use std::{borrow::Cow, collections::BTreeMap, sync::OnceLock};

use crate::economy::contract_date_only;

type Catalog = BTreeMap<String, String>;

// Keep these source files in the order of the Locale variants. A missing or
// empty translation can use English without a game asset lookup.
const CATALOG_SOURCES: [&str; Locale::ALL.len()] = [
    include_str!("locales/en.json"),
    include_str!("locales/ko.json"),
    include_str!("locales/vi.json"),
    include_str!("locales/ja.json"),
];
static CATALOGS: [OnceLock<Catalog>; Locale::ALL.len()] =
    [const { OnceLock::new() }; Locale::ALL.len()];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Locale {
    #[default]
    English,
    Korean,
    Vietnamese,
    Japanese,
}

impl Locale {
    pub const ALL: [Self; 4] = [
        Self::English,
        Self::Korean,
        Self::Vietnamese,
        Self::Japanese,
    ];

    pub fn try_from_tag(tag: &str) -> Option<Self> {
        let language = tag.trim().split(['-', '_', '.', '@']).next()?;
        match language.to_lowercase().as_str() {
            "en" | "eng" | "english" | "영어" | "tiếng anh" | "英語" => Some(Self::English),
            "ko" | "kor" | "korean" | "한국어" => Some(Self::Korean),
            "vi" | "vie" | "vietnamese" | "tiếng việt" => Some(Self::Vietnamese),
            "ja" | "jpn" | "japanese" | "日本語" => Some(Self::Japanese),
            _ => None,
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        Self::try_from_tag(tag).unwrap_or_default()
    }

    #[cfg(test)]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Korean => "ko",
            Self::Vietnamese => "vi",
            Self::Japanese => "ja",
        }
    }

    pub const fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Korean => "한국어",
            Self::Vietnamese => "Tiếng Việt",
            Self::Japanese => "日本語",
        }
    }

    pub fn format_integer(self, value: i64) -> String {
        let raw = value.to_string();
        let digits = raw.trim_start_matches('-');
        let mut formatted = String::with_capacity(raw.len() + digits.len() / 3);
        if value < 0 {
            formatted.push('-');
        }
        let separator = if self == Self::Vietnamese { '.' } else { ',' };
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                formatted.push(separator);
            }
            formatted.push(digit);
        }
        formatted
    }

    pub fn format_decimal(self, value: f64) -> String {
        let rounded = format!("{:.2}", value.abs());
        let Some((whole, fractional)) = rounded.split_once('.') else {
            return rounded;
        };
        let Ok(whole) = whole.parse::<i64>() else {
            return value.to_string();
        };
        let mut display = String::new();
        if value.is_sign_negative() && (whole != 0 || fractional != "00") {
            display.push('-');
        }
        display.push_str(&self.format_integer(whole));
        let fractional = fractional.trim_end_matches('0');
        if !fractional.is_empty() {
            display.push(if self == Self::Vietnamese { ',' } else { '.' });
            display.push_str(fractional);
        }
        display
    }

    pub fn format_date(self, value: &str) -> Cow<'_, str> {
        let Some(date) = contract_date_only(value) else {
            return Cow::Borrowed(value);
        };
        let (year, month, day) = (&date[..4], &date[5..7], &date[8..10]);
        match self {
            Self::English => Cow::Borrowed(date),
            Self::Korean => Cow::Owned(format!("{year}.{month}.{day}")),
            Self::Vietnamese => Cow::Owned(format!("{day}/{month}/{year}")),
            Self::Japanese => Cow::Owned(format!("{year}/{month}/{day}")),
        }
    }

    pub fn field_label(self, key: &str) -> Cow<'_, str> {
        if key.starts_with("field.team.merchandise_") {
            if let Some((label, product)) = key.split_once('|') {
                return Cow::Owned(format!("{} · {product}", self.text(label)));
            }
        }
        if let Some(region) = key.strip_prefix("field.language.") {
            let name = self.text(key);
            return if name == key {
                Cow::Owned(format!("{} {region}", self.text("region")))
            } else {
                Cow::Borrowed(name)
            };
        }
        Cow::Borrowed(self.text(key))
    }

    pub fn text(self, key: &str) -> &str {
        if let Some(value) = self.catalog().get(key).filter(|value| !value.is_empty()) {
            return value;
        }
        Self::English
            .catalog()
            .get(key)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(key)
    }

    fn catalog(self) -> &'static Catalog {
        let index = self as usize;
        CATALOGS[index]
            .get_or_init(|| serde_json::from_str(CATALOG_SOURCES[index]).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::{Catalog, Locale, CATALOG_SOURCES};

    #[test]
    fn merchandise_labels_translate_the_metric_and_keep_the_product_identity() {
        let key = "field.team.merchandise_stock|shirt #7";
        assert_eq!(Locale::English.field_label(key), "Stock · shirt #7");
        assert_eq!(Locale::Japanese.field_label(key), "在庫 · shirt #7");
    }

    #[test]
    fn shipped_catalogs_cover_the_same_keys() {
        let english = Locale::English.catalog();
        assert!(!english.is_empty());
        for (locale, source) in Locale::ALL.into_iter().zip(CATALOG_SOURCES) {
            let catalog: Catalog = serde_json::from_str(source).unwrap();
            assert!(catalog.keys().eq(english.keys()), "{locale:?}");
            assert!(
                catalog.values().all(|value| !value.trim().is_empty()),
                "{locale:?}"
            );
        }
    }

    #[test]
    fn shows_dates_by_locale_and_preserves_unknown_formats() {
        let date = "2027-04-09";
        assert_eq!(Locale::English.format_date(date), "2027-04-09");
        assert_eq!(Locale::Korean.format_date(date), "2027.04.09");
        assert_eq!(Locale::Vietnamese.format_date(date), "09/04/2027");
        assert_eq!(Locale::Japanese.format_date(date), "2027/04/09");
        let timestamp = "2028-02-29T16:12:10.15";
        assert_eq!(Locale::English.format_date(timestamp), "2028-02-29");
        assert_eq!(Locale::Vietnamese.format_date(timestamp), "29/02/2028");
        for incomplete in [
            "—",
            "2027-4-09",
            "2027-04",
            "2027-00-09",
            "2027-+1-09",
            "2027-02-29",
            "4/9/2027",
        ] {
            assert_eq!(Locale::Vietnamese.format_date(incomplete), incomplete);
        }
    }

    #[test]
    fn groups_and_rounds_decimal_display_in_each_locale() {
        assert_eq!(
            Locale::English.format_decimal(26_998_186.7169172),
            "26,998,186.72"
        );
        assert_eq!(Locale::Korean.format_decimal(1234.0), "1,234");
        assert_eq!(Locale::Vietnamese.format_decimal(-1234.15), "-1.234,15");
        assert_eq!(Locale::Japanese.format_decimal(0.05), "0.05");
    }

    #[test]
    fn locale_matches_game_names_and_platform_tags() {
        assert_eq!(Locale::from_tag("ko-KR"), Locale::Korean);
        assert_eq!(Locale::from_tag("vi_VN.UTF-8"), Locale::Vietnamese);
        assert_eq!(Locale::from_tag("Japanese"), Locale::Japanese);
        assert_eq!(Locale::from_tag("日本語"), Locale::Japanese);
        assert_eq!(Locale::from_tag("de-DE"), Locale::English);
        assert_eq!(Locale::try_from_tag(""), None);
        for locale in Locale::ALL {
            assert_eq!(Locale::from_tag(locale.tag()), locale);
            assert_eq!(Locale::from_tag(locale.native_name()), locale);
        }
    }

    #[test]
    fn localized_labels_and_unknown_keys_are_readable() {
        assert_eq!(Locale::English.text("fight_joining"), "Fight Joining");
        assert_eq!(Locale::Korean.text("players"), "선수");
        assert_eq!(Locale::Vietnamese.text("teams"), "Đội");
        assert_eq!(Locale::Japanese.text("close"), "閉じる");
        assert_eq!(Locale::Korean.text("Unknown trait"), "Unknown trait");
        assert_eq!(
            Locale::Korean.field_label("field.trait.fight_join"),
            "교전 합류 선호"
        );
        assert_eq!(
            Locale::Vietnamese.field_label("field.language.12"),
            "Khu vực 12"
        );
    }

    #[test]
    fn groups_numbers_without_changing_sign_or_digits() {
        assert_eq!(Locale::English.format_integer(1_234_567), "1,234,567");
        assert_eq!(Locale::Vietnamese.format_integer(-1_234_567), "-1.234.567");
        assert_eq!(Locale::Japanese.format_integer(0), "0");
        assert_eq!(
            Locale::Korean.format_integer(i64::MIN),
            "-9,223,372,036,854,775,808"
        );
    }
}
