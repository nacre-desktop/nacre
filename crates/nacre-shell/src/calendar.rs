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
    // Monday for every calendar (the control centre's, the bar popout's, the dashboard's, the desktop tile's):
    // one store, so a Settings option can drive them all later.
    values.insert("calendar.first_weekday".into(), Value::Number(1.));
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
    /// Every calendar starts on Monday, with or without a date.
    #[test]
    fn the_first_weekday_is_monday_for_every_calendar() {
        use bead::core::{Stores, Value};
        for date in [None, super::local_date()] {
            let values = super::project_date(date, &Stores::default());
            assert_eq!(values["calendar.first_weekday"], Value::Number(1.));
        }
    }
}
