// SPDX-License-Identifier: GPL-3.0-only
//! Calendar presentation consumes a Source; month navigation stays in the view.
use bead::core::{
    Stores, Value,
    source::{self, Source},
};
use std::{collections::BTreeMap, sync::Arc};

pub struct Calendar {
    source: Arc<dyn Source>,
}
impl Calendar {
    pub fn new(source: Arc<dyn Source>) -> Self {
        Self { source }
    }
    pub fn subscribe(
        &self,
        notify: Arc<dyn Fn(bead::wayland::UiEvent) + Send + Sync>,
    ) -> source::Result<source::Subscription> {
        self.source.subscribe(Arc::new(move |_| {
            notify(bead::wayland::UiEvent::Model(BTreeMap::new()))
        }))
    }
    pub fn project(&self, stores: &Stores) -> BTreeMap<String, Value> {
        let snapshot = self.source.snapshot();
        let date = snapshot
            .data
            .get("date")
            .cloned()
            .and_then(|value| serde_json::from_value::<bead::services::LocalDate>(value).ok())
            .filter(bead::services::LocalDate::is_valid);
        project_date(date, stores)
    }
}
/// The calendar stores for `date`: today, and the browsed month while it follows today.
pub fn project_date(
    date: Option<bead::services::LocalDate>,
    stores: &Stores,
) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::from([("calendar.ready".into(), Value::Bool(date.is_some()))]);
    if let Some(first) = FIRST_WEEKDAY.get().copied().flatten() {
        values.insert("calendar.first_weekday".into(), Value::Number(first.into()));
    }
    if let Some(date) = date {
        values.insert(
            "calendar.today".into(),
            Value::Text(format!(
                "{:04}-{:02}-{:02}",
                date.year, date.month, date.day
            )),
        );
        // Missing flag preserves navigation in older last-good bundles.
        if stores.get("calendar.initialized") != Some(&Value::Bool(true))
            || stores.get("calendar.follow_today") == Some(&Value::Bool(true))
        {
            if stores.get("calendar.initialized") != Some(&Value::Bool(true))
                && stores.get("calendar.follow_today").is_some()
            {
                // A fresh view follows today. An already-open older bundle
                // has no flag; the new false default preserves its browsed month.
                values.insert("calendar.follow_today".into(), Value::Bool(true));
            }
            values.insert("calendar.initialized".into(), Value::Bool(true));
            values.insert("calendar.year".into(), Value::Number(date.year.into()));
            values.insert("calendar.month".into(), Value::Number(date.month.into()));
        }
    }
    values
}
static FIRST_WEEKDAY: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
/// Reads the session's locale once at startup (LC_ALL, LC_TIME, LANG: the first that is set). Tests do not
/// call it, so they see each view's default.
pub fn use_locale() {
    let locale = ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    let _ = FIRST_WEEKDAY.set(locale.as_deref().and_then(first_weekday));
}
/// The first day of the week (0 = Sunday .. 6 = Saturday) of a locale name such as `nb_NO.UTF-8`, by its
/// territory (CLDR week data). None without a territory (C, POSIX): each view keeps its default.
pub fn first_weekday(locale: &str) -> Option<u8> {
    const SUNDAY: &str = "AG AS BD BR BS BT BW BZ CA CO DM DO ET GT GU HK HN ID IL IN JM JP KE KH KR LA MH MM MO \
        MT MX MZ NI NP PA PE PH PK PR PT PY SA SG SV TH TT TW UM US VE VI WS YE ZA ZW";
    const SATURDAY: &str = "AE AF BH DJ DZ EG IQ IR JO KW LY OM QA SD SY";
    let territory = locale.split(['.', '@']).next()?.split_once('_')?.1;
    let listed = |list: &str| list.split_whitespace().any(|code| code == territory);
    (territory.len() == 2).then(|| {
        if listed(SUNDAY) {
            0
        } else if listed(SATURDAY) {
            6
        } else {
            1
        }
    })
}
/// The local date from the system clock (the control centre has no desktop clock source of its own).
pub fn local_date() -> Option<bead::services::LocalDate> {
    // SAFETY: localtime_r writes only into the zeroed `tm` it is given.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return None;
        }
        Some(bead::services::LocalDate {
            year: (tm.tm_year + 1900).try_into().ok()?,
            month: (tm.tm_mon + 1).try_into().ok()?,
            day: tm.tm_mday.try_into().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_first_weekday_follows_the_locale_territory() {
        use super::first_weekday;
        assert_eq!(first_weekday("nb_NO.UTF-8"), Some(1));
        assert_eq!(first_weekday("en_GB"), Some(1));
        assert_eq!(first_weekday("en_US.UTF-8"), Some(0));
        assert_eq!(first_weekday("ja_JP.UTF-8@cjknarrow"), Some(0));
        assert_eq!(first_weekday("ar_EG.UTF-8"), Some(6));
        // No territory: every view keeps its own default.
        for none in ["C", "POSIX", "C.UTF-8", "en", ""] {
            assert_eq!(first_weekday(none), None, "{none}");
        }
    }
}
